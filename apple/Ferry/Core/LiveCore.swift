import FerryCore
import Foundation

/// The real core: the Rust library, started with this app's folders and
/// services (ARCHITECTURE §9.2, "Lifecycle").
///
/// An actor, so starting twice at once is one start. Calls into the core do
/// not block: the core runs its work on its own threads and the generated
/// `async` functions only wait (ARCHITECTURE §4.1).
actor LiveCore: CoreClient {
    nonisolated let build: BuildInfo = buildInfo()

    private nonisolated let hub = EventHub()
    private var core: Core?
    private var subscription: EventSubscription?
    private var monitor: EnvironmentMonitor?

    func start() async throws {
        if core != nil { return }
        let folders = try AppFolders.standard()
        let services = Services(
            secrets: KeychainSecretStore(),
            // iCloud Drive joins here when its backend is written
            // (ROADMAP §2, phase 2; ARCHITECTURE §7.2).
            platformStores: []
        )
        let core = try await Core.start(config: folders.config, services: services)
        // Subscribe before anything can happen, so nothing is missed.
        subscription = try core.subscribe(listener: hub)
        self.core = core
        // Files an earlier session copied in for an import that has ended.
        Task.detached(priority: .utility) { await ImportStaging.sweep(core: core) }
        monitor = await EnvironmentMonitor.start(reportingTo: core)
    }

    nonisolated func events() -> AsyncStream<Event> {
        hub.stream()
    }

    func startSelfTest(options: SelfTestOptions) async throws -> any SelfTestRunProtocol {
        try running().selfTest(options: options)
    }

    func browse(request: BrowseRequest) async throws -> BrowsePage {
        let core = try running()
        guard await isVault(request.locationId, core: core) else { return try await core.browse(request: request) }
        // One listing of a vault at a time. Several asked for at once,
        // just after the vault was unlocked, were none of them answered,
        // about one time in three: every screen on the vault stayed
        // "locked" (found 2026-12-23; VaultLiveTests, SPEC §27).
        await vaultTurn.wait(for: request.locationId)
        defer { vaultTurn.done(for: request.locationId) }
        return try await core.browse(request: request)
    }

    private let vaultTurn = Turns()
    private var vaultLocations: Set<Int64> = []
    private var plainLocations: Set<Int64> = []

    /// Whether a location is the inside of a vault. A location's kind
    /// never changes, so it is asked for once.
    private func isVault(_ id: Int64, core: Core) async -> Bool {
        if vaultLocations.contains(id) { return true }
        if plainLocations.contains(id) { return false }
        guard let locations = try? await core.locations() else { return false }
        for location in locations {
            if location.kind == .vault {
                vaultLocations.insert(location.id)
            } else {
                plainLocations.insert(location.id)
            }
        }
        return vaultLocations.contains(id)
    }

    nonisolated func memoryFootprint() -> UInt64? {
        Memory.footprint()
    }

    /// The started core. The extensions in `LiveCore+….swift` call through it.
    func running() throws -> Core {
        guard let core else {
            throw FerryError.Internal(
                detail: ErrorDetail(
                    code: "app.core.not-started", retryable: true, path: nil, message: nil))
        }
        return core
    }
}

/// The app's own folders (ARCHITECTURE §10.1), as the core wants them.
struct AppFolders: Sendable {
    let config: CoreConfig

    /// The app container's folders. The core creates any that are missing.
    static func standard(fileManager: FileManager = .default) throws -> AppFolders {
        func folder(_ directory: FileManager.SearchPathDirectory) throws -> String {
            try fileManager.url(for: directory, in: .userDomainMask, appropriateFor: nil, create: true)
                .path(percentEncoded: false)
        }
        return AppFolders(
            config: CoreConfig(
                documentsDir: try folder(.documentDirectory),
                // The database lives here, never in the app group container:
                // iOS ends an app suspended while holding a lock on a file
                // in a shared container (SPEC §19.1).
                supportDir: try folder(.applicationSupportDirectory),
                cachesDir: try folder(.cachesDirectory),
                tempDir: fileManager.temporaryDirectory.path(percentEncoded: false)
            ))
    }
}

/// Turns taken one at a time, by key, in the order asked for.
final class Turns: @unchecked Sendable {
    private let lock = NSLock()
    private var busy: Set<Int64> = []
    private var waiting: [Int64: [CheckedContinuation<Void, Never>]] = [:]

    func wait(for key: Int64) async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            lock.lock()
            if busy.insert(key).inserted {
                lock.unlock()
                continuation.resume()
            } else {
                waiting[key, default: []].append(continuation)
                lock.unlock()
            }
        }
    }

    func done(for key: Int64) {
        lock.lock()
        if var queue = waiting[key], !queue.isEmpty {
            let next = queue.removeFirst()
            waiting[key] = queue.isEmpty ? nil : queue
            lock.unlock()
            next.resume()
        } else {
            busy.remove(key)
            lock.unlock()
        }
    }
}

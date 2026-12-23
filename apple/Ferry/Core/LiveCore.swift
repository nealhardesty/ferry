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
        monitor = await EnvironmentMonitor.start(reportingTo: core)
    }

    nonisolated func events() -> AsyncStream<Event> {
        hub.stream()
    }

    func startSelfTest(options: SelfTestOptions) async throws -> any SelfTestRunProtocol {
        try running().selfTest(options: options)
    }

    nonisolated var vaultNotices: [VaultNotice] { FerryCore.vaultNotices() }

    func locations() async throws -> [LocationRecord] {
        try await running().locations()
    }

    func vaults() async throws -> [VaultStatus] {
        try await running().vaults()
    }

    func createVault(request: VaultCreateRequest) async throws -> VaultStatus {
        try await running().createVault(request: request)
    }

    func unlockVault(id: Int64, password: String?) async throws -> VaultStatus {
        try await running().unlockVault(vaultId: id, password: password, skipUnreadable: false)
    }

    func lockVault(id: Int64) async throws -> Bool {
        try running().lockVault(vaultId: id)
    }

    func browse(request: BrowseRequest) async throws -> BrowsePage {
        try await running().browse(request: request)
    }

    nonisolated func memoryFootprint() -> UInt64? {
        Memory.footprint()
    }

    private func running() throws -> Core {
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

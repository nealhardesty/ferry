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
    private var transfers: SystemTransferService?
    private var starting: Task<Void, Error>?
    /// Git runs under way, by repository, so that Stop finds them.
    var gitRuns: [Int64: RepoRun] = [:]
    /// iCloud for this core: the process's own, unless a test brought one.
    private nonisolated let cloud: CloudService?

    init(cloud: CloudService? = nil) {
        self.cloud = cloud
    }

    func start() async throws {
        if core != nil { return }
        // One start at a time: an actor's function can be entered again
        // while it waits, and a background task and the first scene both
        // ask (SPEC §19.4).
        if let starting { return try await starting.value }
        let task = Task { try await self.startOnce() }
        starting = task
        defer { starting = nil }
        try await task.value
    }

    private func startOnce() async throws {
        let folders = try AppFolders.standard()
        folders.leaveWorkingCopiesOutOfBackup()
        let services = Services(secrets: KeychainSecretStore(), platformStores: [])
        let core = try await Core.start(config: folders.config, services: services)
        // Before anything lists a folder or runs a sync: without it a file
        // in iCloud Drive that is not downloaded looks deleted (SPEC §8.2).
        // Nothing can ask sooner, since `self.core` is not yet set.
        await cloudService.attach(to: core)
        // The system's own transfer session, in every launch and before
        // anything is synced (ARCHITECTURE §9.4): a run of a sync whose
        // files the system holds is refused without it.
        transfers = await SystemTransferService.attach(to: core)
        // Subscribe before anything can happen, so nothing is missed.
        subscription = try core.subscribe(listener: hub)
        // Transfers shows the question of a large transfer on mobile data
        // (SPEC §9.7); a core nobody has told so does not ask it.
        core.askBeforeLargeTransfers()
        // The core judges conditions from the last report (SPEC §15.4): it
        // has one before anything can ask what is due.
        let monitor = await EnvironmentMonitor.start(reporting: { [core] in core.reportEnvironment(environment: $0) })
        await monitor.reportNow()
        self.monitor = monitor
        self.core = core
        // Files an earlier session copied in for an import that has ended.
        Task.detached(priority: .utility) { await ImportStaging.sweep(core: core) }
        // What the cache still has of documents that are gone, now and later.
        let events = hub.stream()
        let live: @Sendable () -> (any CoreClient)? = { [weak self] in self }
        Task.detached(priority: .utility) { await ReadingCaches.follow(events, live) }
    }

    func environmentMonitor() -> EnvironmentMonitor? { monitor }

    /// The system transfer session of this core, once it has started.
    func systemTransferService() -> SystemTransferService? { transfers }

    nonisolated var cloudService: CloudService { cloud ?? ICloud.service }

    nonisolated func events() -> AsyncStream<Event> {
        hub.stream()
    }

    func startSelfTest(options: SelfTestOptions) async throws -> any SelfTestRunProtocol {
        try running().selfTest(options: options)
    }

    func browse(request: BrowseRequest) async throws -> BrowsePage {
        try await running().browse(request: request)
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

    /// Where the core keeps its working copies (SPEC §9.3): with the app's
    /// own data, since they hold what a person changed and the system may
    /// clear the caches.
    var workingCopies: URL {
        URL(filePath: config.supportDir, directoryHint: .isDirectory)
            .appending(path: "Working", directoryHint: .isDirectory)
    }

    /// A working copy is a file of a server a second time: it does not go
    /// into the device's backup, as a draft does not. The mark is on the
    /// folder, so it is made before the core puts anything there.
    func leaveWorkingCopiesOutOfBackup() {
        var folder = workingCopies
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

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

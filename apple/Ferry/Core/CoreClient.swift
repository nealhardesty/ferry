import FerryCore

/// What the app asks of the Rust core.
///
/// Views and their models depend on this protocol, never on `LiveCore` or on
/// the generated `Core` class, so that a preview or a test can hand them
/// `PreviewCore` instead. When the core gains a call (ARCHITECTURE §9.2), it
/// is added here, forwarded in `LiveCore`, and given a canned answer in
/// `PreviewCore`.
///
/// The records, enums and errors that cross are the generated ones from the
/// `FerryCore` module, used directly: `BuildInfo`, `Event`, `FerryError`.
/// There is no second set of types to keep in step.
///
/// Connections, locations, settings, diagnostics and the app lock are in
/// `SetupCore`; vaults are in `VaultCore`; syncs are in `SyncCore`; the line
/// comparison of a conflict's two versions is in `CompareCore`; what
/// unattended sync needs (what is due, standing, notices, the log, the
/// system's own transfers) is in `BackgroundCore`; git and GitHub are in
/// `GitCore`, which has value types of its own; a computer over SSH, its
/// keys and its terminal are in `TerminalCore`; the backup of the
/// configuration is in `BackupCore`.
protocol CoreClient: SetupCore, VaultCore, BrowseCore, SyncCore, CompareCore, BackgroundCore, GitCore, TerminalCore,
    BackupCore, Sendable
{
    /// The build the app linked. Needs no running core.
    var build: BuildInfo { get }

    /// Starts the core with the app's folders and services. Does nothing if
    /// it is already running.
    func start() async throws

    /// The core's events from now on. Each caller gets its own stream; the
    /// core itself is subscribed to once (ARCHITECTURE §5.2).
    func events() -> AsyncStream<Event>

    /// Starts a self-test and returns its handle: cancel it, or wait for
    /// its report. Progress arrives as `Event.selfTestProgress`.
    func startSelfTest(options: SelfTestOptions) async throws -> any SelfTestRunProtocol

    // MARK: Browse

    /// One page of a folder, a vault's inside included.
    func browse(request: BrowseRequest) async throws -> BrowsePage

    /// How many bytes of memory the app is using, for Diagnostics.
    func memoryFootprint() -> UInt64?
}

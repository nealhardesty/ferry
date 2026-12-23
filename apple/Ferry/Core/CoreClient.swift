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
protocol CoreClient: Sendable {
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

    // MARK: Locations and vaults (ARCHITECTURE §9.7)

    /// Every location, the insides of vaults included.
    func locations() async throws -> [LocationRecord]

    /// Every vault, with whether it is unlocked.
    func vaults() async throws -> [VaultStatus]

    /// What to show wherever a vault is created or written to, the
    /// unaudited notice first (SPEC §10.6). Needs no running core.
    var vaultNotices: [VaultNotice] { get }

    /// Creates a vault in a location and leaves it unlocked.
    func createVault(request: VaultCreateRequest) async throws -> VaultStatus

    /// Unlocks a vault. With no password, the kept one is used.
    func unlockVault(id: Int64, password: String?) async throws -> VaultStatus

    /// Locks a vault now. False when it was already locked.
    @discardableResult
    func lockVault(id: Int64) async throws -> Bool

    // MARK: Browse

    /// One page of a folder, a vault's inside included.
    func browse(request: BrowseRequest) async throws -> BrowsePage

    /// How many bytes of memory the app is using, for Diagnostics.
    func memoryFootprint() -> UInt64?
}

import FerryCore

/// What the vault screens ask of the core (ARCHITECTURE §9.2, "Vaults";
/// SPEC §10).
///
/// Its own protocol, composed into `CoreClient`. `LiveCore+Vaults.swift`
/// forwards to the generated `Core`; `PreviewCore+Vaults.swift` keeps vaults
/// in `PreviewSetup`, where a wrong password is refused as the core refuses
/// it, so that the unlock screen can be tried without scrypt.
///
/// A vault's keys never cross to the app (SPEC §10.5). A password crosses
/// once, on the way in, and is not held by any model after the call returns.
protocol VaultCore: Sendable {
    /// What to show wherever a vault is created or written to, the
    /// unaudited notice first (SPEC §10.6). Needs no running core.
    var vaultNotices: [VaultNotice] { get }

    /// Every vault, with whether it is unlocked.
    func vaults() async throws -> [VaultStatus]
    func vault(id: Int64) async throws -> VaultStatus

    /// Says what a location holds, from its root files alone. No password
    /// is needed (SPEC §10.3).
    func detectVault(locationId: Int64) async throws -> VaultDetection

    /// Creates a vault at the root of a location and leaves it unlocked.
    func createVault(request: VaultCreateRequest) async throws -> VaultStatus

    /// Adds a vault that already exists at the root of a location. It is
    /// added locked.
    func addVault(locationId: Int64, name: String) async throws -> VaultStatus

    /// Unlocks a vault. With no password, the kept one is used: the
    /// Keychain asks for Face ID before it gives it up (SPEC §14.2).
    func unlockVault(id: Int64, password: String?) async throws -> VaultStatus

    /// Locks a vault now. False when it was already locked.
    @discardableResult
    func lockVault(id: Int64) async throws -> Bool

    /// Locks every vault, and says how many were unlocked.
    @discardableResult
    func lockAllVaults() async throws -> UInt32

    /// Changes a vault's name, lock-after time, and whether its password is
    /// kept. Turning keeping on needs the password.
    func updateVault(id: Int64, settings: VaultSettings, password: String?) async throws -> VaultStatus

    /// Removes a vault from Ferry. **The encrypted files are not touched.**
    func removeVault(id: Int64) async throws
}

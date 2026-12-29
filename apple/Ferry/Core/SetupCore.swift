import FerryCore
import Foundation

/// What Connections, Locations, Settings, Diagnostics and the app lock ask
/// of the core (ARCHITECTURE §9.2: "Connections", "Locations", "Settings",
/// "Diagnostics", and the app-lock half of "Lifecycle").
///
/// Its own protocol, composed into `CoreClient`, so that the two halves of
/// the app each add calls without editing the same lines.
/// `LiveCore+Setup.swift` forwards to the generated `Core`;
/// `PreviewCore+Setup.swift` answers from `PreviewSetup`, a small world of
/// connections, locations, vaults and settings held in memory.
///
/// The one call at the end is a **seam**: the core does not export it yet
/// (ARCHITECTURE §9.7, "Not exported yet"). `LiveCore` answers it with
/// `Unsupported` and a code under `app.not-built.`, which the screens show
/// in words. The log's calls are in `BackgroundCore`; Ferry's PIN is checked
/// by the app (`PinVerifier`, SPEC §14.3).
protocol SetupCore: Sendable {
    // MARK: Connections (SPEC §8)

    /// Every kind of connection, and whether this build has its backend.
    func backends() async throws -> [BackendInfo]
    func connections() async throws -> [ConnectionRecord]
    /// Saves a connection. Nothing is contacted: test the draft first.
    func addConnection(draft: ConnectionDraft) async throws -> ConnectionRecord
    /// A draft without a secret keeps the stored one.
    func updateConnection(id: Int64, draft: ConnectionDraft) async throws -> ConnectionRecord
    /// Refused with `connection.in-use` while a location is on it.
    func removeConnection(id: Int64) async throws
    /// Tests a saved connection. A server that cannot be reached is not an
    /// error: it is the report.
    func testConnection(id: Int64) async throws -> any ConnectionTestRunProtocol
    /// Tests a connection that has not been saved. An SMB draft with no
    /// share lists the server's shares and stops there.
    func testConnectionDraft(draft: ConnectionDraft) async throws -> any ConnectionTestRunProtocol
    /// Tests a saved connection as an edit would leave it, without saving:
    /// the stored secret stands in when the draft gives none.
    func testConnectionEdit(id: Int64, draft: ConnectionDraft) async throws -> any ConnectionTestRunProtocol
    /// Sees an `https://` server's certificate and stops: nothing else is
    /// sent (SPEC §8.7).
    func fetchCertificate(url: String) async throws -> ServerCertificate
    func connectionShares(id: Int64) async throws -> [ShareInfo]
    func accounts() async throws -> [AccountRecord]

    // MARK: Locations (SPEC §2)

    /// Every location, the insides of vaults included.
    func locations() async throws -> [LocationRecord]
    func addLocation(draft: LocationDraft) async throws -> LocationRecord
    func renameLocation(id: Int64, name: String) async throws -> LocationRecord
    /// What still depends on a location: the "in use by" guard.
    func locationUse(id: Int64) async throws -> LocationUse
    /// Removes a location. No file is touched.
    func removeLocation(id: Int64) async throws
    func locationUsage(id: Int64) async throws -> StorageUsage
    /// Space where a path is. The same everywhere but on a connection to
    /// all of a server's shares, where space belongs to a share (SPEC §8.11).
    func locationUsage(id: Int64, path: String) async throws -> StorageUsage
    /// Makes a folder inside a location, and any missing parents. Succeeds
    /// when it is already there. For the folder a new vault goes in.
    func makeFolder(locationId: Int64, path: String) async throws
    /// The folders the core was started with: where "On My iPhone" is.
    func folders() async throws -> CoreConfig

    // MARK: Folder bookmarks (SPEC §19.6)

    /// The platform's handle to a picked folder, as the app gave it.
    func locationBookmark(id: Int64) async throws -> Data?
    /// Replaces a location's bookmark, and its path when the folder is now
    /// somewhere else. A `nil` bookmark clears it.
    func updateLocationBookmark(id: Int64, bookmark: Data?, path: String?) async throws -> LocationRecord

    // MARK: Google Drive (SPEC §8.5, D-10)

    /// The scheme Google sends the browser back on for a client ID.
    func driveCallbackScheme(clientId: String) async throws -> String
    /// Begins a sign-in: the address to open. Nothing is recorded yet.
    func beginDriveSignIn(draft: DriveSignInDraft) async throws -> DriveSignIn
    /// Finishes it with the address the browser came back to.
    func completeDriveSignIn(signInId: UInt64, redirectUrl: String) async throws -> AccountRecord
    func cancelDriveSignIn(signInId: UInt64) async
    func driveSignOut(accountId: Int64) async throws -> AccountRecord
    func driveNeedsSignIn(accountId: Int64) async throws -> Bool
    func driveAccountInfo(accountId: Int64) async throws -> DriveAccountInfo
    func removeAccount(id: Int64) async throws

    // MARK: Settings (SPEC §18)

    /// Every declared setting with its value and default, as JSON text.
    func settings() async throws -> [SettingRecord]
    /// One setting's value as JSON text. Also reads the apps' own values,
    /// which are kept under `app.` and are not in `settings()`.
    func settingJSON(key: String) async throws -> String
    func setSetting(key: String, json: String) async throws
    func resetSetting(key: String) async throws

    // MARK: App lock (SPEC §14.3)

    /// Tells the core the app lock was applied or lifted. Applying it locks
    /// every vault at once (SPEC §10.5).
    func reportAppLock(locked: Bool) async throws

    // MARK: Diagnostics

    func databaseReport(fullCheck: Bool) async throws -> DatabaseReport
    /// What starting found: the database made or migrated, and what the
    /// last process left unfinished.
    func startReport() async throws -> StartReport

    // MARK: Seams: not exported by the core yet

    /// Writes the configuration export (SPEC §13). Not built.
    func exportConfiguration(passphrase: String?) async throws -> URL
}

/// A feature the core does not export yet, as the typed error the screens
/// already know how to show (SPEC §22.4).
enum NotBuilt {
    /// The prefix of every such code.
    static let prefix = "app.not-built."

    static func error(_ feature: String) -> FerryError {
        .Unsupported(
            detail: ErrorDetail(
                code: prefix + feature, retryable: false, path: nil,
                message: "this build of the core does not export it"))
    }
}

extension FerryError {
    /// Whether this is "the feature is not in this build", as opposed to
    /// something that went wrong.
    var isNotBuilt: Bool {
        let code = detail().code
        return code.hasPrefix(NotBuilt.prefix) || code == "store.backend.not-built"
    }
}

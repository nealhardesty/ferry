import FerryCore
import Foundation

/// The setup calls, forwarded to the generated `Core`.
extension LiveCore {
    // MARK: Connections

    func backends() async throws -> [BackendInfo] {
        try running().backends()
    }

    func connections() async throws -> [ConnectionRecord] {
        try await running().connections()
    }

    func addConnection(draft: ConnectionDraft) async throws -> ConnectionRecord {
        try await running().addConnection(draft: draft)
    }

    func updateConnection(id: Int64, draft: ConnectionDraft) async throws -> ConnectionRecord {
        try await running().updateConnection(id: id, draft: draft)
    }

    func removeConnection(id: Int64) async throws {
        try await running().removeConnection(id: id)
    }

    func testConnection(id: Int64) async throws -> any ConnectionTestRunProtocol {
        try await running().testConnection(id: id)
    }

    func testConnectionDraft(draft: ConnectionDraft) async throws -> any ConnectionTestRunProtocol {
        try running().testConnectionDraft(draft: draft)
    }

    func connectionShares(id: Int64) async throws -> [ShareInfo] {
        try await running().connectionShares(id: id)
    }

    func testConnectionEdit(id: Int64, draft: ConnectionDraft) async throws -> any ConnectionTestRunProtocol {
        try await running().testConnectionEdit(id: id, draft: draft)
    }

    func fetchCertificate(url: String) async throws -> ServerCertificate {
        try await running().fetchCertificate(url: url)
    }

    func locationBookmark(id: Int64) async throws -> Data? {
        try await running().locationBookmark(id: id)
    }

    func updateLocationBookmark(id: Int64, bookmark: Data?, path: String?) async throws -> LocationRecord {
        try await running().updateLocationBookmark(id: id, bookmark: bookmark, path: path)
    }

    func driveCallbackScheme(clientId: String) async throws -> String {
        try FerryCore.driveCallbackScheme(clientId: clientId)
    }

    func beginDriveSignIn(draft: DriveSignInDraft) async throws -> DriveSignIn {
        try await running().beginDriveSignIn(draft: draft)
    }

    func completeDriveSignIn(signInId: UInt64, redirectUrl: String) async throws -> AccountRecord {
        try await running().completeDriveSignIn(signInId: signInId, redirectUrl: redirectUrl)
    }

    func cancelDriveSignIn(signInId: UInt64) async {
        (try? running())?.cancelDriveSignIn(signInId: signInId)
    }

    func driveSignOut(accountId: Int64) async throws -> AccountRecord {
        try await running().driveSignOut(accountId: accountId)
    }

    func driveNeedsSignIn(accountId: Int64) async throws -> Bool {
        try await running().driveNeedsSignIn(accountId: accountId)
    }

    func driveAccountInfo(accountId: Int64) async throws -> DriveAccountInfo {
        try await running().driveAccountInfo(accountId: accountId)
    }

    func removeAccount(id: Int64) async throws {
        try await running().removeAccount(id: id)
    }

    func accounts() async throws -> [AccountRecord] {
        try await running().accounts()
    }

    // MARK: Locations

    func locations() async throws -> [LocationRecord] {
        try await running().locations()
    }

    func addLocation(draft: LocationDraft) async throws -> LocationRecord {
        let core = try running()
        let added = try await core.addLocation(draft: draft)
        // A folder picked in iCloud Drive is watched from now on.
        if added.kind == .device, let all = try? await core.locations() { await cloudService.watch(all) }
        return added
    }

    func renameLocation(id: Int64, name: String) async throws -> LocationRecord {
        try await running().renameLocation(id: id, name: name)
    }

    func locationUse(id: Int64) async throws -> LocationUse {
        try await running().locationUse(id: id)
    }

    func removeLocation(id: Int64) async throws {
        let core = try running()
        try await core.removeLocation(id: id)
        if let all = try? await core.locations() { await cloudService.watch(all) }
    }

    func locationUsage(id: Int64) async throws -> StorageUsage {
        try await running().locationUsage(id: id)
    }

    func makeFolder(locationId: Int64, path: String) async throws {
        _ = try await running().createFolder(locationId: locationId, path: path)
    }

    func folders() async throws -> CoreConfig {
        try running().config()
    }

    // MARK: Settings

    func settings() async throws -> [SettingRecord] {
        try await running().settings()
    }

    func settingJSON(key: String) async throws -> String {
        try await running().settingJson(key: key)
    }

    func setSetting(key: String, json: String) async throws {
        try await running().setSettingJson(key: key, valueJson: json)
    }

    func resetSetting(key: String) async throws {
        try await running().resetSetting(key: key)
    }

    // MARK: App lock

    func reportAppLock(locked: Bool) async throws {
        try running().reportAppLock(locked: locked)
    }

    // MARK: Diagnostics

    func databaseReport(fullCheck: Bool) async throws -> DatabaseReport {
        try await running().databaseReport(fullCheck: fullCheck)
    }

    func startReport() async throws -> StartReport {
        try running().startReport()
    }

    // MARK: Seams: not exported by the core yet (ARCHITECTURE §9.7)

    func exportLog() async throws -> URL {
        throw NotBuilt.error("log.export")
    }

    func exportConfiguration(passphrase: String?) async throws -> URL {
        throw NotBuilt.error("configuration.export")
    }

    func setAppPin(_ pin: String?) async throws {
        throw NotBuilt.error("app-lock.pin")
    }
}

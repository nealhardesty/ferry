import FerryCore
import Observation
import SwiftUI

/// A sheet the setup half of the app can put up from anywhere.
enum SetupSheet: Identifiable, Hashable, Sendable {
    /// Add Connection: choose a kind, fill its form, test (SPEC §16.2).
    case addConnection
    /// The folder picker, for a folder on this device (SPEC §8.1).
    case addFolder
    /// Unlock one vault.
    case unlock(vaultId: Int64)
    /// New Vault, offered in a location when one is given.
    case createVault(locationId: Int64?)
    /// Add a vault that already exists.
    case addVault(locationId: Int64?)
    /// One vault's own screen.
    case vault(vaultId: Int64)
    /// Locations, connections and vaults, to manage them.
    case places
    /// Set Up Google Drive, straight at the wizard: a client ID arrived.
    case driveSetup
    /// A connection's password, asked again (SPEC §8.10).
    case signIn(connectionId: Int64)

    var id: String {
        switch self {
        case .addConnection: "add-connection"
        case .addFolder: "add-folder"
        case .unlock(let id): "unlock-\(id)"
        case .createVault(let id): "create-vault-\(id ?? 0)"
        case .addVault(let id): "add-vault-\(id ?? 0)"
        case .vault(let id): "vault-\(id)"
        case .signIn(let id): "sign-in-\(id)"
        case .places: "places"
        case .driveSetup: "drive-setup"
        }
    }
}

/// What the setup half of the app knows above any one screen: the
/// connections, locations and vaults as the core has them, kept current from
/// the core's events; the settings; the app lock; and the sheet that is up.
///
/// One is made at the root (`SetupChrome`) and reaches every screen through
/// the environment:
///
///     @Environment(SetupSession.self) private var setup
///
/// Any screen may read `locations`, `connections` and `vaults` from here
/// when it wants them live, and ask for a sheet with `present(_:)`. Browse
/// reaches the unlock screen through its own `\.vaultGate` and Add
/// Connection through `\.browseSetup`, both supplied by `SetupChrome`.
@MainActor
@Observable
final class SetupSession {
    let core: any CoreClient
    let services: SetupServices
    let settings: SettingsStore
    let appLock: AppLockModel

    private(set) var locations: [LocationRecord] = []
    private(set) var connections: [ConnectionRecord] = []
    private(set) var vaults: [VaultStatus] = []
    private(set) var backends: [BackendInfo] = []
    /// Whether the lists have been read at least once.
    private(set) var loaded = false
    /// Why the lists could not be read.
    private(set) var loadError: FerryError?
    /// Picked folders that could not be opened again at launch, by location.
    private(set) var lostFolders: Set<Int64> = []
    /// Locations Create Vault made for a vault's encrypted files.
    private(set) var madeForVaults: Set<Int64> = []

    /// The sheet that is up at the root of the app.
    var sheet: SetupSheet? {
        didSet { if sheet == nil { afterUnlock = nil } }
    }
    @ObservationIgnored private var checked: Set<Int64> = []
    /// What was on its way when a vault had to be unlocked first.
    @ObservationIgnored private var afterUnlock: (vaultId: Int64, work: @MainActor () async -> Void)?
    /// Whether Welcome is showing (SPEC §22.3).
    var showsWelcome = false
    /// A location Browse is asked to open: set when a vault has just been
    /// made or unlocked from a setup screen and the user chose Open. Browse
    /// takes it and sets it back to `nil`.
    var openRequest: Int64?
    /// A folder of Ferry's own was picked in the system's picker: no
    /// second location is made of it, and this says where it already is
    /// (SPEC §19.6).
    var ownFolderPicked: OwnFolderPicked?

    struct OwnFolderPicked: Equatable, Sendable {
        var locationId: Int64
        var locationName: String
        /// The folder inside it that was picked; "" for all of it.
        var path: String
    }

    private var eventTask: Task<Void, Never>?
    private var started = false

    init(core: any CoreClient, services: SetupServices) {
        self.core = core
        self.services = services
        let settings = SettingsStore(core: core)
        self.settings = settings
        self.appLock = AppLockModel(
            core: core, settings: settings, authenticator: services.authenticator, verifier: services.pin)
    }

    // MARK: Lists

    /// Locations that are not the inside of a vault: device folders and
    /// folders on connections.
    var storageLocations: [LocationRecord] {
        locations.filter { $0.kind != .vault }
    }

    func location(_ id: Int64) -> LocationRecord? {
        locations.first { $0.id == id }
    }

    func connection(_ id: Int64?) -> ConnectionRecord? {
        guard let id else { return nil }
        return connections.first { $0.id == id }
    }

    func vault(_ id: Int64) -> VaultStatus? {
        vaults.first { $0.vault.id == id }
    }

    /// The vault whose encrypted files a location holds, if it holds one.
    func vault(storedIn locationId: Int64) -> VaultStatus? {
        vaults.first { $0.vault.storageLocationId == locationId }
    }

    func isBuilt(_ kind: ConnectionKind) -> Bool {
        backends.first { $0.kind == kind }?.built ?? false
    }

    // MARK: Life

    /// Reads everything once the core runs, decides whether Welcome shows,
    /// and follows the core's events from then on. Safe to call again.
    func start(launch: SetupLaunch = .none) async {
        guard !started else { return }
        started = true
        follow()
        // The lock first: until it is decided the app's content is covered
        // (`SetupChrome`), so nothing else is waited for before it.
        await settings.load()
        await appLock.start()
        await refresh()
        await reopenFolders()
        await ensureOwnFolder()
        await fitOwnFolderName()
        await fitPickedFolderNames()
        await reopenICloud()
        await loadVaultStorage()
        if launch.welcome == .show || (launch.welcome == .automatic && needsWelcome) {
            showsWelcome = true
        }
        if let sheet = launch.sheet { self.sheet = sheet }
    }

    /// Whether this looks like a first launch: Welcome has never been
    /// finished and nothing has been set up.
    var needsWelcome: Bool {
        // Ferry's own folder is always there, and is not something set up.
        loaded && !services.defaults.welcomeDone && connections.isEmpty
            && locations.allSatisfy { $0.id == ownFolderId }
    }

    /// Ferry's own folder as a location, once it is known which it is.
    private(set) var ownFolderId: Int64?

    /// Whether Ferry's own folder is missing from Locations, which it is
    /// only when it was removed on purpose: Add Location offers it back.
    var ownFolderIsMissing: Bool { loaded && ownFolderId == nil }

    /// **Ferry's own folder is always a location** (SPEC §8.1): the one
    /// place on the device Ferry can sync with the app closed, and the
    /// one the Files app shows as On My iPhone › Ferry. Added at launch
    /// when it is not there, unless it was removed on purpose.
    func ensureOwnFolder() async {
        if let own = await ownFolder() {
            ownFolderId = own.id
        } else if !services.defaults.ownFolderRemoved, loaded {
            ownFolderId = (try? await addOwnFolder())?.id
        } else {
            ownFolderId = nil
        }
        PlaceWhere.ownDocuments = try? await core.folders().documentsDir
    }

    /// The locations that are Ferry's own folder a second time: a folder
    /// picked in the system's picker that turned out to be, or to be
    /// inside, Ferry's `Documents` (through 0.4.0 nothing stopped that).
    var ownFolderDuplicates: [OwnFolderDuplicate] {
        OwnFolderDuplicate.find(in: locations, documents: PlaceWhere.ownDocuments, own: ownFolderId)
    }

    func finishWelcome() {
        services.defaults.welcomeDone = true
        showsWelcome = false
    }

    /// Reads the lists again.
    func refresh() async {
        do {
            async let locations = core.locations()
            async let connections = core.connections()
            async let vaults = core.vaults()
            async let backends = core.backends()
            // Without the folders that stand in as a sync's side: the core
            // makes and removes those, and they are not places (SPEC §16.5).
            self.locations = try await locations.filter { !$0.hidden }
            self.connections = try await connections
            self.vaults = try await vaults
            self.backends = try await backends
            loaded = true
            loadError = nil
        } catch {
            loadError = FerryError.from(error)
        }
    }

    private func follow() {
        eventTask?.cancel()
        let events = core.events()
        eventTask = Task { [weak self] in
            for await event in events {
                await self?.apply(event)
            }
        }
    }

    private func apply(_ event: Event) async {
        switch event {
        case .definitionsChanged, .connectionStateChanged, .missed:
            await refresh()
        case .vaultUnlocked, .vaultLocked:
            await refresh()
        case .settingChanged:
            await settings.load()
        case .appLockChanged(let locked):
            appLock.coreReported(locked: locked)
        default:
            break
        }
    }

    /// Resolves every picked folder's bookmark, opens the folder, and tells
    /// the core what changed: a fresh bookmark for a stale one, a new path
    /// for a folder the system moved. The ones that cannot be opened are
    /// noted, to be picked again (SPEC §19.6).
    func reopenFolders() async {
        var lost: Set<Int64> = []
        for location in locations where location.kind == .device && location.hasBookmark {
            guard let bookmark = try? await core.locationBookmark(id: location.id) else { continue }
            switch services.folders.open(bookmark: bookmark) {
            case .lost:
                lost.insert(location.id)
            case .open(let path, let fresh):
                let moved = path != Self.normalised(location.path)
                guard moved || fresh != nil else { continue }
                _ = try? await core.updateLocationBookmark(
                    id: location.id, bookmark: fresh ?? bookmark, path: moved ? path : nil)
            }
        }
        lostFolders = lost
        if !lost.isEmpty || locations.contains(where: { $0.kind == .device && $0.hasBookmark }) {
            await refresh()
        }
    }

    // MARK: iCloud Drive (SPEC §8.2)

    /// The name Ferry's own iCloud folder is added under.
    static var iCloudFolderName: String { String(localized: "iCloud Drive") }

    /// Whether iCloud Drive can be offered: the device is signed in.
    var iCloudAvailable: Bool { services.icloud.isSignedIn() }

    /// Ferry's own folder in iCloud Drive as a location, if it has been added.
    var iCloudFolder: LocationRecord? {
        locations.first { $0.kind == .device && ICloudNames.isOwnContainer(path: $0.path) }
    }

    /// Adds Ferry's own folder in iCloud Drive: the one that appears in the
    /// Files app and on every device of the account, needs no picking, and
    /// can be reached at any time (SPEC §19.6). Returns the one already
    /// there if it was added before.
    func addICloudFolder() async throws -> LocationRecord {
        if let iCloudFolder { return iCloudFolder }
        guard let folder = await services.icloud.ownFolder() else {
            throw FerryError.Unsupported(
                detail: ErrorDetail(
                    code: CloudCode.unavailable, retryable: true, path: nil,
                    message: "no iCloud account, or iCloud Drive is off"))
        }
        let record = try await core.addLocation(
            draft: LocationDraft(
                name: Self.iCloudFolderName, connectionId: nil,
                path: Self.normalised(folder.path(percentEncoded: false)),
                bookmark: nil, createFolder: true, probe: true))
        await refresh()
        return record
    }

    /// At launch: the container can be somewhere else after a restore or an
    /// update, as Ferry's own storage can. The location follows it.
    func reopenICloud() async {
        guard let location = iCloudFolder, let folder = await services.icloud.ownFolder() else { return }
        let path = Self.normalised(folder.path(percentEncoded: false))
        guard path != Self.normalised(location.path) else { return }
        _ = try? await core.updateLocationBookmark(id: location.id, bookmark: nil, path: path)
        await refresh()
    }

    // MARK: Sheets and the vault gate

    func present(_ sheet: SetupSheet) {
        afterUnlock = nil
        self.sheet = sheet
    }

    /// Asks for a vault's password because something needs the vault, and
    /// carries on with that thing once it is unlocked. Closed without
    /// unlocking, nothing more happens.
    func unlock(_ vaultId: Int64, then work: @escaping @MainActor () async -> Void) {
        sheet = .unlock(vaultId: vaultId)
        afterUnlock = (vaultId, work)
    }

    /// Asks every connection of which nothing is known yet whether it
    /// answers, once each: so that a connection that was tested as it was
    /// added, or has been syncing, is not shown as never checked. What is
    /// learned is kept by the core, as for a test the person asks for.
    func checkUnknownConnections() async {
        let unknown = connections.filter { $0.state == .unknown && $0.backendBuilt && !checked.contains($0.id) }
        guard !unknown.isEmpty else { return }
        for connection in unknown {
            checked.insert(connection.id)
            _ = try? await core.testConnection(id: connection.id).wait()
        }
        await refresh()
    }

    /// Told by the unlock sheet that a vault is open.
    func noteUnlocked(_ vaultId: Int64) {
        guard let waiting = afterUnlock, waiting.vaultId == vaultId else { return }
        afterUnlock = nil
        Task { await waiting.work() }
    }

    // MARK: Things several screens do

    /// The name and path of Ferry's own Documents folder as a location
    /// (SPEC §19.6, "In Ferry").
    static var ownFolderName: String { DeviceFolderName.current }

    /// At launch: Ferry's own folder is called what this kind of device
    /// calls it. A database made on an iPhone and restored to an iPad
    /// brings "On My iPhone" with it; a name the person chose is left.
    func fitOwnFolderName() async {
        guard let own = await ownFolder(),
            let right = DeviceFolderName.corrected(own.name, pad: DeviceFolderName.isPad)
        else { return }
        guard !locations.contains(where: { $0.name == right }) else { return }
        _ = try? await core.renameLocation(id: own.id, name: right)
        await refresh()
    }

    /// Ferry's own Documents folder as a location, if it has been added.
    func ownFolder() async -> LocationRecord? {
        guard let documents = try? await core.folders().documentsDir else { return nil }
        let wanted = Self.normalised(documents)
        // Not a picked folder that happens to be the same one: that is a
        // duplicate (`ownFolderDuplicates`), synced only while Ferry is open.
        return locations.first { $0.kind == .device && !$0.hasBookmark && Self.normalised($0.path) == wanted }
    }

    /// Adds Ferry's own Documents folder as a location: the ready-made first
    /// one. Returns the one that is there when it already exists.
    @discardableResult
    func addOwnFolder() async throws -> LocationRecord {
        if let existing = await ownFolder() {
            ownFolderId = existing.id
            return existing
        }
        let documents = try await core.folders().documentsDir
        let record = try await core.addLocation(
            draft: LocationDraft(
                name: Self.ownFolderName, connectionId: nil, path: Self.normalised(documents), bookmark: nil,
                createFolder: true, probe: true))
        services.defaults.ownFolderRemoved = false
        ownFolderId = record.id
        await refresh()
        return record
    }

    /// Makes a location of a folder from the system's picker.
    @discardableResult
    func addPickedFolder(_ url: URL, name: String? = nil) async throws -> LocationRecord {
        let folder = try services.folders.adopt(url)
        // Ferry's own storage, picked the long way round. A second
        // location over it would be a "picked folder": synced only while
        // Ferry is open, over files Ferry can sync at any time. The one
        // that is already there is used instead, and the person is told.
        if let own = await ownLocation(holding: folder.path) {
            services.folders.close(path: folder.path)
            ownFolderPicked = OwnFolderPicked(
                locationId: own.location.id, locationName: own.location.name, path: own.below)
            return own.location
        }
        let record = try await core.addLocation(
            draft: LocationDraft(
                name: name ?? folder.name, connectionId: nil, path: folder.path, bookmark: folder.bookmark,
                createFolder: false, probe: true))
        await refresh()
        return record
    }

    /// Ferry's own location that already holds a path: its folder under
    /// On My iPhone, or its folder in iCloud Drive.
    private func ownLocation(holding path: String) async -> (location: LocationRecord, below: String)? {
        if let documents = try? await core.folders().documentsDir,
            let below = PickedFolderName.below(path, in: documents), let own = try? await addOwnFolder()
        {
            return (own, below)
        }
        if let cloud = iCloudFolder, let below = PickedFolderName.below(path, in: cloud.path) {
            return (cloud, below)
        }
        return nil
    }

    /// At launch, once: a folder of another app's that was added while
    /// Ferry still named it by its name on disk is called "Documents".
    /// It is given the name the Files app shows, if it still has exactly
    /// the name Ferry gave it; a name somebody chose is left alone.
    func fitPickedFolderNames() async {
        var changed = false
        for location in locations where location.kind == .device && location.hasBookmark && !location.hidden {
            guard location.name == "Documents", let inside = PickedFolderName.appFolder(holding: location.path),
                inside.below.isEmpty, let shown = services.folders.shownName(path: location.path),
                shown != location.name, !shown.isEmpty, !locations.contains(where: { $0.name == shown })
            else { continue }
            if (try? await core.renameLocation(id: location.id, name: shown)) != nil { changed = true }
        }
        if changed { await refresh() }
    }

    /// Takes the folder the user picked again for a location whose grant was
    /// lost (SPEC §19.6): the location gets the new bookmark, and the new
    /// path when the folder is somewhere else now.
    func repickFolder(for id: Int64, url: URL) async throws {
        guard let location = location(id) else { throw CocoaError(.fileNoSuchFile) }
        let folder = try services.folders.adopt(url)
        _ = try await core.updateLocationBookmark(
            id: id, bookmark: folder.bookmark, path: folder.path == location.path ? nil : folder.path)
        lostFolders.remove(id)
        await refresh()
    }

    /// Removes a location, and the folder grant that went with it. No file
    /// is touched.
    func removeLocation(_ id: Int64) async throws {
        let path = location(id).flatMap { $0.kind == .device && $0.hasBookmark ? $0.path : nil }
        try await core.removeLocation(id: id)
        if id == ownFolderId {
            // On purpose, and remembered: launch does not put it back.
            services.defaults.ownFolderRemoved = true
            ownFolderId = nil
        }
        if let path { services.folders.close(path: path) }
        lostFolders.remove(id)
        if madeForVaults.contains(id) { await setMadeForVaults(madeForVaults.subtracting([id])) }
        await refresh()
    }

    // MARK: The locations Create Vault makes

    /// The setting that lists them, as a JSON array of location IDs. Under
    /// `app.`, which the core keeps for the apps' own values.
    static let vaultStorageKey = "app.vault_storage_locations"

    /// Notes that a location was made by Create Vault to hold a vault's
    /// encrypted files, and nothing else.
    func noteMadeForVault(_ locationId: Int64) async {
        await setMadeForVaults(madeForVaults.union([locationId]))
    }

    /// Locations to leave out of a list of places to browse: made for a
    /// vault's encrypted files, and still holding that vault. Its files are
    /// reached through the vault; the ciphertext is of no use to look at.
    /// Once the vault is removed the location shows again, so the files can
    /// be found.
    var hiddenStorageLocations: Set<Int64> {
        madeForVaults.intersection(vaults.map(\.vault.storageLocationId))
    }

    private func loadVaultStorage() async {
        madeForVaults = await VaultStorage.madeForVaults(core: core)
    }

    private func setMadeForVaults(_ ids: Set<Int64>) async {
        madeForVaults = ids
        let json = "[" + ids.sorted().map(String.init).joined(separator: ",") + "]"
        try? await core.setSetting(key: Self.vaultStorageKey, json: json)
    }

    private static func normalised(_ path: String) -> String {
        path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
    }
}

/// What the app was asked to show at launch, for `make ios-screenshot` and
/// the interface tests. A person never sets these.
///
///     -FerryWelcome show|skip      Welcome, whatever has been set up
///     -FerrySheet add-connection|add-folder|create-vault|add-vault|places|drive-setup|unlock:<id>|vault:<id>
///     -FerrySettings places|vaults|security|appearance|files|handbook|vault:<id>|connection:<id>|location:<id>
struct SetupLaunch: Sendable, Equatable {
    enum Welcome: String, Sendable {
        case automatic
        case show
        case skip
    }

    var welcome: Welcome = .automatic
    var sheet: SetupSheet?
    /// A screen inside Settings to open on.
    var settings: SettingsRoute?

    static let none = SetupLaunch(welcome: .skip, sheet: nil, settings: nil)

    static func fromProcess() -> SetupLaunch {
        var launch = SetupLaunch()
        if let welcome = LaunchArguments.string("FerryWelcome").flatMap(Welcome.init(rawValue:)) {
            launch.welcome = welcome
        }
        if let name = LaunchArguments.string("FerrySheet") {
            launch.sheet = sheet(named: name)
        }
        if let name = LaunchArguments.string("FerrySettings") {
            launch.settings = settings(named: name)
        }
        return launch
    }

    static func settings(named name: String) -> SettingsRoute? {
        let parts = name.split(separator: ":", maxSplits: 1)
        let id = parts.count > 1 ? Int64(parts[1]) : nil
        switch parts.first.map(String.init) {
        case "places": return .places
        case "quicksync": return .quickSync
        case "vaults": return .vaults
        case "security": return .security
        case "appearance": return .appearance
        case "files": return .files
        case "handbook": return .handbook
        case "notifications": return .notifications
        case "diagnostics": return .diagnostics
        case "background-runs": return .backgroundRuns
        case "vault": return id.map { .vault($0) }
        case "connection": return id.map { .connection($0) }
        case "location": return id.map { .location($0) }
        default: return nil
        }
    }

    static func sheet(named name: String) -> SetupSheet? {
        let parts = name.split(separator: ":", maxSplits: 1)
        let id = parts.count > 1 ? Int64(parts[1]) : nil
        switch parts.first.map(String.init) {
        case "add-connection": return .addConnection
        case "add-folder": return .addFolder
        case "create-vault": return .createVault(locationId: id)
        case "add-vault": return .addVault(locationId: id)
        case "places": return .places
        case "drive-setup": return .driveSetup
        case "unlock": return id.map { .unlock(vaultId: $0) }
        case "vault": return id.map { .vault(vaultId: $0) }
        default: return nil
        }
    }
}

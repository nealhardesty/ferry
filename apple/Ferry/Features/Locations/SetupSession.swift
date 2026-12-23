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

    var id: String {
        switch self {
        case .addConnection: "add-connection"
        case .addFolder: "add-folder"
        case .unlock(let id): "unlock-\(id)"
        case .createVault(let id): "create-vault-\(id ?? 0)"
        case .addVault(let id): "add-vault-\(id ?? 0)"
        case .vault(let id): "vault-\(id)"
        case .places: "places"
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

    /// The sheet that is up at the root of the app.
    var sheet: SetupSheet?
    /// Whether Welcome is showing (SPEC §22.3).
    var showsWelcome = false
    /// A location Browse is asked to open: set when a vault has just been
    /// made or unlocked from a setup screen and the user chose Open. Browse
    /// takes it and sets it back to `nil`.
    var openRequest: Int64?

    private var eventTask: Task<Void, Never>?
    private var started = false

    init(core: any CoreClient, services: SetupServices) {
        self.core = core
        self.services = services
        let settings = SettingsStore(core: core)
        self.settings = settings
        self.appLock = AppLockModel(core: core, settings: settings, authenticator: services.authenticator)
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
        await refresh()
        await settings.load()
        reopenFolders()
        await appLock.start()
        if launch.welcome == .show || (launch.welcome == .automatic && needsWelcome) {
            showsWelcome = true
        }
        if let sheet = launch.sheet { self.sheet = sheet }
    }

    /// Whether this looks like a first launch: Welcome has never been
    /// finished and nothing has been set up.
    var needsWelcome: Bool {
        loaded && !services.defaults.welcomeDone && locations.isEmpty && connections.isEmpty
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
            self.locations = try await locations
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

    /// Opens every picked folder again and notes the ones that are gone
    /// (SPEC §19.6).
    private func reopenFolders() {
        var lost: Set<Int64> = []
        for (id, check) in services.folders.reopenAll() {
            guard let location = location(id) else {
                // The location was removed while the bookmark stayed.
                services.folders.forget(locationId: id)
                continue
            }
            switch check {
            case .open(let path) where path == location.path:
                break
            case .open, .lost:
                // The core opens device folders by the path it was given and
                // has no call to change it (docs/handoff/ios-setup.md).
                lost.insert(id)
            }
        }
        lostFolders = lost
    }

    // MARK: Sheets and the vault gate

    func present(_ sheet: SetupSheet) {
        self.sheet = sheet
    }

    // MARK: Things several screens do

    /// The name and path of Ferry's own Documents folder as a location
    /// (SPEC §19.6, "In Ferry").
    static var ownFolderName: String {
        UIDevice.current.userInterfaceIdiom == .pad
            ? String(localized: "On My iPad") : String(localized: "On My iPhone")
    }

    /// Ferry's own Documents folder as a location, if it has been added.
    func ownFolder() async -> LocationRecord? {
        guard let documents = try? await core.folders().documentsDir else { return nil }
        let wanted = Self.normalised(documents)
        return locations.first { $0.kind == .device && Self.normalised($0.path) == wanted }
    }

    /// Adds Ferry's own Documents folder as a location: the ready-made first
    /// one. Returns the one that is there when it already exists.
    @discardableResult
    func addOwnFolder() async throws -> LocationRecord {
        if let existing = await ownFolder() { return existing }
        let documents = try await core.folders().documentsDir
        let record = try await core.addLocation(
            draft: LocationDraft(
                name: Self.ownFolderName, connectionId: nil, path: Self.normalised(documents), bookmark: nil,
                createFolder: true, probe: true))
        await refresh()
        return record
    }

    /// Makes a location of a folder from the system's picker.
    @discardableResult
    func addPickedFolder(_ url: URL, name: String? = nil) async throws -> LocationRecord {
        let folder = try services.folders.adopt(url)
        let record = try await core.addLocation(
            draft: LocationDraft(
                name: name ?? folder.name, connectionId: nil, path: folder.path, bookmark: folder.bookmark,
                createFolder: false, probe: true))
        services.folders.remember(folder, as: record.id)
        await refresh()
        return record
    }

    /// What choosing a lost folder again came to.
    enum Repick: Equatable, Sendable {
        /// The same folder: the location works again.
        case restored
        /// The system has the folder at another path now, and the core has
        /// no call to move a location, so it was added as a new one.
        case addedAsNew(LocationRecord)
    }

    /// Takes the folder the user picked again for a location whose grant was
    /// lost (SPEC §19.6).
    func repickFolder(for id: Int64, url: URL) async throws -> Repick {
        guard let location = location(id) else { throw CocoaError(.fileNoSuchFile) }
        let folder = try services.folders.adopt(url)
        if folder.path == location.path {
            services.folders.remember(folder, as: id)
            lostFolders.remove(id)
            return .restored
        }
        let record = try await core.addLocation(
            draft: LocationDraft(
                name: location.name, connectionId: nil, path: folder.path, bookmark: folder.bookmark,
                createFolder: false, probe: true))
        services.folders.remember(folder, as: record.id)
        await refresh()
        return .addedAsNew(record)
    }

    /// Removes a location, and the folder grant that went with it. No file
    /// is touched.
    func removeLocation(_ id: Int64) async throws {
        try await core.removeLocation(id: id)
        services.folders.forget(locationId: id)
        lostFolders.remove(id)
        await refresh()
    }

    private static func normalised(_ path: String) -> String {
        path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
    }
}

/// What the app was asked to show at launch, for `make ios-screenshot` and
/// the interface tests. A person never sets these.
///
///     -FerryWelcome show|skip      Welcome, whatever has been set up
///     -FerrySheet add-connection|add-folder|create-vault|add-vault|places|unlock:<id>|vault:<id>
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

    static func fromProcess(_ defaults: UserDefaults = .standard) -> SetupLaunch {
        var launch = SetupLaunch()
        if let welcome = defaults.string(forKey: "FerryWelcome").flatMap(Welcome.init(rawValue:)) {
            launch.welcome = welcome
        }
        if let name = defaults.string(forKey: "FerrySheet") {
            launch.sheet = sheet(named: name)
        }
        if let name = defaults.string(forKey: "FerrySettings") {
            launch.settings = settings(named: name)
        }
        return launch
    }

    static func settings(named name: String) -> SettingsRoute? {
        let parts = name.split(separator: ":", maxSplits: 1)
        let id = parts.count > 1 ? Int64(parts[1]) : nil
        switch parts.first.map(String.init) {
        case "places": return .places
        case "vaults": return .vaults
        case "security": return .security
        case "appearance": return .appearance
        case "files": return .files
        case "handbook": return .handbook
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
        case "unlock": return id.map { .unlock(vaultId: $0) }
        case "vault": return id.map { .vault(vaultId: $0) }
        default: return nil
        }
    }
}

import FerryCore
import Foundation
import Observation

/// One setting of SPEC §18: its key in the core's database, and the value to
/// show before the core has answered.
struct SettingKey<Value: Codable & Sendable & Equatable>: Sendable {
    let name: String
    let fallback: Value
}

extension SettingKey where Value == Bool {
    static let foldersFirst = SettingKey(name: "appearance.folders_first", fallback: true)
    static let showHidden = SettingKey(name: "appearance.show_hidden", fallback: true)
    static let embellishments = SettingKey(name: "appearance.embellishments", fallback: true)
    static let appLock = SettingKey(name: "security.app_lock", fallback: false)
    static let continueReading = SettingKey(name: "reading.continue", fallback: true)
    static let recentsEnabled = SettingKey(name: "recents.enabled", fallback: true)
    // Which notices become notifications (SPEC §18, §21.4).
    static let notifyOverdue = SettingKey(name: "sync.notify_overdue", fallback: true)
    static let notifyNeedsApproval = SettingKey(name: "notify.needs_approval", fallback: true)
    static let notifyConflict = SettingKey(name: "notify.conflict", fallback: true)
    static let notifyRunFailed = SettingKey(name: "notify.run_failed", fallback: true)
    static let notifyLockedVault = SettingKey(name: "notify.locked_vault", fallback: true)
    static let notifyRunFinished = SettingKey(name: "notify.run_finished", fallback: false)
    /// The app's own: list the locations Browse leaves out (`PlaceVisibility`).
    static let showStorageLocations = SettingKey(name: PlaceVisibility.showAllKey, fallback: false)
}

extension SettingKey where Value == Int {
    static let appLockAfterSecs = SettingKey(name: "security.app_lock_after_secs", fallback: 0)
    static let vaultLockAfterSecs = SettingKey(name: "security.vault_lock_after_secs", fallback: 600)
    static let transfersOnWifi = SettingKey(name: "transfers.at_once_wifi", fallback: 4)
    static let transfersOnMobile = SettingKey(name: "transfers.at_once_mobile", fallback: 2)
    static let recentFiles = SettingKey(name: "recents.files", fallback: 20)
    static let recentFolders = SettingKey(name: "recents.folders", fallback: 10)
    static let thumbnailCacheBytes = SettingKey(name: "thumbnails.cache_bytes", fallback: 500 * 1024 * 1024)
}

extension SettingKey where Value == Int? {
    /// Ask before a transfer larger than this on mobile data. `nil`: never ask.
    static let askAboveOnMobile = SettingKey(name: "transfers.ask_above_on_mobile", fallback: 100 * 1024 * 1024)
}

extension SettingKey where Value == String {
    static let theme = SettingKey(name: "appearance.theme", fallback: "system")
    static let defaultView = SettingKey(name: "appearance.default_view", fallback: "list")
    static let iconSize = SettingKey(name: "appearance.icon_size", fallback: "medium")
    static let appLockFallback = SettingKey(name: "security.app_lock_fallback", fallback: "passcode")
    static let remoteThumbnails = SettingKey(name: "thumbnails.remote", fallback: "wifi")
    /// What the Sync button of a repository writes (SPEC §11.2).
    static let gitCommitMessage = SettingKey(
        name: "git.commit_message", fallback: "Update from {device}: {count} files")
    static let logDetail = SettingKey(name: "diagnostics.log_detail", fallback: "normal")
}

extension SettingKey where Value == String? {
    static let deviceName = SettingKey(name: "general.device_name", fallback: nil)
    static let gitAuthorName = SettingKey(name: "git.author_name", fallback: nil)
    static let gitAuthorEmail = SettingKey(name: "git.author_email", fallback: nil)
    static let accentColour = SettingKey(name: "appearance.accent_colour", fallback: nil)
}

/// The settings of SPEC §18, as the screens read and change them.
///
/// Every value lives in the core's database; this holds what the core last
/// said, so a view can read a setting without waiting. A change shows at
/// once, goes to the core, and is put back if the core refuses it. A change
/// made anywhere else arrives as `Event.settingChanged` and is read again.
@MainActor
@Observable
final class SettingsStore {
    private let core: any SetupCore
    private var values: [String: String] = [:]
    private var defaults: [String: String] = [:]
    private var changed: Set<String> = []

    /// The settings under `app.` that a screen shows.
    private static let ownKeys = [
        PlaceVisibility.showAllKey, SettingKey.backupPasswords.name, SettingKey.backupProtect.name,
    ]

    /// Whether the core has answered at least once.
    private(set) var loaded = false
    /// Why the last read or change failed.
    var error: FerryError?

    init(core: any SetupCore) {
        self.core = core
    }

    /// Reads every setting from the core.
    func load() async {
        do {
            let records = try await core.settings()
            values = Dictionary(records.map { ($0.key, $0.valueJson) }, uniquingKeysWith: { $1 })
            defaults = Dictionary(records.map { ($0.key, $0.defaultJson) }, uniquingKeysWith: { $1 })
            changed = Set(records.filter(\.changed).map(\.key))
            // The app's own keys are not in the core's list: asked for by name.
            for key in Self.ownKeys {
                if let json = try? await core.settingJSON(key: key), json != "null" { values[key] = json }
            }
            loaded = true
        } catch {
            self.error = FerryError.from(error)
        }
    }

    /// The value in force: the user's, or the default.
    func value<Value>(_ key: SettingKey<Value>) -> Value {
        guard let json = values[key.name] else { return key.fallback }
        return Self.decode(json) ?? key.fallback
    }

    /// Whether the user changed this setting from its default.
    func isChanged<Value>(_ key: SettingKey<Value>) -> Bool {
        changed.contains(key.name)
    }

    /// Changes a setting. Returns whether the core took it.
    @discardableResult
    func set<Value>(_ key: SettingKey<Value>, to value: Value) async -> Bool {
        guard let json = Self.encode(value) else { return false }
        let before = values[key.name]
        guard before != json else { return true }
        values[key.name] = json
        do {
            try await core.setSetting(key: key.name, json: json)
            changed.insert(key.name)
            return true
        } catch {
            values[key.name] = before
            self.error = FerryError.from(error)
            return false
        }
    }

    /// Puts a setting back to its default.
    func reset<Value>(_ key: SettingKey<Value>) async {
        do {
            try await core.resetSetting(key: key.name)
            values[key.name] = defaults[key.name]
            changed.remove(key.name)
        } catch {
            self.error = FerryError.from(error)
        }
    }

    private static func decode<Value: Decodable>(_ json: String) -> Value? {
        try? JSONDecoder().decode(Value.self, from: Data(json.utf8))
    }

    private static func encode<Value: Encodable>(_ value: Value) -> String? {
        guard let data = try? JSONEncoder().encode(value) else { return nil }
        return String(data: data, encoding: .utf8)
    }
}

extension FerryError {
    /// Any error as the core's typed one: its own unchanged, anything else as
    /// a bug on the app's side.
    static func from(_ error: any Error) -> FerryError {
        (error as? FerryError) ?? .unexpected(error)
    }
}

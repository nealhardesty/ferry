import FerryCore
import Foundation

/// Where the copies of the configuration go (SPEC §13). Kept on this device
/// and not with the settings: another device cannot use this one's leave to
/// open a folder.
enum BackupPlace: Codable, Equatable, Sendable {
    /// `Backups` in Ferry's own folder in iCloud Drive. Needs no picking,
    /// is there on every device of the account, and stays when Ferry is
    /// deleted.
    case iCloud
    /// A folder from the system's picker.
    case picked(bookmark: Data, name: String)
    /// A folder of one of Ferry's locations.
    case location(id: Int64, path: String)

    /// The folder for the copies in Ferry's own iCloud folder.
    static let folderName = "Backups"

    /// Whether Ferry may open it with the app closed: a picked folder only
    /// while Ferry is on the screen (SPEC §19.6).
    func isOpenInBackground(_ locations: [LocationRecord]) -> Bool {
        switch self {
        case .iCloud: true
        case .picked: false
        case .location(let id, _): locations.first { $0.id == id }.map { !$0.hasBookmark } ?? false
        }
    }
}

/// What the app remembers about backups on this device.
extension SetupDefaults {
    var backupPlace: BackupPlace? {
        get { decoded("FerryBackupPlace") }
        nonmutating set { encode(newValue, "FerryBackupPlace") }
    }

    /// What the last copy does not hold, by name, for the screen that says
    /// so. Names only.
    var backupAsked: [BackupLacks] {
        get { decoded("FerryBackupLacks") ?? [] }
        nonmutating set { encode(newValue.isEmpty ? nil : newValue, "FerryBackupLacks") }
    }

    /// What is left to do after a restore.
    var restoreLeft: RestoreLeft? {
        get { decoded("FerryRestoreLeft") }
        nonmutating set { encode(newValue, "FerryRestoreLeft") }
    }
}

/// One thing that is not in a backup and will be asked for.
struct BackupLacks: Codable, Hashable, Sendable {
    enum Kind: String, Codable, Sendable {
        case password, sshKey, signIn, vaultPassword, sharePassword, token

        init(_ kind: BackupAskedKind) {
            self =
                switch kind {
                case .password: .password
                case .sshKey: .sshKey
                case .signIn: .signIn
                case .vaultPassword: .vaultPassword
                case .sharePassword: .sharePassword
                case .token: .token
                }
        }
    }

    var kind: Kind
    var name: String

    init(kind: Kind, name: String) {
        self.kind = kind
        self.name = name
    }

    init(_ asked: BackupAsked) { self.init(kind: Kind(asked.kind), name: asked.name) }
}

extension SettingKey where Value == Bool {
    /// The app's own two choices for a backup. They travel in it.
    static let backupPasswords = SettingKey(name: "app.backup.passwords", fallback: true)
    static let backupProtect = SettingKey(name: "app.backup.protect", fallback: true)
}

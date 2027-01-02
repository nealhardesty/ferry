import FerryCore
import Foundation

/// What a backup of the configuration asks of the core (SPEC §13,
/// ARCHITECTURE §9.2, "Backups"): writing one file with everything a person
/// set up, looking into one, and bringing back what was chosen.
///
/// Which folder the copies go into, and when, is the app's (`BackupMaker`).
protocol BackupCore: Sendable {
    // MARK: Writing

    /// Writes a backup to a file on this device, whole or not at all.
    func writeBackup(to file: URL, options: BackupOptions) async throws -> BackupWritten
    /// What to call a copy made now.
    func backupFileName(encrypted: Bool) async throws -> String
    /// Of the names in the folder of the copies, those of this device to
    /// remove so that the newest `keep` stay. Ask only once the new one is
    /// there.
    func oldBackups(names: [String], keep: UInt32) async throws -> [String]

    // MARK: Copies made by themselves

    /// Cheap, and reads no secret.
    func backupStatus() async throws -> BackupStatus
    func noteBackupMade(fingerprint: String) async throws
    func noteBackupFailed(code: String) async throws
    /// Nothing gives it out again. `nil` forgets it.
    func keepBackupPassphrase(_ passphrase: String?) async throws
    func hasBackupPassphrase() async throws -> Bool

    // MARK: A folder of Ferry's as the place for them

    /// The names of everything in a folder of a location.
    func backupNames(in folder: ItemPlace) async throws -> [String]
    /// Sends a file there, whole or not at all. Nothing is replaced.
    func putBackup(_ file: URL, at place: ItemPlace) async throws
    func removeBackup(at place: ItemPlace) async throws

    // MARK: Bringing back

    /// Reads a file and changes nothing. With no passphrase the kept one is
    /// tried. What it answers holds the file's secrets in memory: let go of
    /// it when the screen closes.
    func openBackup(at file: URL, passphrase: String?) async throws -> any BackupFileProtocol
    /// Picks the folder of a device location that came from a backup, and
    /// makes the folders in it that syncs use.
    func pickLocationFolder(id: Int64, path: String, bookmark: Data?) async throws -> LocationRecord
    /// The repositories from a backup that were not cloned here yet.
    func restoredRepositories() async throws -> [RestoredRepository]
    func cloneRestoredRepository(id: String) async throws -> any GitCloneRun
    func forgetRestoredRepository(id: String) async throws
}

/// Codes a screen acts on, and not only shows.
enum BackupCode {
    static let needed = "backup.passphrase.needed"
    static let wrong = "backup.passphrase.wrong"
    static let noneKept = "backup.passphrase.none-kept"
    /// A folder from a backup that was not picked on this device.
    static let notPicked = "store.unreachable.folder_not_picked"
}

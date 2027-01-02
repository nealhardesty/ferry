import FerryCore
import Foundation

/// The backup half of `LiveCore`: every call goes to the generated `Core`.
extension LiveCore {
    func writeBackup(to file: URL, options: BackupOptions) async throws -> BackupWritten {
        try await running().writeBackup(destination: file.path(percentEncoded: false), options: options)
    }

    func backupFileName(encrypted: Bool) async throws -> String {
        try await running().backupFileName(encrypted: encrypted)
    }

    func oldBackups(names: [String], keep: UInt32) async throws -> [String] {
        try await running().oldBackups(names: names, keep: keep)
    }

    func backupStatus() async throws -> BackupStatus { try await running().backupStatus() }

    func noteBackupMade(fingerprint: String) async throws {
        try await running().noteBackupMade(fingerprint: fingerprint)
    }

    func noteBackupFailed(code: String) async throws { try await running().noteBackupFailed(code: code) }

    func keepBackupPassphrase(_ passphrase: String?) async throws {
        try await running().keepBackupPassphrase(passphrase: passphrase)
    }

    func hasBackupPassphrase() async throws -> Bool { try await running().hasBackupPassphrase() }

    // MARK: A folder of Ferry's as the place for them

    func backupNames(in folder: ItemPlace) async throws -> [String] {
        let core = try running()
        var names: [String] = []
        var cursor: String?
        repeat {
            let page = try await core.list(
                locationId: folder.locationId, path: folder.path,
                request: ListRequest(cursor: cursor, limit: 1000, sort: .name))
            names += page.entries.map(\.name)
            cursor = page.next
        } while cursor != nil
        return names
    }

    func putBackup(_ file: URL, at place: ItemPlace) async throws {
        _ = try await LiveBrowse.waiting(
            for: running().upload(
                localPath: file.path(percentEncoded: false), locationId: place.locationId, path: place.path,
                overwrite: false))
    }

    func removeBackup(at place: ItemPlace) async throws {
        _ = try await LiveBrowse.waiting(
            for: running().delete(locationId: place.locationId, path: place.path, recursive: false))
    }

    // MARK: Bringing back

    func openBackup(at file: URL, passphrase: String?) async throws -> any BackupFileProtocol {
        try await running().openBackup(path: file.path(percentEncoded: false), passphrase: passphrase)
    }

    func pickLocationFolder(id: Int64, path: String, bookmark: Data?) async throws -> LocationRecord {
        try await running().pickLocationFolder(id: id, path: path, bookmark: bookmark, createFolder: true)
    }

    func restoredRepositories() async throws -> [RestoredRepository] {
        try await running().restoredRepositories()
    }

    func cloneRestoredRepository(id: String) async throws -> any GitCloneRun {
        // Listening before it begins, so that no progress is missed.
        let events = events()
        let run = try running().cloneRestoredRepository(id: id, locationId: nil, parentPath: "")
        return LiveCloneRun(run: run, events: events)
    }

    func forgetRestoredRepository(id: String) async throws {
        try await running().forgetRestoredRepository(id: id)
    }
}

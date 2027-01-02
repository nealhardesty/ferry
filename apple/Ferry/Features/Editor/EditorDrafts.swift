import CryptoKit
import FerryCore
import Foundation
import Synchronization

/// Text that was being edited and had not been saved (SPEC §22.2: "An
/// unsaved buffer is kept on disk if the app is closed, and offered back on
/// next launch").
struct EditorDraft: Codable, Sendable, Equatable, Identifiable {
    var locationId: Int64
    var path: String
    var text: String
    /// When it was kept, in milliseconds since 1970.
    var keptAtMs: Int64
    /// What the file looked like when it was opened: a draft made against
    /// another version of the file says so when it is offered.
    var seenSize: UInt64?
    var seenModifiedMs: Int64?
    var seenVersion: String?
    /// The number of the place it was opened at. Missing in a draft from
    /// before places had numbers: the first one.
    var seenPlace: Int64?
    /// A vault locked while it was being written: it goes back into the
    /// editor by itself, as the person left it, and is not offered.
    var returns: Bool?

    var id: String { EditorDrafts.key(locationId: locationId, path: path) }
    var name: String { FileNames.name(of: path) }
    var seen: FileStamp {
        FileStamp(size: seenSize, modifiedMs: seenModifiedMs, version: seenVersion, place: seenPlace ?? 0)
    }
}

/// Somewhere drafts are kept.
protocol DraftKeeping: Sendable {
    func draft(locationId: Int64, path: String) -> EditorDraft?
    func keep(_ draft: EditorDraft)
    func remove(locationId: Int64, path: String)
    func all() -> [EditorDraft]
}

/// Where a file's draft may be kept.
///
/// **A file inside a vault never has a draft on disk** (SPEC §10.5: nothing
/// of a vault is written to the device decrypted). Its draft is held in
/// memory: it survives the editor being closed by mistake and the vault
/// being locked, and goes when it is saved or discarded, when the vault is
/// removed, or when the app ends. While the vault is locked nothing shows
/// it, nor names its file. Every other file's draft is a file in
/// Ferry's private storage, protected like the rest of it and left out of
/// backups.
enum EditorDrafts {
    static let memory = MemoryDrafts()
    static let disk = DiskDrafts(folder: folder)

    static var folder: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appending(path: "Drafts", directoryHint: .isDirectory)
    }

    /// Whether a location's files may have drafts on disk. A vault's inside
    /// may not, nor a folder inside one, nor a location nobody can vouch
    /// for: when in doubt, memory.
    static func mayKeepOnDisk(locationId: Int64, among locations: [LocationRecord]) -> Bool {
        var seen = Set<Int64>()
        var next: Int64? = locationId
        while let id = next {
            guard seen.insert(id).inserted, let location = locations.first(where: { $0.id == id }) else {
                return false
            }
            if location.kind == .vault || location.vaultId != nil { return false }
            next = location.parentLocationId
        }
        return true
    }

    static func keeper(locationId: Int64, among locations: [LocationRecord]) -> any DraftKeeping {
        mayKeepOnDisk(locationId: locationId, among: locations) ? disk : memory
    }

    static func key(locationId: Int64, path: String) -> String {
        let digest = SHA256.hash(data: Data("\(locationId):\(path)".utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }
}

/// Drafts as files in Ferry's private storage: one each, written whole and
/// atomically, unreadable while the device is locked, never in a backup.
final class DiskDrafts: DraftKeeping {
    private let folder: URL
    private let lock = Mutex(())

    init(folder: URL) {
        self.folder = folder
    }

    private func url(_ locationId: Int64, _ path: String) -> URL {
        folder.appending(path: EditorDrafts.key(locationId: locationId, path: path) + ".json")
    }

    func draft(locationId: Int64, path: String) -> EditorDraft? {
        lock.withLock { _ in read(url(locationId, path)) }
    }

    func keep(_ draft: EditorDraft) {
        lock.withLock { _ in
            do {
                var folder = folder
                try FileManager.default.createDirectory(
                    at: folder, withIntermediateDirectories: true,
                    attributes: [.protectionKey: FileProtectionType.complete])
                var values = URLResourceValues()
                values.isExcludedFromBackup = true
                try? folder.setResourceValues(values)
                let data = try JSONEncoder().encode(draft)
                try data.write(to: url(draft.locationId, draft.path), options: [.atomic, .completeFileProtection])
            } catch {
                // A draft is a courtesy. Failing to keep one must not get
                // in the way of the editing it is there to protect.
            }
        }
    }

    func remove(locationId: Int64, path: String) {
        lock.withLock { _ in try? FileManager.default.removeItem(at: url(locationId, path)) }
    }

    func all() -> [EditorDraft] {
        lock.withLock { _ in
            let files =
                (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
            return files.filter { $0.pathExtension == "json" }.compactMap(read)
                .sorted { $0.keptAtMs > $1.keptAtMs }
        }
    }

    private func read(_ url: URL) -> EditorDraft? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(EditorDraft.self, from: data)
    }
}

/// Drafts held in memory only: for files inside vaults.
final class MemoryDrafts: DraftKeeping {
    private let drafts = Mutex<[String: EditorDraft]>([:])

    func draft(locationId: Int64, path: String) -> EditorDraft? {
        drafts.withLock { $0[EditorDrafts.key(locationId: locationId, path: path)] }
    }

    func keep(_ draft: EditorDraft) {
        drafts.withLock { $0[draft.id] = draft }
    }

    func remove(locationId: Int64, path: String) {
        _ = drafts.withLock { $0.removeValue(forKey: EditorDrafts.key(locationId: locationId, path: path)) }
    }

    func all() -> [EditorDraft] {
        drafts.withLock { Array($0.values) }
    }

    /// The vault these places are in was removed: the text can go nowhere.
    func forget(in places: Set<Int64>) {
        drafts.withLock { all in all = all.filter { !places.contains($0.value.locationId) } }
    }
}

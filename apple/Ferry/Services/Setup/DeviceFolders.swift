import Foundation
import Synchronization

/// A folder the user picked in the system's picker, ready to become a
/// location (SPEC §8.1).
struct PickedFolder: Sendable, Equatable {
    /// The folder's own name, offered as the location's name.
    let name: String
    /// Its full path, which is what the core's device backend opens.
    let path: String
    /// The bookmark that lets Ferry open it again after a restart.
    let bookmark: Data
}

/// What a remembered folder turned out to be at launch (SPEC §19.6: "Ferry
/// checks each bookmark on launch and asks again when one has gone stale").
enum FolderCheck: Sendable, Equatable {
    /// Open, at this path. When that is not the path the core has for the
    /// location, the system has moved the folder.
    case open(path: String)
    /// The bookmark no longer resolves, or access was refused: the folder
    /// must be picked again.
    case lost
}

/// Access to folders outside Ferry's own storage (SPEC §8.1, §19.6).
///
/// iOS lets an app into a picked folder only between "start accessing" and
/// "stop accessing", and remembers the grant as a bookmark. The core opens
/// device folders by path and has no call yet for opening an access window
/// around each operation (ARCHITECTURE §9.3, "Folder access"), so the app
/// holds every picked folder open for as long as it runs. The core is given
/// the bookmark too, but does not hand it back, so the app keeps its own copy
/// beside the database. A bookmark is not a secret.
protocol DeviceFolders: Sendable {
    /// Takes a URL from the system's folder picker: opens it, makes its
    /// bookmark.
    func adopt(_ url: URL) throws -> PickedFolder
    /// Remembers the bookmark for the location the core made from it.
    func remember(_ folder: PickedFolder, as locationId: Int64)
    /// Closes and forgets a location's folder.
    func forget(locationId: Int64)
    /// Opens every remembered folder again, at launch.
    func reopenAll() -> [Int64: FolderCheck]
}

/// The real one.
final class SystemDeviceFolders: DeviceFolders {
    private struct State {
        var open: [String: URL] = [:]
    }

    private let state = Mutex(State())
    private let file: URL

    init(directory: URL? = nil) {
        let base =
            directory
            ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        file = base.appending(path: "folder-bookmarks.plist")
    }

    func adopt(_ url: URL) throws -> PickedFolder {
        guard url.startAccessingSecurityScopedResource() else {
            throw CocoaError(.fileReadNoPermission)
        }
        do {
            let bookmark = try url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
            let path = url.path(percentEncoded: false)
            state.withLock { $0.open[path] = url }
            return PickedFolder(name: url.lastPathComponent, path: Self.trimmed(path), bookmark: bookmark)
        } catch {
            url.stopAccessingSecurityScopedResource()
            throw error
        }
    }

    func remember(_ folder: PickedFolder, as locationId: Int64) {
        var all = stored()
        all[String(locationId)] = folder.bookmark
        store(all)
    }

    func forget(locationId: Int64) {
        var all = stored()
        guard let bookmark = all.removeValue(forKey: String(locationId)) else { return }
        store(all)
        var stale = false
        if let url = try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &stale) {
            let open = state.withLock { $0.open.removeValue(forKey: url.path(percentEncoded: false)) }
            (open ?? url).stopAccessingSecurityScopedResource()
        }
    }

    func reopenAll() -> [Int64: FolderCheck] {
        var result: [Int64: FolderCheck] = [:]
        var all = stored()
        var rewritten = false
        for (key, bookmark) in all {
            guard let id = Int64(key) else { continue }
            var stale = false
            guard let url = try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &stale),
                url.startAccessingSecurityScopedResource()
            else {
                result[id] = .lost
                continue
            }
            let path = url.path(percentEncoded: false)
            state.withLock { $0.open[path] = url }
            if stale,
                let fresh = try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
            {
                all[key] = fresh
                rewritten = true
            }
            result[id] = .open(path: Self.trimmed(path))
        }
        if rewritten { store(all) }
        return result
    }

    private static func trimmed(_ path: String) -> String {
        path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
    }

    private func stored() -> [String: Data] {
        guard let data = try? Data(contentsOf: file),
            let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Data]
        else { return [:] }
        return plist
    }

    private func store(_ all: [String: Data]) {
        guard let data = try? PropertyListSerialization.data(fromPropertyList: all, format: .binary, options: 0)
        else { return }
        try? FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? data.write(to: file, options: .atomic)
    }
}

/// A stand-in for previews and tests: remembers in memory, opens nothing.
final class PreviewDeviceFolders: DeviceFolders {
    private let remembered = Mutex<[Int64: PickedFolder]>([:])
    let checks: [Int64: FolderCheck]

    init(checks: [Int64: FolderCheck] = [:]) {
        self.checks = checks
    }

    func adopt(_ url: URL) throws -> PickedFolder {
        PickedFolder(name: url.lastPathComponent, path: url.path(percentEncoded: false), bookmark: Data([1, 2, 3]))
    }

    func remember(_ folder: PickedFolder, as locationId: Int64) {
        remembered.withLock { $0[locationId] = folder }
    }

    func forget(locationId: Int64) {
        remembered.withLock { $0[locationId] = nil }
    }

    func reopenAll() -> [Int64: FolderCheck] { checks }

    func isRemembered(_ locationId: Int64) -> Bool {
        remembered.withLock { $0[locationId] != nil }
    }
}

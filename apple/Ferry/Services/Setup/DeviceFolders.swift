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

/// The name a picked folder is offered as a location (SPEC §8.1): the one
/// the Files app shows, which for an app's own folder is the app's name
/// and not the "Documents" it is called on disk.
enum PickedFolderName {
    /// - `shown`: the folder's name as the system shows it, when it can be read.
    /// - `onDisk`: the last part of its path.
    /// - `app`: for a folder deeper inside another app's folder, that app's
    ///   name as the system shows it, when it can be read.
    static func name(shown: String?, onDisk: String, app: String? = nil) -> String {
        let own = shown.flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 } ?? onDisk
        guard let app, !app.isEmpty, app != own else { return own }
        return app + " › " + own
    }

    /// The top of the app's folder that holds a path, and what is below
    /// it: an app's files under On My iPhone are in its container's
    /// `Documents`. `nil` for a path that is in no app's folder.
    static func appFolder(holding path: String) -> (root: String, below: String)? {
        let parts = path.split(separator: "/").map(String.init)
        guard let at = parts.firstIndex(of: "Application"), at >= 2, parts[at - 1] == "Data",
            parts[at - 2] == "Containers", parts.count > at + 2, parts[at + 2] == "Documents"
        else { return nil }
        return ("/" + parts[...(at + 2)].joined(separator: "/"), parts[(at + 3)...].joined(separator: "/"))
    }

    /// Where a path is inside a folder: "" for the folder itself, the
    /// path below it for something inside, `nil` for anything else. The
    /// same folder reached with and without `/private` is the same folder.
    static func below(_ path: String, in folder: String) -> String? {
        func plain(_ path: String) -> [Substring] {
            let parts = path.split(separator: "/")
            return parts.first == "private" ? Array(parts.dropFirst()) : parts
        }
        let inner = plain(path)
        let outer = plain(folder)
        guard !outer.isEmpty, inner.count >= outer.count, Array(inner.prefix(outer.count)) == outer else { return nil }
        return inner.dropFirst(outer.count).joined(separator: "/")
    }
}

/// What a location's bookmark turned out to be at launch (SPEC §19.6: "Ferry
/// checks each bookmark on launch and asks again when one has gone stale").
enum FolderCheck: Sendable, Equatable {
    /// Open, at this path. `fresh` is a new bookmark when the system said
    /// the old one was stale: the core is to be given it.
    case open(path: String, fresh: Data?)
    /// The bookmark no longer resolves, or access was refused: the folder
    /// must be picked again.
    case lost
}

/// Access to folders outside Ferry's own storage (SPEC §8.1, §19.6).
///
/// iOS lets an app into a picked folder only between "start accessing" and
/// "stop accessing", and remembers the grant as a bookmark. The core keeps
/// the bookmark with the location (`location_bookmark`) and opens the folder
/// by path, so the app resolves every bookmark at launch and holds each
/// folder open for as long as it runs. Nothing is kept here but the open
/// handles.
protocol DeviceFolders: Sendable {
    /// Takes a URL from the system's folder picker: opens it, makes its
    /// bookmark.
    func adopt(_ url: URL) throws -> PickedFolder
    /// Resolves a bookmark and opens its folder.
    func open(bookmark: Data) -> FolderCheck
    /// Closes the folder at a path, when its location is removed.
    func close(path: String)
    /// The name the system shows for a folder Ferry has open, when it has one.
    func shownName(path: String) -> String?
}

/// The real one.
final class SystemDeviceFolders: DeviceFolders {
    private let open = Mutex<[String: URL]>([:])

    init() {
        // Until 2026-12 the app kept its own copy of every bookmark here.
        // The core holds them now; the copy is only stale data.
        if let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first {
            try? FileManager.default.removeItem(at: support.appending(path: "folder-bookmarks.plist"))
        }
    }

    func adopt(_ url: URL) throws -> PickedFolder {
        guard url.startAccessingSecurityScopedResource() else {
            throw CocoaError(.fileReadNoPermission)
        }
        do {
            let bookmark = try url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
            let path = Self.trimmed(url.path(percentEncoded: false))
            hold(url, at: path)
            // Named as the Files app names it: an app's folder is the
            // app's name there, and "Documents" on disk.
            var app: String?
            if let inside = PickedFolderName.appFolder(holding: path), !inside.below.isEmpty {
                app = Self.shown(URL(fileURLWithPath: inside.root, isDirectory: true))
            }
            let name = PickedFolderName.name(shown: Self.shown(url), onDisk: url.lastPathComponent, app: app)
            return PickedFolder(name: name, path: path, bookmark: bookmark)
        } catch {
            url.stopAccessingSecurityScopedResource()
            throw error
        }
    }

    func open(bookmark: Data) -> FolderCheck {
        var stale = false
        guard let url = try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &stale),
            url.startAccessingSecurityScopedResource()
        else { return .lost }
        let path = Self.trimmed(url.path(percentEncoded: false))
        hold(url, at: path)
        let fresh =
            stale ? try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil) : nil
        return .open(path: path, fresh: fresh)
    }

    func close(path: String) {
        open.withLock { $0.removeValue(forKey: path) }?.stopAccessingSecurityScopedResource()
    }

    func shownName(path: String) -> String? {
        Self.shown(open.withLock { $0[path] } ?? URL(fileURLWithPath: path, isDirectory: true))
    }

    private static func shown(_ url: URL) -> String? {
        (try? url.resourceValues(forKeys: [.localizedNameKey]))?.localizedName
    }

    /// Keeps one access window per path: a second grant of the same folder
    /// gives back the one it replaces.
    private func hold(_ url: URL, at path: String) {
        let replaced = open.withLock { $0.updateValue(url, forKey: path) }
        replaced?.stopAccessingSecurityScopedResource()
    }

    private static func trimmed(_ path: String) -> String {
        path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
    }
}

#if DEBUG
    /// A stand-in for previews and tests: opens nothing. A bookmark is the
    /// UTF-8 of the path it resolves to; `moved` sends a path somewhere else,
    /// as the system does when it moves a folder, and `lost` cannot be opened.
    final class PreviewDeviceFolders: DeviceFolders {
        private let state: Mutex<State>

        private struct State {
            var moved: [String: String]
            var lost: Set<String>
            var closed: [String] = []
        }

        init(moved: [String: String] = [:], lost: Set<String> = []) {
            state = Mutex(State(moved: moved, lost: lost))
        }

        static func bookmark(for path: String) -> Data { Data(path.utf8) }

        func adopt(_ url: URL) throws -> PickedFolder {
            let path = url.path(percentEncoded: false)
            return PickedFolder(name: url.lastPathComponent, path: path, bookmark: Self.bookmark(for: path))
        }

        func open(bookmark: Data) -> FolderCheck {
            let path = String(decoding: bookmark, as: UTF8.self)
            return state.withLock { state in
                if state.lost.contains(path) { return .lost }
                if let now = state.moved[path] { return .open(path: now, fresh: Self.bookmark(for: now)) }
                return .open(path: path, fresh: nil)
            }
        }

        func close(path: String) {
            state.withLock { $0.closed.append(path) }
        }

        var closedPaths: [String] { state.withLock { $0.closed } }

        func shownName(path: String) -> String? { nil }
    }
#endif

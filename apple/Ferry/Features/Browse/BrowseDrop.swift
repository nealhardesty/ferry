import CoreTransferable
import FerryCore
import SwiftUI
import Synchronization
import UniformTypeIdentifiers

extension UTType {
    /// Rows of Ferry being dragged inside Ferry: between panes, onto a
    /// folder, onto a place in the sidebar. Declared in Info.plist.
    static let ferryItems = UTType(exportedAs: "com.roadwaffle.ferry.items")
}

/// What is dragged out of a list: the rows, by place. Inside Ferry a drop
/// becomes a queued copy or move; another app is given the file itself.
struct DraggedItems: Codable, Sendable, Transferable {
    var locationId: Int64
    var paths: [String]
    /// The first file's name, so another app sees a file with a name.
    var name: String

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .ferryItems)
        // For other apps: the first file, fetched when the drop asks for it.
        FileRepresentation(exportedContentType: .data) { dragged in
            try await SentTransferredFile(DragBridge.file(for: dragged))
        }
        .suggestedFileName { $0.name }
    }
}

/// What a folder accepts: Ferry's own rows, or files from another app.
enum DroppedThing: Transferable, Sendable {
    case items(DraggedItems)
    case file(URL)

    static var transferRepresentation: some TransferRepresentation {
        ProxyRepresentation(importing: { (items: DraggedItems) in DroppedThing.items(items) })
        FileRepresentation(importedContentType: .item) { received in
            // The system's copy goes when this returns: keep one of our own.
            let folder = FileManager.default.temporaryDirectory.appending(
                path: "drop-\(UUID().uuidString)", directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let kept = folder.appending(path: received.file.lastPathComponent)
            try FileManager.default.copyItem(at: received.file, to: kept)
            return DroppedThing.file(kept)
        }
    }
}

/// Lets a drag that leaves the app fetch its file. `Transferable` exports
/// run with no view and no environment, so the core is kept here for them.
enum DragBridge {
    private static let core = Mutex<(any BrowseCore)?>(nil)

    static func set(_ core: any BrowseCore) {
        self.core.withLock { $0 = core }
    }

    static func file(for dragged: DraggedItems) async throws -> URL {
        guard let core = core.withLock({ $0 }), let path = dragged.paths.first else {
            throw CocoaError(.fileNoSuchFile)
        }
        let entry = try await core.stat(locationId: dragged.locationId, path: path)
        let opened = try await core.openFile(item: LiveBrowse.item(entry, locationId: dragged.locationId)) { _ in }
        return try ExportedFile.url(for: opened)
    }
}

/// A file on disk for handing to another app: the opened file itself, or,
/// for bytes held in memory (a vault's file), a copy the user has asked to
/// take out (SPEC §10.5: "by the user's choice").
enum ExportedFile {
    static func url(for opened: OpenedFile) throws -> URL {
        switch opened.content {
        case .file(let url):
            return url
        case .memory(let data):
            let folder = FileManager.default.temporaryDirectory.appending(
                path: "export-\(UUID().uuidString)", directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let url = folder.appending(path: opened.item.name)
            try data.write(to: url, options: [.atomic, .completeFileProtection])
            return url
        }
    }
}

/// What to do with a drop, decided apart from any view so it can be tested.
enum DropPlan: Equatable {
    case nothing
    /// Queue a copy or a move of Ferry's own rows.
    case transfer(location: Int64, paths: [String], move: Bool)
    /// Bring files in from outside.
    case importing([URL])

    /// Rows dropped within their own location move; onto another location
    /// they copy, as the Files app does. Rows dropped on the folder they
    /// are already in, or on themselves, do nothing.
    static func plan(for things: [DroppedThing], onto destination: ItemPlace) -> [DropPlan] {
        var plans: [DropPlan] = []
        var files: [URL] = []
        for thing in things {
            switch thing {
            case .file(let url):
                files.append(url)
            case .items(let dragged):
                let paths = dragged.paths.filter { path in
                    if dragged.locationId != destination.locationId { return true }
                    let inPlace = FileNames.parent(of: path) == destination.path
                    let ontoItself = destination.path == path || destination.path.hasPrefix(path + "/")
                    return !inPlace && !ontoItself
                }
                if !paths.isEmpty {
                    plans.append(
                        .transfer(
                            location: dragged.locationId, paths: paths,
                            move: dragged.locationId == destination.locationId))
                }
            }
        }
        if !files.isEmpty { plans.append(.importing(files)) }
        return plans
    }
}

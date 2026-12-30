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

/// What is dragged out of a list: rows, by place. Inside Ferry a drop
/// becomes a queued copy or move; another app is given the file itself.
///
/// A drag of several selected rows carries one of these for each row
/// (`dragContainer`, in `FolderViews`), each with one path, so that another
/// app is given **every** file and not only the first: the system asks each
/// item of a drag for one file. Inside Ferry the drop puts them back
/// together into one job (`DropPlan`).
struct DraggedItems: Codable, Sendable, Transferable, Identifiable {
    var locationId: Int64
    var paths: [String]
    /// The first file's name, so another app sees a file with a name.
    var name: String

    /// The row it was made from, within its folder.
    var id: String { paths.first ?? "" }

    /// One for each row that is dragged: the selection when the row under
    /// the finger is part of it, that row alone when it is not.
    static func each(of ids: [String], in items: [BrowseItem]) -> [DraggedItems] {
        let wanted = Set(ids)
        // A damaged file cannot be read, so it is not given to anyone. A
        // share is not dragged: a drop inside its server would be a move.
        // A link or a Google document has no content to give.
        return items.filter {
            wanted.contains($0.path) && !$0.isDamaged && !$0.isShare && ($0.kind == .file || $0.kind == .folder)
        }.map {
            DraggedItems(locationId: $0.locationId, paths: [$0.path], name: $0.name)
        }
    }

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .ferryItems)
        // For other apps: the file, fetched when the drop asks for it.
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
        var files: [URL] = []
        // Rows arrive one to an item when several are dragged: those of one
        // location become one job, in the order they were dragged.
        var order: [Int64] = []
        var byLocation: [Int64: [String]] = [:]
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
                guard !paths.isEmpty else { continue }
                if byLocation[dragged.locationId] == nil { order.append(dragged.locationId) }
                let known = Set(byLocation[dragged.locationId] ?? [])
                byLocation[dragged.locationId, default: []] += paths.filter { !known.contains($0) }
            }
        }
        var plans: [DropPlan] = order.map { location in
            .transfer(location: location, paths: byLocation[location] ?? [], move: location == destination.locationId)
        }
        if !files.isEmpty { plans.append(.importing(files)) }
        return plans
    }
}

import FerryCore
import SwiftUI

/// The actions on an item (SPEC §17.1), in one place, so the long-press
/// menu, the selection toolbar, swipes and the keyboard all do the same
/// thing under the same name.
@MainActor
struct ItemActions {
    let model: FolderModel
    let services: BrowseServices
    let pane: BrowsePane
    @Binding var prompts: FolderPrompts

    /// Opens a row: a folder in this pane, a zip as a folder, a file in its
    /// viewer.
    func open(_ item: BrowseItem, among siblings: [BrowseItem]) {
        switch item.kind {
        case .folder:
            pane.push(.folder(services.ref(ItemPlace(locationId: item.locationId, path: item.path))))
        default:
            if FileKind(item) == .archive, item.extension == "zip" {
                pane.push(
                    .archive(
                        ArchiveRef(
                            archive: ItemPlace(locationId: item.locationId, path: item.path), inner: "",
                            title: item.name)))
            } else {
                services.open(item, among: siblings)
            }
        }
    }

    /// Goes to the folder that holds an item: from a search hit.
    func reveal(_ item: BrowseItem) {
        pane.show(services.ref(ItemPlace(locationId: item.locationId, path: FileNames.parent(of: item.path))))
    }

    func rename(_ item: BrowseItem) {
        prompts.naming = NameRequest(purpose: .rename(item))
    }

    func confirmDelete(_ items: [BrowseItem]) {
        guard !items.isEmpty else { return }
        prompts.deleting = DeleteRequest(items: items)
    }

    func pick(_ items: [BrowseItem], move: Bool) {
        guard let first = items.first else { return }
        prompts.picking = DestinationRequest(locationId: first.locationId, paths: items.map(\.path), move: move)
    }

    func info(_ item: BrowseItem) {
        prompts.info = item
    }

    func share(_ items: [BrowseItem]) {
        let files = items.filter { $0.kind != .folder }
        guard !files.isEmpty else { return }
        prompts.sharing = ShareRequest(items: files)
    }

    /// Takes a drop: Ferry's own rows are queued as a copy or a move, and
    /// files from another app are brought in.
    func drop(_ things: [DroppedThing], onto destination: ItemPlace) -> Bool {
        let plans = DropPlan.plan(for: things, onto: destination)
        guard !plans.isEmpty else { return false }
        let model = model
        let core = services.core
        Task {
            for plan in plans {
                switch plan {
                case .nothing:
                    break
                case .transfer(let location, let paths, let move):
                    await model.transfer(paths, from: location, to: destination, move: move)
                case .importing(let urls):
                    if destination == model.ref.place {
                        await model.importFiles(urls)
                    } else {
                        _ = try? await core.importFiles(urls, to: destination)
                    }
                }
            }
        }
        return true
    }
}

/// The long-press menu of an item.
struct ItemMenu: View {
    let item: BrowseItem
    let actions: ItemActions
    /// False for a search hit, which adds Show in Folder.
    var inFolder: Bool

    private var kind: FileKind { FileKind(item) }
    /// Nothing that changes a read-only location or item is offered.
    private var canWrite: Bool { actions.model.canWrite && !item.readOnly }

    var body: some View {
        Section {
            Button {
                actions.open(item, among: inFolder ? actions.model.items : [item])
            } label: {
                Label("Open", systemImage: item.kind == .folder ? "folder" : "eye")
            }
            if kind.isText {
                Button {
                    actions.services.open(item, among: [item], editing: true)
                } label: {
                    Label("Edit", systemImage: "square.and.pencil")
                }
            }
            if !inFolder {
                Button {
                    actions.reveal(item)
                } label: {
                    Label("Show in Folder", systemImage: "folder")
                }
            }
            if item.kind != .folder {
                Button {
                    actions.share([item])
                } label: {
                    Label("Share…", systemImage: "square.and.arrow.up")
                }
            }
        }
        Section {
            Button {
                actions.pick([item], move: false)
            } label: {
                Label("Copy", systemImage: "doc.on.doc")
            }
            if canWrite {
                Button {
                    actions.pick([item], move: true)
                } label: {
                    Label("Move", systemImage: "folder")
                }
                Button {
                    actions.rename(item)
                } label: {
                    Label("Rename", systemImage: "pencil")
                }
                Button {
                    Task { await actions.model.duplicate(item) }
                } label: {
                    Label("Duplicate", systemImage: "plus.square.on.square")
                }
            }
        }
        Section {
            if canWrite {
                if kind == .archive, item.extension == "zip" {
                    Button {
                        Task { await actions.model.extract(item) }
                    } label: {
                        Label("Extract", systemImage: "shippingbox")
                    }
                }
                Button {
                    Task { await actions.model.compress([item]) }
                } label: {
                    Label("Compress", systemImage: "doc.zipper")
                }
            }
            Button {
                actions.info(item)
            } label: {
                Label("Get Info", systemImage: "info.circle")
            }
            Button {
                Task { await actions.model.toggleFavourite(item) }
            } label: {
                // The row says whether it is one already (`is_favourite`).
                Label(
                    item.isFavourite ? "Remove from Favourites" : "Add to Favourites",
                    systemImage: item.isFavourite ? "star.slash" : "star")
            }
        }
        // Keep on This Device, Keep in Sync, Don't Sync This (SPEC §17.1):
        // shown only where each applies.
        Section {
            SyncEntryMenuItems(locationId: item.locationId, path: item.path, isFolder: item.kind == .folder)
        }
        Section {
            Button {
                actions.model.isSelecting = true
                actions.model.selection = [item.path]
            } label: {
                Label("Select", systemImage: "checkmark.circle")
            }
            if canWrite {
                Button(role: .destructive) {
                    actions.confirmDelete([item])
                } label: {
                    Label("Delete", systemImage: "trash")
                }
            }
        }
    }
}

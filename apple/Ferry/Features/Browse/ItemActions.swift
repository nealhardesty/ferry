import FerryCore
import SwiftUI

/// The actions on an item (SPEC §17.1), in one place, so the long-press
/// menu, the selection toolbar, swipes and the keyboard all do the same
/// thing under the same name.
@MainActor
struct ItemActions {
    let model: FolderModel
    let services: BrowseServices
    var pane: BrowsePane
    @Binding var prompts: FolderPrompts

    /// Opens a row: a folder in this pane, a zip as a folder, a file in its
    /// viewer. `siblings`: the rows of its folder, when they are at hand;
    /// for a search hit they are read.
    ///
    /// A placeholder, something a sync keeps off this device, opens from
    /// its source: a folder as the source's folder at the same path, a file
    /// from the source's copy (SPEC §17.3).
    func open(_ item: BrowseItem, among siblings: [BrowseItem]?) {
        model.marked = nil
        // A damaged file is never read (SPEC §10.4): tapping it says what
        // it is, and from there it can be renamed or deleted.
        guard !item.isDamaged else {
            info(item)
            return
        }
        if let source = item.source {
            openSource(of: item, at: source)
            return
        }
        // A file that is in iCloud and not here needs nothing more: the
        // core brings it down as it opens it (SPEC §8.2).
        openHere(item, among: siblings)
    }

    private func openHere(_ item: BrowseItem, among siblings: [BrowseItem]?) {
        switch item.kind {
        case .folder:
            var next = services.ref(ItemPlace(locationId: item.locationId, path: item.path))
            next.viaPlaceholder = model.ref.viaPlaceholder
            pane.push(.folder(next))
        default:
            if FileKind(item) == .archive, item.extension == "zip", services.drivePage(of: item) == nil {
                pane.push(
                    .archive(
                        ArchiveRef(
                            archive: ItemPlace(locationId: item.locationId, path: item.path), inner: "",
                            title: item.name)))
            } else if let siblings, !model.hasMore {
                services.open(item, among: siblings, in: pane)
            } else {
                // Found by a search, or in a long folder of which only the
                // first rows are here.
                let services = services
                let pane = pane
                Task {
                    let files = await services.filesBeside(ItemPlace(locationId: item.locationId, path: item.path))
                    services.open(item, among: files.isEmpty ? siblings ?? [item] : files, in: pane)
                }
            }
        }
    }

    private func openSource(of item: BrowseItem, at source: ItemPlace) {
        if item.kind == .folder {
            var next = services.ref(source)
            next.viaPlaceholder = true
            pane.push(.folder(next))
        } else {
            let model = model
            let services = services
            let pane = pane
            Task {
                do {
                    try await services.openSource(of: item, in: pane)
                } catch {
                    model.problem = FolderModel.Problem(
                        title: "Could not open “\(item.name)”", error: FerryError.from(error))
                }
            }
        }
    }

    /// Goes to the folder that holds an item: from a search hit.
    func reveal(_ item: BrowseItem) {
        services.showInFolder(ItemPlace(locationId: item.locationId, path: item.path), in: pane)
    }

    func rename(_ item: BrowseItem) {
        prompts.naming = NameRequest(purpose: .rename(item))
    }

    func confirmDelete(_ items: [BrowseItem]) {
        guard let first = items.first else { return }
        var request = DeleteRequest(items: items)
        // One file: its size is on its row.
        guard items.count > 1 || first.kind == .folder else {
            prompts.deleting = request
            return
        }
        // The question says how much is in it (SPEC §9.1). A slow server
        // does not hold it back: it comes without, and is filled in.
        let sizes = Self.sizes(of: items, core: services.core, patience: .milliseconds(300))
        Task {
            var asked = false
            for await size in sizes {
                if !asked {
                    asked = true
                    request.size = size
                    prompts.deleting = request
                } else if let size, prompts.deleting?.id == request.id {
                    prompts.deleting?.size = size
                }
            }
        }
    }

    /// What the items hold: once, if the core answers within `patience`;
    /// otherwise `nil` at that moment, and the answer when it comes. A
    /// folder that cannot be counted is `nil`.
    static func sizes(
        of items: [BrowseItem], core: any CoreClient, patience: Duration
    ) -> AsyncStream<SelectionSize?> {
        let (sizes, given) = AsyncStream.makeStream(of: SelectionSize?.self)
        let waiting = Task {
            try await Task.sleep(for: patience)
            given.yield(nil)
        }
        Task {
            let size = try? await core.measure(locationId: items[0].locationId, paths: items.map(\.path))
            waiting.cancel()
            given.yield(size)
            given.finish()
        }
        return sizes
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

    /// Opens a backup of Ferry's that is in a location, on a server too
    /// (SPEC §13): what it holds is shown first.
    func restore(from item: BrowseItem) {
        Task {
            do {
                let opened = try await services.core.openFile(item: item) { _ in }
                let file = try ExportedFile.url(for: opened)
                let copy = try await Task.detached { try BackupFolder.fetch(file) }.value
                AppRouter.shared.go(.restore(copy))
            } catch {
                services.problem = Problem(
                    FerryError.from(error), title: "Could not open “\(item.name)”", in: item.locationId)
            }
        }
    }

    /// Takes a drop: Ferry's own rows are queued as a copy or a move, and
    /// files from another app are brought in.
    func drop(_ things: [DroppedThing], onto destination: ItemPlace) -> Bool {
        guard !services.isShareLevel(destination) else {
            model.problem = FolderModel.Problem(
                title: "Could not put it in “\(services.locationName(destination.locationId))”",
                error: ShareLevel.refusal)
            return false
        }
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
    /// Nothing that changes a read-only location or item is offered, and
    /// nothing that would change a share itself (SPEC §8.11).
    private var canWrite: Bool { Self.canChange(item, canWrite: actions.model.canWrite) }

    static func canChange(_ item: BrowseItem, canWrite: Bool) -> Bool {
        canWrite && !item.readOnly && !item.isShare
    }

    var body: some View {
        if item.isDamaged {
            damagedMenu
        } else if let source = item.source {
            placeholderMenu(source)
        } else if actions.services.drivePage(of: item) != nil {
            googleMenu
        } else {
            fullMenu
        }
    }

    /// A Google document or a Drive shortcut (SPEC §8.5): only what works
    /// on something with no content. It is not copied, moved, shared,
    /// duplicated or compressed.
    @ViewBuilder private var googleMenu: some View {
        Section {
            Button {
                actions.open(item, among: [item])
            } label: {
                Label("Open in Browser", systemImage: "safari")
            }
            if !inFolder {
                Button {
                    actions.reveal(item)
                } label: {
                    Label("Show in Folder", systemImage: "folder")
                }
            }
        }
        Section {
            if canWrite {
                Button {
                    actions.rename(item)
                } label: {
                    Label("Rename", systemImage: "pencil")
                }
            }
            Button {
                actions.info(item)
            } label: {
                Label("Get Info", systemImage: "info.circle")
            }
            favouriteButton
        }
        Section {
            if inFolder { selectButton }
            if canWrite {
                Button(role: .destructive) {
                    actions.confirmDelete([item])
                } label: {
                    Label("Delete", systemImage: "trash")
                }
            }
        }
    }

    private var favouriteButton: some View {
        Button {
            Task { await actions.model.toggleFavourite(item) }
        } label: {
            // The row says whether it is one already (`is_favourite`).
            Label(
                item.isFavourite ? "Remove from Favorites" : "Add to Favorites",
                systemImage: item.isFavourite ? "star.slash" : "star")
        }
    }

    private var selectButton: some View {
        Button {
            actions.model.isSelecting = true
            actions.model.selection = [item.path]
        } label: {
            Label("Select", systemImage: "checkmark.circle")
        }
    }

    /// Why a text file cannot be edited here, or `nil` when it can.
    static func cannotEdit(canWrite: Bool, size: UInt64?) -> String? {
        if !canWrite { return String(localized: "Read-only") }
        if let size, size > UInt64(EditorModel.editLimit) { return String(localized: "Too large to edit") }
        return nil
    }

    /// What is offered on a damaged file (SPEC §10.4): a file cut short,
    /// which cannot be read. Nothing that reads it is offered: not Open,
    /// Copy, Move, Share, Duplicate or Compress.
    enum DamagedOffer: Hashable {
        case info, rename, delete
    }

    static func damagedOffers(canWrite: Bool) -> [DamagedOffer] {
        canWrite ? [.info, .rename, .delete] : [.info]
    }

    @ViewBuilder private var damagedMenu: some View {
        ForEach(Self.damagedOffers(canWrite: canWrite), id: \.self) { offer in
            switch offer {
            case .info:
                Button {
                    actions.info(item)
                } label: {
                    Label("Get Info", systemImage: "info.circle")
                }
            case .rename:
                Button {
                    actions.rename(item)
                } label: {
                    Label("Rename", systemImage: "pencil")
                }
            case .delete:
                Button(role: .destructive) {
                    actions.confirmDelete([item])
                } label: {
                    Label("Delete", systemImage: "trash")
                }
            }
        }
    }

    /// A placeholder is not here to be renamed, moved or deleted: it opens
    /// from its source, and it can be synced again (SPEC §17.3).
    @ViewBuilder
    private func placeholderMenu(_ source: ItemPlace) -> some View {
        Section {
            Button {
                actions.open(item, among: [item])
            } label: {
                Label(
                    "Open from \(actions.services.locationName(source.locationId))",
                    systemImage: item.kind == .folder ? "folder" : "eye")
            }
            Button {
                actions.info(item)
            } label: {
                Label("Get Info", systemImage: "info.circle")
            }
            ShowInFilesButton(location: actions.services.location(item.locationId), inside: item.path)
        }
        Section {
            SyncEntryMenuItems(
                locationId: item.locationId, path: item.path, isFolder: item.kind == .folder, mark: item.mark)
        }
    }

    @ViewBuilder private var fullMenu: some View {
        Section {
            Button {
                actions.open(item, among: inFolder ? actions.model.items : nil)
            } label: {
                Label("Open", systemImage: item.kind == .folder ? (item.isShare ? kind.symbol : "folder") : "eye")
            }
            if kind.isText {
                // Offered only where Save can work; otherwise shown with why.
                let why = Self.cannotEdit(canWrite: canWrite, size: item.size)
                Button {
                    actions.services.open(item, among: [item], editing: true, in: actions.pane)
                } label: {
                    Label("Edit", systemImage: "square.and.pencil")
                    if let why { Text(why) }
                }
                .disabled(why != nil)
            }
            OpenBesideButton(item: item, siblings: inFolder ? actions.model.items : nil, actions: actions)
            if item.kind == .file, BackupFolder.looksLikeBackup(item.name) {
                Button {
                    actions.restore(from: item)
                } label: {
                    Label("Restore from This Backup", systemImage: "arrow.counterclockwise")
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
            CarryButtons(items: [item], actions: actions, canMove: canWrite)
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
            ShowInFilesButton(location: actions.services.location(item.locationId), inside: item.path)
            // Download Now and Remove Download (SPEC §17.1): iCloud items.
            if item.kind != .folder, let cloud = item.cloud {
                if cloud.offersDownload {
                    Button {
                        Task { await actions.model.downloadNow(item) }
                    } label: {
                        Label("Download Now", systemImage: "icloud.and.arrow.down")
                    }
                } else if cloud.offersRemoveDownload {
                    Button {
                        Task { await actions.model.removeDownload(item) }
                    } label: {
                        Label("Remove Download", systemImage: "icloud.slash")
                    }
                }
            }
            favouriteButton
        }
        // Keep on This Device, Keep in Sync, Don't Sync This (SPEC §17.1):
        // shown only where each applies.
        Section {
            SyncEntryMenuItems(
                locationId: item.locationId, path: item.path, isFolder: item.kind == .folder, mark: item.mark)
        }
        Section {
            // Only where selecting works: a row of the folder on screen.
            if inFolder { selectButton }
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

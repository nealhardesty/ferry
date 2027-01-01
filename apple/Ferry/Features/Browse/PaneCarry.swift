import FerryCore
import SwiftUI

/// What goes from one pane to the other (SPEC §16.1): copied or moved into
/// the folder the other pane is in, or opened there.
@MainActor
struct PaneCarry {
    let deck: PaneDeck
    let pane: BrowsePane
    let services: BrowseServices

    /// The folder the other pane is in, when there is one that things can
    /// be put into from here.
    var folder: FolderRef? {
        guard let other = deck.other(than: pane), other.place == .browse, let folder = other.current else { return nil }
        guard !services.isShareLevel(folder.place) else { return nil }
        guard !deck.readOnly.contains(folder.locationId) else { return nil }
        return folder
    }

    /// What of these rows can go there, and `nil` where nothing would
    /// happen: they are in that folder already, or it is one of them. A
    /// Google document is left out: it has no content (SPEC §8.5).
    func paths(_ items: [BrowseItem]) -> [String]? {
        let items = services.withContent(items)
        guard let folder, let first = items.first, !items.contains(where: { $0.isDamaged || $0.isShare }) else {
            return nil
        }
        let dragged = DraggedItems(locationId: first.locationId, paths: items.map(\.path), name: first.name)
        guard case .transfer(_, let paths, _)? = DropPlan.plan(for: [.items(dragged)], onto: folder.place).first
        else { return nil }
        return paths
    }

    func send(_ items: [BrowseItem], from model: FolderModel, move: Bool) {
        guard let folder, let first = items.first, let paths = paths(items) else { return }
        Task { await model.transfer(paths, from: first.locationId, to: folder.place, move: move) }
    }

    /// Opens a folder, a zip or a file in the other pane, and makes one
    /// when there is none.
    func open(_ item: BrowseItem, among siblings: [BrowseItem]?, with actions: ItemActions) {
        PaneMoves(deck: deck).showTwo(from: pane) { other in
            var there = actions
            there.pane = other
            there.open(item, among: siblings)
        }
    }
}

/// Copy to and Move to the other pane's folder, by its name.
struct CarryButtons: View {
    let items: [BrowseItem]
    let actions: ItemActions
    let canMove: Bool

    var body: some View {
        let carry = PaneCarry(deck: actions.services.deck, pane: actions.pane, services: actions.services)
        if let folder = carry.folder, carry.paths(items) != nil {
            Button {
                carry.send(items, from: actions.model, move: false)
            } label: {
                Label("Copy to “\(folder.title)”", systemImage: "arrow.right.doc.on.clipboard")
            }
            if canMove {
                Button {
                    carry.send(items, from: actions.model, move: true)
                } label: {
                    Label("Move to “\(folder.title)”", systemImage: "arrow.right.square")
                }
            }
        }
    }
}

/// Open in Other Pane: a folder, a zip, a file Ferry can show.
struct OpenBesideButton: View {
    let item: BrowseItem
    /// `nil`: a search hit, whose folder is read.
    let siblings: [BrowseItem]?
    let actions: ItemActions

    var body: some View {
        Button {
            PaneCarry(deck: actions.services.deck, pane: actions.pane, services: actions.services)
                .open(item, among: siblings, with: actions)
        } label: {
            Label("Open in Other Pane", systemImage: "rectangle.righthalf.inset.filled.arrow.right")
        }
    }
}

/// Copy or Move for a selection. With two panes it first asks whether the
/// other pane's folder is meant, by its name.
struct PickButton: View {
    let items: [BrowseItem]
    let actions: ItemActions
    let move: Bool

    var body: some View {
        let carry = PaneCarry(deck: actions.services.deck, pane: actions.pane, services: actions.services)
        if let folder = carry.folder, carry.paths(items) != nil {
            Menu {
                Button {
                    carry.send(items, from: actions.model, move: move)
                } label: {
                    if move { Text("Move to “\(folder.title)”") } else { Text("Copy to “\(folder.title)”") }
                }
                Button("Another Folder…") { actions.pick(items, move: move) }
            } label: {
                label
            }
        } else {
            Button {
                actions.pick(items, move: move)
            } label: {
                label
            }
        }
    }

    @ViewBuilder private var label: some View {
        if move { Label("Move", systemImage: "folder") } else { Label("Copy", systemImage: "doc.on.doc") }
    }
}

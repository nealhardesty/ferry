import FerryCore
import SwiftUI

/// The list view (SPEC §17.4): name, size, date and mark.
struct FolderList: View {
    @Bindable var model: FolderModel
    let actions: ItemActions

    var body: some View {
        List(selection: $model.selection) {
            Section {
                ForEach(model.items, id: \.path) { item in
                    ItemRow(item: item, selecting: model.isSelecting) {
                        actions.open(item, among: model.items)
                    }
                    .modifier(ItemInteractions(item: item, model: model, actions: actions))
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        if model.canWrite, !item.isShare {
                            Button(role: .destructive) {
                                actions.confirmDelete([item])
                            } label: {
                                Label("Delete", systemImage: "trash")
                            }
                            // A damaged file cannot be read, so not moved;
                            // a Google document has nothing to move.
                            if !item.isDamaged, actions.services.drivePage(of: item) == nil {
                                Button {
                                    actions.pick([item], move: true)
                                } label: {
                                    Label("Move", systemImage: "folder")
                                }
                                .tint(.indigo)
                            }
                        }
                    }
                    .swipeActions(edge: .leading) {
                        if model.canWrite, !item.isShare {
                            Button {
                                actions.rename(item)
                            } label: {
                                Label("Rename", systemImage: "pencil")
                            }
                            .tint(.orange)
                        }
                    }
                    .onAppear {
                        if model.hasMore { Task { await model.loadMoreIfNeeded(after: item) } }
                    }
                }
            } footer: {
                FolderFooter(model: model)
            }
        }
        .listStyle(.plain)
        .draggedRows(of: model)
        .environment(\.editMode, .constant(model.isSelecting ? .active : .inactive))
        .opacity(model.staleBecause == nil ? 1 : 0.6)
        .animation(.default, value: model.isSelecting)
        .accessibilityIdentifier("folder.list")
    }
}

/// The icons view (SPEC §17.4): a thumbnail grid in three sizes.
struct FolderGrid: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @Bindable var model: FolderModel
    let actions: ItemActions

    private var side: CGFloat {
        switch model.view.iconSize {
        case .small: 76
        case .medium: 104
        case .large: 148
        }
    }

    /// The least width of a cell. At the accessibility text sizes a name
    /// needs room for a word, so there are fewer, wider cells; the picture
    /// stays the size that was chosen.
    private var cell: CGFloat {
        typeSize.isAccessibilitySize ? max(side, 150) : side
    }

    var body: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: cell, maximum: cell * 1.5), spacing: 14)], spacing: 18) {
                ForEach(model.items, id: \.path) { item in
                    GridCell(
                        item: item, side: side, selecting: model.isSelecting,
                        selected: model.selection.contains(item.path), marked: model.marked == item.path
                    ) {
                        if model.isSelecting { model.toggle(item) } else { actions.open(item, among: model.items) }
                    }
                    .modifier(ItemInteractions(item: item, model: model, actions: actions))
                    .onAppear {
                        if model.hasMore { Task { await model.loadMoreIfNeeded(after: item) } }
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.top, 12)
            FolderFooter(model: model)
                .padding(.vertical, 16)
        }
        .draggedRows(of: model)
        .opacity(model.staleBecause == nil ? 1 : 0.6)
        .accessibilityIdentifier("folder.grid")
    }
}

/// What rows and cells share: the long-press menu, dragging out, and, on a
/// folder, dropping in.
struct ItemInteractions: ViewModifier {
    let item: BrowseItem
    let model: FolderModel
    let actions: ItemActions
    @State private var targeted = false
    @AccessibilityFocusState private var isRead: Bool

    private var isMarked: Bool { model.marked == item.path }

    func body(content: Content) -> some View {
        content
            // What Show in Folder led to: heavier, on a tinted ground, and
            // where VoiceOver goes on.
            .fontWeight(isMarked ? .semibold : nil)
            .accessibilityAddTraits(isMarked ? .isSelected : [])
            .accessibilityFocused($isRead)
            .onChange(of: isMarked, initial: true) { _, marked in
                guard marked else { return }
                Task {
                    // Once the screen has arrived and the row is in place.
                    try? await Task.sleep(for: .milliseconds(600))
                    isRead = true
                }
            }
            .contextMenu { ItemMenu(item: item, actions: actions, inFolder: true) }
            // What is dragged is made by the list (`draggedRows`): this row
            // alone, or every selected row when it is one of them.
            .draggable(containerItemID: item.path)
            .modifier(FolderDropTarget(item: item, actions: actions, targeted: $targeted))
            .listRowBackground(targeted || isMarked ? Color.accentColor.opacity(0.18) : nil)
            .accessibilityIdentifier("item.\(item.name)")
    }
}

extension View {
    /// Makes a list or grid of rows a place to drag from. Each dragged row
    /// is its own item, so another app is given every file (`DraggedItems`).
    func draggedRows(of model: FolderModel) -> some View {
        dragContainer(for: DraggedItems.self) { (ids: [String]) in
            DraggedItems.each(of: ids, in: model.items)
        }
        .dragContainerSelection(model.items.map(\.path).filter { model.selection.contains($0) })
    }
}

private struct FolderDropTarget: ViewModifier {
    let item: BrowseItem
    let actions: ItemActions
    @Binding var targeted: Bool

    func body(content: Content) -> some View {
        if item.kind == .folder {
            content.dropDestination(for: DroppedThing.self) { things, _ in
                return actions.drop(things, onto: ItemPlace(locationId: item.locationId, path: item.path))
            } isTargeted: {
                targeted = $0
            }
            // Held over a folder for a moment, what is dragged goes in.
            .task(id: targeted) {
                guard targeted else { return }
                try? await Task.sleep(for: .seconds(1))
                guard !Task.isCancelled, targeted else { return }
                actions.open(item, among: [item])
            }
        } else {
            // A file's row takes it for the folder it is in. A row that can
            // be dragged and takes nothing turns a drop away, instead of
            // leaving it to the list around it (SPEC §27).
            content.dropDestination(for: DroppedThing.self) { things, _ in
                return actions.drop(
                    things, onto: ItemPlace(locationId: item.locationId, path: FileNames.parent(of: item.path)))
            } isTargeted: { over in
                actions.model.rowTakesDrop = over
            }
        }
    }
}

/// One row of the list. Extensions are always shown (SPEC §17.4).
struct ItemRow: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(GitSession.self) private var git: GitSession?
    let item: BrowseItem
    var selecting = false
    /// Shown instead of size and date: where a search hit is.
    var subtitle: String?
    let open: () -> Void

    var body: some View {
        if selecting {
            label
        } else {
            Button(action: open) { label }
                .buttonStyle(.row)
                #if DEBUG
                    .pressKey(item.name)
                #endif
        }
    }

    private var label: some View {
        HStack(spacing: 12) {
            FileIcon(item: item, side: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: item.name)
                    .font(.body)
                    .lineLimit(typeSize.isAccessibilitySize ? 4 : 2)
                    .foregroundStyle(item.hidden ? .secondary : .primary)
                Text(verbatim: subtitle ?? Self.detail(item))
                    .font(.footnote)
                    .foregroundStyle(item.isDamaged ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                    // Size and date on one line; at the largest text sizes they wrap.
                    .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
            }
            Spacer(minLength: 8)
            if item.isDamaged {
                DamagedGlyph()
            }
            if let mark = item.mark {
                ItemMarkView(mark: mark)
            }
            GitMarkView(item: item)
            // Where the file is, in a folder iCloud keeps (SPEC §17.2).
            if let cloud = item.cloud?.shown {
                CloudMark(shown: cloud)
            }
            // A folder known to be a vault (SPEC §16.2).
            if item.kind == .folder {
                VaultFolderMark(locationId: item.locationId, path: item.path)
            }
            // A folder a sync is running on, while it runs (SPEC §16.1).
            if item.kind == .folder {
                FolderSyncMark(locationId: item.locationId, path: item.path, compact: true)
            }
            if item.kind == .folder, !selecting {
                Image(systemName: "chevron.forward")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
            }
        }
        // A placeholder sits in its place, dimmed (SPEC §17.3).
        .opacity(item.source == nil ? 1 : 0.55)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(verbatim: Self.spoken(item, git: git?.mark(of: item))))
        .accessibilityAddTraits(item.kind == .folder ? .isButton : [])
    }

    static func detail(_ item: BrowseItem) -> String {
        // No size is known for a file cut short (SPEC §10.4).
        if item.isDamaged { return String(localized: "Damaged") }
        if item.isShare { return String(localized: FileKind.share.name) }
        let when = FileFormat.day(item.modifiedMs)
        if item.kind == .folder { return when }
        return [FileFormat.size(item.size), when].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// The row as VoiceOver says it: name, kind, size, date, and the mark
    /// in words.
    static func spoken(_ item: BrowseItem, git: GitMark? = nil) -> String {
        if item.isDamaged {
            return [item.name, String(localized: "Damaged"), String(localized: "It cannot be opened")]
                .joined(separator: ", ")
        }
        var parts = [item.name, String(localized: FileKind(item).name)]
        if item.kind != .folder, item.size != nil { parts.append(FileFormat.size(item.size)) }
        if item.modifiedMs != nil { parts.append(FileFormat.day(item.modifiedMs)) }
        if item.hidden { parts.append(String(localized: "Hidden")) }
        if let mark = item.mark { parts.append(String(localized: ItemMarkView(mark: mark).label)) }
        if let git { parts.append(String(localized: git.label)) }
        if item.source != nil { parts.append(String(localized: "Opens from where it is kept")) }
        if let cloud = item.cloud?.shown { parts.append(cloud.label) }
        return parts.joined(separator: ", ")
    }
}

/// Where a file in iCloud Drive is: the symbol, and how far it has got
/// while it moves. Said in words to VoiceOver, never by colour alone.
struct CloudMark: View {
    let shown: CloudState.Shown

    var body: some View {
        HStack(spacing: 3) {
            if let progress = shown.progress {
                Text(verbatim: progress)
                    .font(.caption2.monospacedDigit())
            }
            Image(systemName: shown.symbol)
                .font(.footnote.weight(.semibold))
        }
        .foregroundStyle(.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: shown.label))
        .accessibilityIdentifier("item.cloud")
    }
}

/// The warning on a damaged file's row and cell.
struct DamagedGlyph: View {
    var body: some View {
        Image(systemName: "exclamationmark.triangle.fill")
            .symbolRenderingMode(.multicolor)
            .foregroundStyle(.orange)
            .accessibilityHidden(true)
            .accessibilityIdentifier("item.damaged")
    }
}

/// One cell of the grid.
struct GridCell: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(GitSession.self) private var git: GitSession?
    let item: BrowseItem
    let side: CGFloat
    var selecting = false
    var selected = false
    var marked = false
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            VStack(spacing: 6) {
                FileIcon(item: item, side: side, large: side > 120)
                    .overlay(alignment: .bottomTrailing) {
                        if selecting {
                            Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                                .font(.title3)
                                .symbolRenderingMode(.palette)
                                .foregroundStyle(.white, selected ? Color.accentColor : .secondary)
                                .background(.background, in: .circle)
                                .padding(4)
                                .accessibilityHidden(true)
                        }
                    }
                    .overlay(alignment: .topTrailing) {
                        if item.isDamaged {
                            DamagedGlyph()
                                .padding(4)
                        } else if git?.mark(of: item) != nil {
                            GitMarkView(item: item)
                                .padding(4)
                                .background(.regularMaterial, in: .circle)
                        }
                    }
                Text(verbatim: item.name)
                    .font(.caption)
                    .multilineTextAlignment(.center)
                    .lineLimit(typeSize.isAccessibilitySize ? 4 : 2, reservesSpace: !typeSize.isAccessibilitySize)
                    .foregroundStyle(item.hidden ? .secondary : .primary)
                if item.kind != .folder {
                    Text(verbatim: item.isDamaged ? String(localized: "Damaged") : FileFormat.size(item.size))
                        .font(.caption)
                        .foregroundStyle(item.isDamaged ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                }
            }
            .frame(maxWidth: .infinity)
            .background {
                if marked {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(Color.accentColor.opacity(0.18))
                        .padding(-6)
                }
            }
            .opacity(item.source == nil ? 1 : 0.55)
            .contentShape(.rect)
        }
        .buttonStyle(.row)
        .hoverEffect(.highlight)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(verbatim: ItemRow.spoken(item, git: git?.mark(of: item))))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The count under a folder's rows, with the hidden ones accounted for.
struct FolderFooter: View {
    let model: FolderModel

    var body: some View {
        VStack(spacing: 4) {
            if model.hasMore {
                ProgressView()
            }
            if model.isShareLevel {
                Text("^[\(model.total) share](inflect: true)")
                // Why nothing here offers New Folder, Rename or Delete.
                Text("Open a share to add, move or delete things.")
                    .multilineTextAlignment(.center)
            } else {
                Text(model.total == 1 ? "1 item" : "\(model.total) items")
            }
            if model.hiddenCount > 0 {
                Text("\(model.hiddenCount) hidden")
            }
            if let free = model.freeBytes {
                Text("\(FileFormat.size(free)) available")
                    .accessibilityIdentifier("folder.free")
            }
            if !model.canWrite {
                HStack(spacing: 4) {
                    Image(systemName: "lock").accessibilityHidden(true)
                    Text("Read-only")
                }
            }
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity)
        .padding(.top, 8)
        .listRowSeparator(.hidden)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("folder.count")
    }
}

/// The folders above this one, nearest first: behind the title in a pane
/// that has no room for the path's line.
struct PathMenu: View {
    let ref: FolderRef
    let go: (FolderRef) -> Void

    var body: some View {
        let above = [ref.at("")] + FileNames.crumbs(of: ref.path).dropLast().map { ref.at($0.path) }
        ForEach(Array(above.reversed()), id: \.id) { folder in
            Button {
                go(folder)
            } label: {
                Label {
                    Text(verbatim: folder.title)
                } icon: {
                    Image(systemName: folder.path.isEmpty ? "externaldrive" : "folder")
                }
            }
        }
    }
}

/// The path from the location down to this folder. Each part goes there;
/// a long press copies the whole path (SPEC §16.2).
struct PathBar: View {
    @Environment(BrowseServices.self) private var services
    /// Grows with the text size, so the path is never cut off top and bottom.
    @ScaledMetric(relativeTo: .subheadline) private var height: CGFloat = 34
    let ref: FolderRef
    let go: (FolderRef) -> Void

    @State private var copied = false

    private var crumbs: [FolderRef] {
        [ref.at("")] + FileNames.crumbs(of: ref.path).map { ref.at($0.path) }
    }

    /// A vault shows whether it is open; anything else is a place.
    private var rootSymbol: String {
        // The source of a placeholder, shown in its place (SPEC §17.3).
        if ref.viaPlaceholder { return "arrow.turn.up.right" }
        guard services.isVault(ref.locationId) else { return "externaldrive" }
        return services.vault(inside: ref.locationId)?.unlocked == true ? "lock.open" : "lock"
    }

    private var fullPath: String {
        ref.locationName + (ref.path.isEmpty ? "" : "/" + ref.path)
    }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) {
                    ForEach(Array(crumbs.enumerated()), id: \.element.id) { index, crumb in
                        if index > 0 {
                            Image(systemName: "chevron.forward")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.tertiary)
                                .accessibilityHidden(true)
                        }
                        Button {
                            if crumb != ref { go(crumb) }
                        } label: {
                            HStack(spacing: 4) {
                                if index == 0 {
                                    Image(systemName: rootSymbol)
                                        .font(.caption)
                                        .accessibilityHidden(true)
                                }
                                Text(verbatim: crumb.title)
                                    .font(.subheadline.weight(crumb == ref ? .semibold : .regular))
                                    .lineLimit(1)
                            }
                            .accessibilityLabel(
                                index == 0 && ref.viaPlaceholder
                                    ? Text("\(crumb.title), where this is kept") : Text(verbatim: crumb.title)
                            )
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .contentShape(.capsule)
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(crumb == ref ? .primary : .secondary)
                        .hoverEffect(.highlight)
                        .id(crumb.id)
                        .accessibilityIdentifier("path.\(index)")
                    }
                }
                .padding(.horizontal, 10)
            }
            .onAppear { proxy.scrollTo(ref.id, anchor: .trailing) }
        }
        .frame(height: height)
        .contextMenu {
            Button {
                UIPasteboard.general.string = fullPath
                copied = true
            } label: {
                Label("Copy Path", systemImage: "doc.on.clipboard")
            }
        }
        .sensoryFeedback(.success, trigger: copied)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Path"))
        .accessibilityIdentifier("folder.path")
    }
}

/// An empty folder (SPEC §16.4): one line saying what belongs here and one
/// button that adds it.
struct EmptyFolderState: View {
    let model: FolderModel
    @Binding var prompts: FolderPrompts

    var body: some View {
        if model.isShareLevel { noShares } else { emptyFolder }
    }

    /// A server with nothing this account can open (SPEC §8.11): there is
    /// nothing to add here, only to look again.
    private var noShares: some View {
        ContentUnavailableView {
            Label("No Shares", systemImage: FileKind.share.symbol)
        } description: {
            if model.hiddenCount > 0 {
                Text("This server has only hidden shares. Show them from the menu.")
            } else {
                Text("This server has no share that this account can open.")
            }
        } actions: {
            Button("Try Again") { Task { await model.refresh() } }
                .buttonStyle(.borderedProminent)
                .accessibilityIdentifier("folder.no-shares.retry")
        }
        .accessibilityIdentifier("folder.no-shares")
    }

    private var emptyFolder: some View {
        ContentUnavailableView {
            Label("This Folder Is Empty", systemImage: "folder")
        } description: {
            if model.hiddenCount > 0 {
                Text("This folder holds only hidden files. Show them from the menu.")
            } else if !model.holdsEmptyFolders {
                Text("This folder is empty. On this kind of storage a folder exists once something is in it.")
            } else {
                Text("This folder is empty. Files you add or copy here will be listed.")
            }
        } actions: {
            Button {
                prompts.importingFiles = true
            } label: {
                Label("Add Files", systemImage: "plus")
            }
            .buttonStyle(.borderedProminent)
            .accessibilityIdentifier("folder.empty.add")
        }
        .accessibilityIdentifier("folder.empty")
    }
}

/// A locked vault (SPEC §16.4): an Unlock button, and nothing of what the
/// vault holds.
struct LockedVaultState: View {
    @Environment(BrowseServices.self) private var services
    let ref: FolderRef
    /// A file was open here as the vault locked.
    var closed: ClosedByLock?

    var body: some View {
        ContentUnavailableView {
            Label("“\(ref.locationName)” is locked", systemImage: "lock.fill")
        } description: {
            VStack(spacing: 8) {
                if let closed, closed.locationId == ref.locationId {
                    Text(closed.words).accessibilityIdentifier("folder.locked.closed")
                }
                if services.keepsText(in: ref.locationId) {
                    Text("A file in it has unsaved changes. They are kept until Ferry is closed.")
                        .accessibilityIdentifier("folder.locked.unsaved")
                }
                Text("Unlock the vault to see what is in it.")
            }
        } actions: {
            Button {
                if let location = services.location(ref.locationId) {
                    services.unlocking = UnlockRequest(location: location)
                }
            } label: {
                Label("Unlock", systemImage: "lock.open")
            }
            .buttonStyle(.borderedProminent)
            .accessibilityIdentifier("folder.unlock")
        }
        // A container of its own, so the name does not replace the button's.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("folder.locked")
    }
}

import FerryCore
import SwiftUI

/// The tree view (SPEC §17.4): folders expand in place, and on a wide
/// screen each row has columns for kind, date and size.
struct FolderTree: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.dynamicTypeSize) private var typeSize
    @Bindable var model: FolderModel
    let actions: ItemActions

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var tree: FolderTreeModel?
    }

    /// Columns where there is room for them and the text is not so large
    /// that a name would be squeezed out.
    private var columns: Bool { sizeClass == .regular && !typeSize.isAccessibilitySize }

    var body: some View {
        let tree = holder.tree ?? make()
        let rows = tree.rows(top: model.items)
        List(selection: $model.selection) {
            Section {
                ForEach(rows) { row in
                    switch row {
                    case .item(let item, let depth, let expanded, let loading):
                        TreeRow(
                            item: item, depth: depth, expanded: expanded, loading: loading, columns: columns,
                            selecting: model.isSelecting
                        ) {
                            actions.open(item, among: tree.siblings(of: item, top: model.items))
                        } toggle: {
                            Task { await tree.toggle(item) }
                        }
                        .modifier(ItemInteractions(item: item, model: model, actions: actions))
                        // Select chooses among the rows of the folder on
                        // screen; a row inside an opened folder has its
                        // menu (SPEC §17.4).
                        .selectionDisabled(depth > 0)
                        .onAppear {
                            if depth == 0, model.hasMore { Task { await model.loadMoreIfNeeded(after: item) } }
                        }
                    case .more(let parent, let depth, let left):
                        Button {
                            Task { await tree.loadMore(in: parent) }
                        } label: {
                            Label {
                                Text("Show ^[\(left) more item](inflect: true)")
                            } icon: {
                                Image(systemName: "ellipsis")
                            }
                            .font(.subheadline)
                        }
                        .padding(.leading, TreeRow.indent(depth, large: typeSize.isAccessibilitySize) + 34)
                        .selectionDisabled()
                        .accessibilityIdentifier("tree.more")
                    case .failed(let parent, let depth, let error):
                        VStack(alignment: .leading, spacing: 4) {
                            Label {
                                Text(error.headline)
                            } icon: {
                                Image(systemName: "exclamationmark.triangle")
                            }
                            .font(.subheadline)
                            Button("Try Again") { Task { await tree.retry(parent) } }
                                .font(.subheadline)
                                .buttonStyle(.borderless)
                        }
                        .padding(.leading, TreeRow.indent(depth, large: typeSize.isAccessibilitySize) + 34)
                        .selectionDisabled()
                        .accessibilityIdentifier("tree.failed")
                    case .empty(_, let depth):
                        Text("Nothing in this folder")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .padding(.leading, TreeRow.indent(depth, large: typeSize.isAccessibilitySize) + 34)
                            .selectionDisabled()
                            .accessibilityIdentifier("tree.empty")
                    }
                }
            } header: {
                if columns { TreeColumnsHeader() }
            } footer: {
                FolderFooter(model: model)
            }
        }
        .listStyle(.plain)
        .dragContainer(for: DraggedItems.self) { (ids: [String]) in
            DraggedItems.each(of: ids, in: tree.everyItem(top: model.items))
        }
        .dragContainerSelection(model.items.map(\.path).filter { model.selection.contains($0) })
        .environment(\.editMode, .constant(model.isSelecting ? .active : .inactive))
        .opacity(model.staleBecause == nil ? 1 : 0.6)
        .animation(.default, value: model.isSelecting)
        .accessibilityIdentifier("folder.tree")
        .task(id: TreeOrder(sort: model.view.sort, showHidden: model.view.showHidden)) {
            await tree.adopt(sort: model.view.sort, showHidden: model.view.showHidden)
        }
        // The folder on screen was asked again (pull to refresh, Command
        // Shift R): so is every folder open inside it.
        .onChange(of: model.isRefreshing) { _, refreshing in
            if !refreshing { Task { await tree.reloadAll(.cacheThenRefresh) } }
        }
        .onDisappear { tree.stop() }
        .background {
            // Command Option arrows, on a hardware keyboard: open and close
            // the selected folders, as the Files app does.
            Group {
                Button("Expand") {
                    Task { for item in model.selectedItems { await tree.expand(item) } }
                }
                .keyboardShortcut(.rightArrow, modifiers: .command)
                Button("Collapse") {
                    for item in model.selectedItems { tree.collapse(item) }
                }
                .keyboardShortcut(.leftArrow, modifiers: .command)
                Button("Collapse All") { tree.collapseAll() }
                    .keyboardShortcut(.leftArrow, modifiers: [.command, .option])
            }
            .opacity(0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    private func make() -> FolderTreeModel {
        let tree = FolderTreeModel(ref: model.ref, core: services.core)
        holder.tree = tree
        return tree
    }
}

private struct TreeOrder: Equatable {
    var sort: BrowseSort
    var showHidden: Bool
}

/// The names of the columns, above the rows, on a wide screen.
private struct TreeColumnsHeader: View {
    var body: some View {
        HStack(spacing: 12) {
            Text("Name").frame(maxWidth: .infinity, alignment: .leading)
            Text("Kind").frame(width: TreeRow.kindWidth, alignment: .leading)
            Text("Changed").frame(width: TreeRow.dateWidth, alignment: .leading)
            Text("Size").frame(width: TreeRow.sizeWidth, alignment: .trailing)
            // Where a row's mark goes.
            Color.clear.frame(width: TreeRow.markWidth, height: 1)
        }
        .font(.footnote.weight(.semibold))
        .foregroundStyle(.secondary)
        .textCase(nil)
        .accessibilityHidden(true)
    }
}

/// One row of the tree: indented by its depth, with a disclosure button on
/// a folder.
struct TreeRow: View {
    static let kindWidth: CGFloat = 130
    static let dateWidth: CGFloat = 150
    static let sizeWidth: CGFloat = 84
    static let markWidth: CGFloat = 26

    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(GitSession.self) private var git: GitSession?
    let item: BrowseItem
    let depth: Int
    let expanded: Bool
    let loading: Bool
    let columns: Bool
    var selecting = false
    let open: () -> Void
    let toggle: () -> Void

    /// How far a row of a depth is set in. Less at the largest text sizes,
    /// where width is what names need, and never more than eight levels'
    /// worth: a deep tree must not push names off a phone.
    static func indent(_ depth: Int, large: Bool) -> CGFloat {
        CGFloat(min(depth, 8)) * (large ? 10 : 18)
    }

    var body: some View {
        HStack(spacing: 6) {
            Color.clear.frame(width: Self.indent(depth, large: typeSize.isAccessibilitySize), height: 1)
            disclosure
            if selecting {
                label
            } else {
                Button(action: open) { label }
                    .buttonStyle(.row)
            }
        }
        // A placeholder sits in its place, dimmed (SPEC §17.3).
        .opacity(item.source == nil ? 1 : 0.55)
    }

    @ViewBuilder private var disclosure: some View {
        if item.kind == .folder, item.source == nil {
            Button {
                if RowPress.mayOpen { toggle() }
            } label: {
                Group {
                    if loading {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "chevron.forward")
                            .font(.footnote.weight(.semibold))
                            .rotationEffect(.degrees(expanded ? 90 : 0))
                            .foregroundStyle(.secondary)
                    }
                }
                .frame(width: 28, height: 36)
                .contentShape(.rect)
            }
            .buttonStyle(.borderless)
            #if DEBUG
                .pressKey("Expand \(item.name)")
            #endif
            // Not the finger's, so not asked (`RowPress`).
            .accessibilityAction { toggle() }
            .accessibilityLabel(expanded ? Text("Collapse \(item.name)") : Text("Expand \(item.name)"))
            // Found by its label: the row's identifier (`item.<name>`,
            // from `ItemInteractions`) replaces any given here.
            .accessibilityValue(expanded ? Text("Expanded") : Text("Collapsed"))
        } else {
            Color.clear.frame(width: 28, height: 1)
        }
    }

    private var label: some View {
        HStack(spacing: 12) {
            HStack(spacing: 10) {
                FileIcon(item: item, side: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text(verbatim: item.name)
                        .font(.body)
                        .lineLimit(typeSize.isAccessibilitySize ? 4 : (columns ? 1 : 2))
                        .foregroundStyle(item.hidden ? .secondary : .primary)
                    if !columns {
                        let detail = ItemRow.detail(item)
                        if !detail.isEmpty {
                            Text(verbatim: detail)
                                .font(.footnote)
                                .foregroundStyle(item.isDamaged ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                                .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if columns {
                Group {
                    Text(item.isDamaged ? "Damaged" : FileKind(item).name)
                        .frame(width: Self.kindWidth, alignment: .leading)
                    Text(verbatim: FileFormat.when(item.modifiedMs))
                        .frame(width: Self.dateWidth, alignment: .leading)
                    Text(verbatim: item.kind == .folder || item.isDamaged ? "" : FileFormat.size(item.size))
                        .monospacedDigit()
                        .frame(width: Self.sizeWidth, alignment: .trailing)
                }
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
            HStack(spacing: 4) {
                if item.isDamaged { DamagedGlyph() }
                if let mark = item.mark { ItemMarkView(mark: mark) }
                GitMarkView(item: item)
                if let cloud = item.cloud?.shown { CloudMark(shown: cloud) }
            }
            .frame(minWidth: columns ? Self.markWidth : 0, alignment: .trailing)
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(verbatim: ItemRow.spoken(item, git: git?.mark(of: item))))
        .accessibilityValue(depth > 0 ? Text("Level \(depth + 1)") : Text(verbatim: ""))
        .accessibilityAddTraits(item.kind == .folder ? .isButton : [])
    }
}

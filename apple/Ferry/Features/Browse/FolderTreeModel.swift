import FerryCore
import Observation
import SwiftUI

/// The tree view's folders that are open (SPEC §17.4, "Tree"): which are
/// expanded, what each holds, and the one flat list of rows the screen
/// draws.
///
/// A folder is listed only when it is opened, a page at a time, in the
/// order and with the hidden files the folder on screen is shown with. The
/// rows are one flat array, made by a single walk, so the list above it
/// stays a lazy list however many thousand rows there are: only the rows on
/// screen are ever built.
@MainActor
@Observable
final class FolderTreeModel {
    /// What one expanded folder holds, so far.
    struct Branch: Equatable {
        var items: [BrowseItem] = []
        /// Where the next page starts. `nil`: everything is here.
        var nextOffset: UInt32?
        var total = 0
        var isLoading = false
        var failure: FerryError?
    }

    /// One row of the tree.
    enum Row: Identifiable, Equatable {
        case item(BrowseItem, depth: Int, expanded: Bool, loading: Bool)
        /// "Show more" under a folder with more than a page inside.
        case more(parent: String, depth: Int, left: Int)
        /// A folder that could not be listed, in its place.
        case failed(parent: String, depth: Int, error: FerryError)
        /// An expanded folder with nothing in it.
        case empty(parent: String, depth: Int)

        var id: String {
            switch self {
            case .item(let item, _, _, _): item.path
            case .more(let parent, _, _): parent + "\u{0}more"
            case .failed(let parent, _, _): parent + "\u{0}failed"
            case .empty(let parent, _): parent + "\u{0}empty"
            }
        }
    }

    static let pageSize: UInt32 = 200

    let ref: FolderRef
    private let core: any CoreClient

    private(set) var expanded: Set<String> = []
    private(set) var branches: [String: Branch] = [:]
    /// The order and the hidden files of the folder on screen: every
    /// branch is listed the same way, or the tree would be sorted one way
    /// at the top and another inside.
    private var sort: BrowseSort?
    private var showHidden: Bool?
    private var follower: Task<Void, Never>?

    init(ref: FolderRef, core: any CoreClient) {
        self.ref = ref
        self.core = core
    }

    // MARK: Reading

    func isExpanded(_ item: BrowseItem) -> Bool { expanded.contains(item.path) }

    /// Every row to draw, from the top rows down, depth first.
    func rows(top: [BrowseItem]) -> [Row] {
        var out: [Row] = []
        out.reserveCapacity(top.count + branches.values.reduce(0) { $0 + $1.items.count })
        append(top, depth: 0, to: &out)
        return out
    }

    private func append(_ items: [BrowseItem], depth: Int, to out: inout [Row]) {
        for item in items {
            guard item.kind == .folder, expanded.contains(item.path) else {
                out.append(.item(item, depth: depth, expanded: false, loading: false))
                continue
            }
            let branch = branches[item.path] ?? Branch()
            out.append(.item(item, depth: depth, expanded: true, loading: branch.isLoading && branch.items.isEmpty))
            append(branch.items, depth: depth + 1, to: &out)
            if let failure = branch.failure {
                out.append(.failed(parent: item.path, depth: depth + 1, error: failure))
            } else if branch.nextOffset != nil {
                out.append(.more(parent: item.path, depth: depth + 1, left: max(0, branch.total - branch.items.count)))
            } else if branch.items.isEmpty, !branch.isLoading {
                out.append(.empty(parent: item.path, depth: depth + 1))
            }
        }
    }

    /// The rows beside an item: what the viewer swipes through.
    func siblings(of item: BrowseItem, top: [BrowseItem]) -> [BrowseItem] {
        let parent = FileNames.parent(of: item.path)
        return parent == ref.path ? top : (branches[parent]?.items ?? [item])
    }

    /// Every item the tree holds, whatever its depth: what a drag looks in.
    func everyItem(top: [BrowseItem]) -> [BrowseItem] {
        top + branches.filter { expanded.contains($0.key) }.values.flatMap(\.items)
    }

    // MARK: Opening and closing

    /// Follows the folder on screen: its order and its hidden files. A
    /// change lists every open folder again.
    func adopt(sort: BrowseSort, showHidden: Bool) async {
        guard self.sort != sort || self.showHidden != showHidden else { return }
        let first = self.sort == nil
        self.sort = sort
        self.showHidden = showHidden
        if !first { await reloadAll(.cacheThenRefresh) }
    }

    func toggle(_ item: BrowseItem) async {
        if expanded.contains(item.path) { collapse(item) } else { await expand(item) }
    }

    func expand(_ item: BrowseItem) async {
        guard item.kind == .folder, item.source == nil, !expanded.contains(item.path) else { return }
        expanded.insert(item.path)
        follow()
        await load(item.path, mode: .cacheThenRefresh)
    }

    /// Closes a folder and every folder open inside it. What they held is
    /// forgotten: opening again asks again.
    func collapse(_ item: BrowseItem) {
        let prefix = item.path + "/"
        expanded = expanded.filter { $0 != item.path && !$0.hasPrefix(prefix) }
        branches = branches.filter { $0.key != item.path && !$0.key.hasPrefix(prefix) }
    }

    func collapseAll() {
        expanded = []
        branches = [:]
    }

    /// The next page of a folder with more inside than one page.
    func loadMore(in parent: String) async {
        guard let branch = branches[parent], let offset = branch.nextOffset, !branch.isLoading else { return }
        branches[parent]?.isLoading = true
        do {
            let page = try await core.browse(request: request(parent, .cacheOnly, offset: offset))
            guard expanded.contains(parent), var branch = branches[parent] else { return }
            let known = Set(branch.items.map(\.path))
            branch.items += OwnFiles.visible(page.items).items.filter { !known.contains($0.path) }
            branch.nextOffset = page.nextOffset
            branch.isLoading = false
            branches[parent] = branch
        } catch {
            branches[parent]?.isLoading = false
            branches[parent]?.failure = FerryError.from(error)
        }
    }

    func retry(_ parent: String) async {
        branches[parent]?.failure = nil
        await load(parent, mode: .refresh)
    }

    /// Lists every open folder again: pull to refresh.
    func reloadAll(_ mode: BrowseMode) async {
        // Parents before children, so that a folder that has gone takes
        // what was open inside it with it.
        for path in expanded.sorted() where expanded.contains(path) {
            await load(path, mode: mode)
        }
    }

    func stop() {
        follower?.cancel()
        follower = nil
    }

    // MARK: Inside

    private func request(_ path: String, _ mode: BrowseMode, offset: UInt32) -> BrowseRequest {
        BrowseRequest(
            locationId: ref.locationId, path: path, sort: sort, showHidden: showHidden, mode: mode, offset: offset,
            limit: Self.pageSize)
    }

    private func load(_ path: String, mode: BrowseMode) async {
        var branch = branches[path] ?? Branch()
        branch.isLoading = true
        branch.failure = nil
        branches[path] = branch
        do {
            let page = try await core.browse(request: request(path, mode, offset: 0))
            guard expanded.contains(path) else { return }
            let shown = OwnFiles.visible(page.items)
            var branch = Branch()
            branch.items = shown.items
            branch.nextOffset = page.nextOffset
            branch.total = max(0, Int(page.total) - shown.left)
            branches[path] = branch
            // A folder inside that is no longer there cannot stay open.
            let alive = Set(shown.items.filter { $0.kind == .folder }.map(\.path))
            let prefix = path + "/"
            for open in expanded where open.hasPrefix(prefix) {
                let child = prefix + (open.dropFirst(prefix.count).split(separator: "/").first.map(String.init) ?? "")
                if !alive.contains(child), page.nextOffset == nil {
                    expanded.remove(open)
                    branches[open] = nil
                }
            }
        } catch {
            guard expanded.contains(path) else { return }
            let error = FerryError.from(error)
            if error.kind() == .notFound || error.kind() == .locked {
                // Gone, or behind a lock: nothing of it is shown.
                let prefix = path + "/"
                expanded = expanded.filter { $0 != path && !$0.hasPrefix(prefix) }
                branches = branches.filter { $0.key != path && !$0.key.hasPrefix(prefix) }
            } else {
                branches[path]?.isLoading = false
                // What was listed stays, with the reason under it.
                branches[path]?.failure = error
            }
        }
    }

    private func follow() {
        guard follower == nil else { return }
        let events = core.events()
        let location = ref.locationId
        follower = Task { [weak self] in
            for await event in events {
                guard let self else { return }
                switch event {
                case .folderChanged(let id, let folder) where id == location && self.expanded.contains(folder):
                    await self.load(folder, mode: .cacheThenRefresh)
                case .listingRefreshed(let id, let folder, let changed)
                where id == location && changed && self.expanded.contains(folder):
                    await self.load(folder, mode: .cacheOnly)
                case .vaultLocked:
                    // A locked vault shows nothing of what it held (SPEC §10.5).
                    self.collapseAll()
                case .missed:
                    await self.reloadAll(.cacheThenRefresh)
                default:
                    break
                }
            }
        }
    }
}

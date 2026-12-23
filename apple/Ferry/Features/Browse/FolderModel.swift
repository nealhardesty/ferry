import FerryCore
import Observation
import SwiftUI

/// One folder on screen: its rows, how it is shown, what is selected, and
/// everything that can be done to it.
///
/// It handles the states of SPEC §16.4: the cached rows at once with a
/// progress mark while the store is asked; a blank spinner only when
/// nothing is cached; the cached rows with the reason when the store
/// cannot be reached; a locked vault; and an error in words with a retry.
@MainActor
@Observable
final class FolderModel {
    enum Phase: Equatable {
        /// Nothing to show yet.
        case loading
        /// Rows, possibly none.
        case loaded
        /// A vault that is locked (SPEC §16.4, "Locked vault").
        case locked
        /// Nothing cached and the store could not be listed.
        case failed(FerryError)
    }

    /// Something an operation could not do, with the item it was about.
    struct Problem: Identifiable, Equatable {
        let id = UUID()
        var title: LocalizedStringResource
        var error: FerryError
    }

    let ref: FolderRef
    private let core: any CoreClient
    private let pageSize: UInt32 = 200

    private(set) var phase: Phase = .loading
    private(set) var items: [BrowseItem] = []
    private(set) var total = 0
    private(set) var hiddenCount = 0
    private(set) var view = FolderViewResolved(
        view: .list, sort: BrowseSort(key: .name, descending: false, foldersFirst: true), iconSize: .medium,
        showHidden: true)
    /// The store is being asked while the cached rows show.
    private(set) var isRefreshing = false
    /// Why the rows are the cached ones: the store could not be reached.
    private(set) var staleBecause: FerryError?
    private(set) var isFavourite = false
    /// Whether the store can hold a folder with nothing in it. S3 cannot:
    /// a folder there exists while something is below it (SPEC §8).
    private(set) var holdsEmptyFolders = true
    /// False when the location takes no writes: what would change it is
    /// then not offered.
    private(set) var canWrite = true

    /// The paths of the selected rows.
    var selection = Set<String>()
    var isSelecting = false {
        didSet { if !isSelecting { selection = [] } }
    }
    var problem: Problem?

    private var nextOffset: UInt32?
    private var follower: Task<Void, Never>?
    private var loadingMore = false
    private var generation = 0

    init(ref: FolderRef, core: any CoreClient) {
        self.ref = ref
        self.core = core
    }

    // MARK: Reading

    var isEmpty: Bool { phase == .loaded && items.isEmpty }
    var selectedItems: [BrowseItem] { items.filter { selection.contains($0.path) } }
    var names: Set<String> { Set(items.map(\.name)) }
    var hasMore: Bool { nextOffset != nil }

    /// Shows the folder: from the cache at once, then checked against the
    /// store (SPEC §9.7, "Listing"). Also begins following the core's
    /// events for this folder.
    func appear() async {
        follow()
        if NewFolders.holds(ref.place) { holdsEmptyFolders = false }
        // A folder something was written into since it was last asked for
        // is asked for again, not taken from memory (StaleFolders).
        await load(StaleFolders.take(ref.place) ? .refresh : .cacheThenRefresh)
        if phase == .loaded {
            try? await core.noteRecent(locationId: ref.locationId, path: ref.path, isFolder: true)
        }
        await readFavourite()
        canWrite = await core.isWritable(locationId: ref.locationId)
        if let abilities = try? await core.locations().first(where: { $0.id == ref.locationId })?.abilities {
            holdsEmptyFolders = abilities.abilities.contains(.emptyFolders)
        }
    }

    /// Asks the store again, whatever the cache holds: pull to refresh.
    func refresh() async {
        await load(.refresh)
    }

    func load(_ mode: BrowseMode) async {
        if mode == .refresh {
            // A change heard while the server is being asked must not put
            // the older, cached listing over the answer: it waits its turn.
            refreshing += 1
            await fetch(mode)
            refreshing -= 1
            if refreshing == 0, changedMeanwhile {
                changedMeanwhile = false
                await fetch(.cacheThenRefresh)
            }
        } else if refreshing > 0 {
            changedMeanwhile = true
        } else {
            await fetch(mode)
        }
    }

    /// Full refreshes under way, and whether a change was heard during one.
    private var refreshing = 0
    private var changedMeanwhile = false

    private func fetch(_ mode: BrowseMode) async {
        generation += 1
        let mine = generation
        do {
            let page = try await core.browse(request: request(mode, offset: 0))
            guard mine == generation else { return }
            show(page, replacing: true)
        } catch let error as FerryError {
            guard mine == generation else { return }
            fail(error)
        } catch {
            guard mine == generation else { return }
            fail(.unexpected(error))
        }
    }

    /// Fetches the next page when the last rows come on screen: long lists
    /// are paged (ARCHITECTURE §9.1).
    func loadMoreIfNeeded(after item: BrowseItem) async {
        guard let offset = nextOffset, !loadingMore, items.suffix(20).contains(where: { $0.path == item.path })
        else { return }
        loadingMore = true
        defer { loadingMore = false }
        let mine = generation
        guard let page = try? await core.browse(request: request(.cacheOnly, offset: offset)), mine == generation
        else { return }
        show(page, replacing: false)
    }

    private func request(_ mode: BrowseMode, offset: UInt32) -> BrowseRequest {
        BrowseRequest(
            locationId: ref.locationId, path: ref.path, sort: nil, showHidden: nil, mode: mode, offset: offset,
            limit: pageSize)
    }

    private func show(_ page: BrowsePage, replacing: Bool) {
        if replacing {
            items = page.items
        } else {
            let known = Set(items.map(\.path))
            items += page.items.filter { !known.contains($0.path) }
        }
        total = Int(page.total)
        hiddenCount = Int(page.hiddenCount)
        nextOffset = page.nextOffset
        view = page.view
        isRefreshing = page.refreshing
        staleBecause = page.refreshError
        phase = .loaded
        selection.formIntersection(Set(items.map(\.path)))
    }

    private func fail(_ error: FerryError) {
        isRefreshing = false
        if error.kind() == .locked {
            // A locked vault shows nothing of what it held (SPEC §10.5).
            items = []
            selection = []
            phase = .locked
        } else if error.kind() == .notFound, NewFolders.holds(ref.place) {
            // A folder just named on a store that keeps no empty folders
            // (S3) is not there until something is in it: shown as empty,
            // which it is, not as missing.
            items = []
            total = 0
            hiddenCount = 0
            nextOffset = nil
            staleBecause = nil
            phase = .loaded
        } else if phase == .loaded, !items.isEmpty {
            // What was here stays, with the reason beside it.
            staleBecause = error
        } else {
            phase = .failed(error)
        }
    }

    private func follow() {
        guard follower == nil else { return }
        let events = core.events()
        let location = ref.locationId
        let path = ref.path
        follower = Task { [weak self] in
            for await event in events {
                guard let self else { return }
                switch event {
                case .listingRefreshed(let id, let folder, let changed) where id == location && folder == path:
                    self.isRefreshing = false
                    self.staleBecause = nil
                    if changed { await self.load(.cacheOnly) }
                case .listingRefreshFailed(let id, let folder, let error) where id == location && folder == path:
                    if error.kind() == .locked, self.phase != .locked {
                        // A check begun while the vault was locked, ending
                        // after it was unlocked, says "locked" about a
                        // vault that no longer is. Asked again, the core
                        // says how it is now.
                        await self.load(.cacheThenRefresh)
                    } else {
                        self.fail(error)
                    }
                case .folderChanged(let id, let folder):
                    guard id == location, folder == path else {
                        StaleFolders.note(ItemPlace(locationId: id, path: folder))
                        continue
                    }
                    // Asked for again in full: a listing kept from before
                    // the change is not always dropped (StaleFolders).
                    await self.load(.refresh)
                    _ = StaleFolders.take(ItemPlace(locationId: id, path: folder))
                case .transferChanged(let record)
                where (record.state == .failed || record.state == .cancelled) && record.touches(location):
                    // Listing is where a file stranded by a cut-off replace
                    // gets its name back (SPEC §9.7).
                    await self.load(.refresh)
                case .syncRunFinished:
                    // A run may have written here and names no folder.
                    await self.load(.refresh)
                    _ = StaleFolders.take(ItemPlace(locationId: location, path: path))
                case .vaultLocked, .vaultUnlocked, .missed:
                    await self.load(.cacheThenRefresh)
                default:
                    break
                }
            }
        }
    }

    func disappear() {
        follower?.cancel()
        follower = nil
    }

    // MARK: How the folder is shown (SPEC §17.4)

    func setView(_ kind: ViewKind) async {
        await remember(
            FolderViewSettings(
                view: kind, sortKey: view.sort.key, sortDescending: view.sort.descending,
                foldersFirst: view.sort.foldersFirst, iconSize: view.iconSize, showHidden: nil))
    }

    /// Choosing the order in force again turns it round.
    func setSort(_ key: BrowseSortKey) async {
        let descending = key == view.sort.key ? !view.sort.descending : (key == .date || key == .size)
        await remember(
            FolderViewSettings(
                view: view.view, sortKey: key, sortDescending: descending, foldersFirst: view.sort.foldersFirst,
                iconSize: view.iconSize, showHidden: nil))
    }

    func setFoldersFirst(_ on: Bool) async {
        await remember(
            FolderViewSettings(
                view: view.view, sortKey: view.sort.key, sortDescending: view.sort.descending, foldersFirst: on,
                iconSize: view.iconSize, showHidden: nil))
    }

    func setIconSize(_ size: IconSize) async {
        await remember(
            FolderViewSettings(
                view: view.view, sortKey: view.sort.key, sortDescending: view.sort.descending,
                foldersFirst: view.sort.foldersFirst, iconSize: size, showHidden: nil))
    }

    /// One switch for the whole location (SPEC §17.4).
    func setShowHidden(_ show: Bool) async {
        await attempt("Could not change the view") {
            try await self.core.setShowHidden(locationId: self.ref.locationId, show: show)
        }
        await load(.cacheOnly)
    }

    private func remember(_ settings: FolderViewSettings) async {
        await attempt("Could not change the view") {
            try await self.core.setFolderView(locationId: self.ref.locationId, path: self.ref.path, settings: settings)
        }
        await load(.cacheOnly)
    }

    // MARK: Selection

    func toggle(_ item: BrowseItem) {
        if selection.contains(item.path) { selection.remove(item.path) } else { selection.insert(item.path) }
    }

    func selectAll() {
        isSelecting = true
        selection = Set(items.map(\.path))
    }

    // MARK: Operations (SPEC §9.1, §17.1)

    /// Renames at once. A name that is taken is refused, never replaced.
    @discardableResult
    func rename(_ item: BrowseItem, to name: String) async -> Bool {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard name != item.name else { return true }
        return await attempt("Could not rename “\(item.name)”") {
            _ = try await self.core.rename(
                locationId: item.locationId, from: item.path, to: FileNames.join(self.ref.path, name))
            await self.load(.refresh)
        }
    }

    @discardableResult
    func newFolder(named name: String) async -> Bool {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return await attempt("Could not make “\(name)”") {
            _ = try await self.core.createFolder(
                locationId: self.ref.locationId, path: FileNames.join(self.ref.path, name))
            if !self.holdsEmptyFolders {
                NewFolders.note(ItemPlace(locationId: self.ref.locationId, path: FileNames.join(self.ref.path, name)))
            }
            await self.load(.refresh)
        }
    }

    /// A new, empty file (SPEC §17.1: text, Markdown or HTML). Returns the
    /// row to open in the editor.
    func newFile(named name: String, content: Data = Data()) async -> BrowseItem? {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        var made: BrowseItem?
        await attempt("Could not make “\(name)”") {
            made = try await self.core.createFile(
                locationId: self.ref.locationId, folder: self.ref.path, name: name, content: content)
            await self.load(.refresh)
        }
        return made
    }

    /// Deletes through the queue. The confirmation, with its count, is the
    /// caller's (SPEC §9.1).
    func delete(_ items: [BrowseItem]) async {
        guard !items.isEmpty else { return }
        await attempt("Could not delete") {
            _ = try await self.core.queueDelete(locationId: self.ref.locationId, paths: items.map(\.path))
            self.isSelecting = false
        }
    }

    func duplicate(_ item: BrowseItem) async {
        await attempt("Could not duplicate “\(item.name)”") {
            _ = try await self.core.queueDuplicate(locationId: item.locationId, path: item.path)
        }
    }

    func compress(_ items: [BrowseItem]) async {
        guard !items.isEmpty else { return }
        await attempt("Could not compress") {
            _ = try await self.core.queueCompress(locationId: self.ref.locationId, paths: items.map(\.path))
            self.isSelecting = false
        }
    }

    func extract(_ item: BrowseItem) async {
        await attempt("Could not extract “\(item.name)”") {
            _ = try await self.core.queueExtract(archive: ItemPlace(locationId: item.locationId, path: item.path))
        }
    }

    /// Copies or moves a selection into another folder, asking about names
    /// that are taken (SPEC §9.2).
    func transfer(_ paths: [String], from location: Int64, to destination: ItemPlace, move: Bool) async {
        guard !paths.isEmpty else { return }
        await attempt(move ? "Could not move" : "Could not copy") {
            if move {
                _ = try await self.core.queueMove(from: location, paths: paths, to: destination, clash: .ask)
            } else {
                _ = try await self.core.queueCopy(from: location, paths: paths, to: destination, clash: .ask)
            }
            self.isSelecting = false
        }
    }

    /// Brings files from outside Ferry into this folder: the document
    /// picker, the Photos picker, a drop from another app.
    func importFiles(_ urls: [URL]) async {
        guard !urls.isEmpty else { return }
        await attempt("Could not add the files") {
            // Queued: the folder hears of it when the job has written
            // here. One that is done as it comes back already has.
            let job = try await self.core.importFiles(urls, to: self.ref.place)
            if job.state == .done { await self.load(.refresh) }
        }
    }

    // MARK: Favourites

    func toggleFavourite(_ item: BrowseItem? = nil) async {
        let place = item.map { ItemPlace(locationId: $0.locationId, path: $0.path) } ?? ref.place
        await attempt("Could not change Favourites") {
            let all = try await self.core.favourites()
            if all.contains(where: { $0.locationId == place.locationId && $0.path == place.path }) {
                try await self.core.removeFavourite(locationId: place.locationId, path: place.path)
            } else {
                try await self.core.addFavourite(locationId: place.locationId, path: place.path)
            }
        }
        await readFavourite()
        // The rows carry the answer too: read again, from what is cached.
        if item != nil { await load(.cacheOnly) }
    }

    private func readFavourite() async {
        let all = (try? await core.favourites()) ?? []
        isFavourite = all.contains { $0.locationId == ref.locationId && $0.path == ref.path }
    }

    @discardableResult
    private func attempt(_ title: LocalizedStringResource, _ work: () async throws -> Void) async -> Bool {
        do {
            try await work()
            return true
        } catch let error as FerryError {
            problem = Problem(title: title, error: error)
        } catch {
            problem = Problem(title: title, error: .unexpected(error))
        }
        return false
    }
}

/// Folders named on a store that keeps no empty folders, which exist only
/// once something is put in them (SPEC §8).
@MainActor
enum NewFolders {
    private static var named: Set<ItemPlace> = []

    static func note(_ place: ItemPlace) {
        if named.count > 500 { named.removeAll() }
        named.insert(place)
    }

    static func holds(_ place: ItemPlace) -> Bool { named.contains(place) }
}

/// Folders written into while no screen was showing them.
///
/// The core says a folder changed (`folderChanged`) and forgets its cached
/// listing, but a vault's folder listed again straight afterwards still
/// came back as it was before a queued copy, stamped as new, until it was
/// asked for with `refresh` (found 2026-12-23; VaultLiveTests, SPEC §27).
/// So a changed folder is asked for in full the next time it is shown:
/// one listing, which the forgotten cache would have cost anyway.
@MainActor
enum StaleFolders {
    private static var changed: Set<ItemPlace> = []
    /// After `noteAll`: every folder is taken as changed until it has been
    /// asked for once, and these are the ones that have been.
    private static var everything = false
    private static var askedSince: Set<ItemPlace> = []

    static func note(_ place: ItemPlace) {
        // Bounded: a long session does not grow it for ever, and nothing
        // noted is forgotten by the bound.
        if changed.count > 2_000 { noteAll() }
        changed.insert(place)
    }

    /// Something wrote to folders without naming them: a sync's run.
    static func noteAll() {
        everything = true
        changed.removeAll()
        askedSince.removeAll()
    }

    /// Whether the folder changed since it was last asked for; asking clears it.
    static func take(_ place: ItemPlace) -> Bool {
        let noted = changed.remove(place) != nil
        guard everything else { return noted }
        if askedSince.count > 2_000 { askedSince.removeAll() }
        return askedSince.insert(place).inserted || noted
    }
}

extension TransferRecord {
    /// Whether the job reads from or writes to a location.
    func touches(_ location: Int64) -> Bool {
        sourceLocationId == location || destLocationId == location
    }
}

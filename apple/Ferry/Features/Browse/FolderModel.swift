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
        /// Where it happened, when that is not this folder's location.
        var locationId: Int64?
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
    /// Something is dragged over a file's row, and the folder would take it.
    var rowTakesDrop = false
    /// This is where a server's shares are listed (SPEC §8.11): a share is
    /// opened, and nothing is made, put, renamed or deleted here.
    private(set) var isShareLevel = false
    /// Room left on the store, where the store says (SPEC §8). Read after
    /// the rows, and never waited for.
    private(set) var freeBytes: UInt64?

    /// The file that Show in Folder led to, until something is opened.
    var marked: String?
    /// Where to scroll to, each time it was found anew.
    struct Sight: Equatable {
        var path: String
        var count: Int
    }
    private(set) var sight: Sight?
    /// It was asked for and is not in the folder.
    private(set) var notThere: String?
    /// The file being looked for.
    private var wanted: String?
    /// The file looked for is a hidden one: this screen shows them.
    private var showsHiddenToo = false

    /// The paths of the selected rows.
    var selection = Set<String>()
    var isSelecting = false {
        didSet { if isSelecting { marked = nil } else { selection = [] } }
    }
    var problem: Problem?

    /// Asks iCloud again while a file is on its way (SPEC §8.2).
    private var cloudWatch: Task<Void, Never>?

    private var nextOffset: UInt32?
    /// How many of Ferry's own files the pages so far held: not counted.
    private var ownLeftOut = 0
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

    /// The names beside `item`, for the sheet that renames it: this folder's
    /// when the item is in it. `nil` when it is somewhere else (a search
    /// result, a favorite): then the core says whether a name is taken.
    func names(besides item: BrowseItem) -> Set<String>? {
        item.locationId == ref.locationId && FileNames.parent(of: item.path) == ref.path ? names : nil
    }
    var hasMore: Bool { nextOffset != nil }

    /// Shows the folder: from the cache at once, then checked against the
    /// store (SPEC §9.7, "Listing"). Also begins following the core's
    /// events for this folder.
    func appear() async {
        follow()
        if phase == .loading { await learnView() }
        let location = try? await core.locations().first(where: { $0.id == ref.locationId })
        if NewFolders.holds(ref.place) { holdsEmptyFolders = false }
        await learnShareLevel()
        await load(.cacheThenRefresh)
        if phase == .loaded {
            try? await core.noteRecent(locationId: ref.locationId, path: ref.path, isFolder: true)
        }
        await readFavourite()
        canWrite = await core.isWritable(locationId: ref.locationId)
        if let abilities = location?.abilities {
            holdsEmptyFolders = abilities.abilities.contains(.emptyFolders)
        }
        // Space belongs to a share, so a list of shares has none to say.
        freeBytes =
            isShareLevel ? nil : (try? await core.locationUsage(id: ref.locationId, path: ref.path))?.available
    }

    /// List, icons, tree or slideshow, from the device's own record: known
    /// before the rows are, so that the view need not change with them.
    private func learnView() async {
        var kind = (try? await core.folderView(locationId: ref.locationId, path: ref.path))?.view
        if kind == nil {
            switch try? await core.settingJSON(key: SettingKey.defaultView.name) {
            case "\"icons\"": kind = .icons
            case "\"tree\"": kind = .tree
            default: break
            }
        }
        guard let kind, phase == .loading else { return }
        view = FolderViewResolved(
            view: kind, sort: view.sort, iconSize: view.iconSize, showHidden: view.showHidden)
    }

    /// Whether this is the top of a connection to all of a server's
    /// shares. Known before the rows are, and when there are none.
    private func learnShareLevel() async {
        guard ref.isRoot, let locations = try? await core.locations() else { return }
        isShareLevel = await ShareLevel.tops(core: core, among: locations).contains(ref.locationId)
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
            await seek()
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

    /// Brings a file into sight and marks it, however far down it is.
    func bring(_ path: String) async {
        (wanted, marked, notThere) = (path, nil, nil)
        await seek()
    }

    private func seek() async {
        // The marked one is looked for again in a listing that came anew,
        // which begins with its first rows.
        let asked = wanted != nil
        guard let path = wanted ?? marked, phase == .loaded else { return }
        if !asked, items.contains(where: { $0.path == path }) { return }
        let mine = generation
        while !items.contains(where: { $0.path == path }), let offset = nextOffset {
            guard let page = try? await core.browse(request: request(.cacheOnly, offset: offset)),
                mine == generation, wanted ?? marked == path
            else { return }
            show(page, replacing: false)
        }
        if items.contains(where: { $0.path == path }) {
            (wanted, marked) = (nil, path)
            sight = Sight(path: path, count: (sight?.count ?? 0) + 1)
        } else if !asked {
            // Deleted or renamed here: nobody has to be told.
            if !isRefreshing { marked = nil }
        } else if hiddenCount > 0, !showsHiddenToo {
            showsHiddenToo = true
            await load(.cacheOnly)
        } else if !isRefreshing {
            // The last word: the store has answered, or cannot be asked.
            if staleBecause == nil { notThere = path }
            wanted = nil
            if showsHiddenToo {
                showsHiddenToo = false
                await load(.cacheOnly)
            }
        }
    }

    private func request(_ mode: BrowseMode, offset: UInt32) -> BrowseRequest {
        BrowseRequest(
            locationId: ref.locationId, path: ref.path, sort: nil, showHidden: showsHiddenToo ? true : nil,
            mode: mode, offset: offset, limit: pageSize)
    }

    private func show(_ page: BrowsePage, replacing: Bool) {
        // Ferry's own files are not the user's to see here (OwnFiles).
        let shown = OwnFiles.visible(page.items)
        if replacing {
            items = shown.items
            ownLeftOut = shown.left
        } else {
            let known = Set(items.map(\.path))
            items += shown.items.filter { !known.contains($0.path) }
            ownLeftOut += shown.left
        }
        if ref.isRoot, !items.isEmpty { isShareLevel = items.contains(where: \.isShare) }
        watchCloud()
        total = max(0, Int(page.total) - ownLeftOut)
        // Ferry's own hidden files are never shown, so they are not
        // "hidden files" to offer: the core says how many (SPEC §17.5).
        hiddenCount = max(0, Int(page.hiddenCount) - Int(page.hiddenFerryOwn))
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
                    if changed { await self.load(.cacheOnly) } else { await self.seek() }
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
                case .folderChanged(let id, let folder) where id == location && folder == path:
                    // Exactly this folder, under the ID this screen shows
                    // it by: a transfer, a sync's run and the file calls
                    // each name the folders they write (SPEC §9.7). The
                    // core has dropped what it held before saying so.
                    await self.load(.cacheThenRefresh)
                case .transferChanged(let record)
                where (record.state == .failed || record.state == .cancelled) && record.touches(location):
                    // Listing is where a file stranded by a cut-off replace
                    // gets its name back (SPEC §9.7).
                    await self.load(.refresh)
                case .definitionsChanged(.connections) where self.ref.isRoot:
                    // The connection may now be to one share, or to all.
                    let was = self.isShareLevel
                    await self.learnShareLevel()
                    if was != self.isShareLevel { await self.load(.refresh) }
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
        cloudWatch?.cancel()
        cloudWatch = nil
    }

    // MARK: iCloud Drive (SPEC §8.2)

    /// Download Now: asks iCloud for the file and does not wait. The row
    /// says how far it has got as the core hears of it.
    func downloadNow(_ item: BrowseItem) async {
        await attempt("Could not download “\(item.name)”") {
            try await self.core.cloudDownload(locationId: item.locationId, path: item.path)
            await self.load(.refresh)
        }
    }

    /// Remove Download: the file's content goes back to iCloud; its row
    /// stays. Refused by the core while iCloud does not have the file.
    func removeDownload(_ item: BrowseItem) async {
        await attempt("Could not remove the download of “\(item.name)”") {
            try await self.core.cloudEvict(locationId: item.locationId, path: item.path)
            await self.load(.refresh)
        }
    }

    /// The rows whose content is on its way up or down.
    private var movingInCloud: [BrowseItem] {
        items.filter { $0.cloud.map { $0.content == .downloading || $0.uploading } ?? false }
    }

    /// While a file is on its way, iCloud is asked about it again every
    /// couple of seconds, and the folder is listed again only when an
    /// answer changed. The system's own notices come through the core as
    /// "this folder changed"; this is for the progress between them, and
    /// for a notice that never came.
    private func watchCloud() {
        guard !movingInCloud.isEmpty, cloudWatch == nil else { return }
        cloudWatch = Task { [weak self] in
            defer { self?.cloudWatch = nil }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                guard let self, !Task.isCancelled else { return }
                let moving = self.movingInCloud
                if moving.isEmpty { return }
                var changed = false
                for item in moving {
                    let now = try? await self.core.cloudStatus(locationId: item.locationId, path: item.path)
                    guard let now else { continue }
                    let state = CloudState(
                        content: now.content, uploaded: now.uploaded, uploading: now.uploading,
                        percent: now.percent, error: now.error)
                    if state != item.cloud { changed = true }
                }
                if changed, !Task.isCancelled { await self.load(.refresh) }
            }
        }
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
        (showsHiddenToo, marked) = (false, nil)
        await attempt("Could not change the view") {
            try await self.core.setShowHidden(locationId: self.ref.locationId, show: show)
        }
        await load(.cacheOnly)
    }

    private func remember(_ settings: FolderViewSettings) async {
        await attempt("Could not change the view") {
            try await self.core.setFolderView(locationId: self.ref.locationId, path: self.ref.path, settings: settings)
        }
        // The setting as the core now holds it, at once: the listing below
        // may be made to wait by a refresh already under way, and whoever
        // changes a setting twice must meet the first change.
        if let page = try? await core.browse(request: request(.cacheOnly, offset: 0)) { view = page.view }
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
                locationId: item.locationId, from: item.path, to: FileNames.join(FileNames.parent(of: item.path), name))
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
            if self.isShareLevel { throw ShareLevel.refusal }
            // Queued: the folder hears of it when the job has written
            // here. One that is done as it comes back already has.
            let job = try await self.core.importFiles(urls, to: self.ref.place)
            if job.state == .done { await self.load(.refresh) }
        }
    }

    /// Paste: the clipboard's files, pictures and text, into this folder.
    func paste() async {
        guard canWrite else { return }
        guard !isShareLevel else {
            // From the keyboard: the menu does not offer it here.
            problem = Problem(title: "Could not paste", error: ShareLevel.refusal)
            return
        }
        let urls = await Clipboard.files(taken: names)
        await importFiles(urls)
    }

    // MARK: Favourites

    func toggleFavourite(_ item: BrowseItem? = nil) async {
        let place = item.map { ItemPlace(locationId: $0.locationId, path: $0.path) } ?? ref.place
        await attempt("Could not change Favorites") {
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

extension TransferRecord {
    /// Whether the job reads from or writes to a location.
    func touches(_ location: Int64) -> Bool {
        sourceLocationId == location || destLocationId == location
    }
}

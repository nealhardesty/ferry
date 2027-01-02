#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// The world behind `PreviewCore`: a few locations of made-up files, a
    /// transfer queue that really moves them, and the events the core would
    /// send while it does. All in memory, and the same at every launch.
    ///
    /// Previews, unit tests and the interface tests run against it, so every
    /// screen of Browse can be seen and driven with no store, no network and
    /// no disk. What a test wants to go wrong it arranges first:
    ///
    ///     let core = PreviewCore()
    ///     core.world.fail(ItemPlace(locationId: 2, path: "Films"), with: .previewUnreachable)
    ///     core.world.pace = .zero        // jobs finish as fast as they can
    final class PreviewWorld: Sendable {
        /// One file or folder.
        struct Node: Sendable {
            var kind: ItemKind
            var size: UInt64?
            var modifiedMs: Int64
            var content: Data?
            var version = 1
            /// The store's own name for it, where the stand-in gives one.
            var storeId: String?
        }

        /// One job of the queue, with what is still to do.
        struct Job: Sendable {
            var record: Draft
            var steps: [Step] = []
            var next = 0
            var rule: ClashPolicy
            var wantsPause = false
            var failures: [TransferFailure] = []
            var created: ItemPlace?
            var answer: CheckedContinuation<(ClashChoice, Bool), Never>?
            /// A person let it use mobile data.
            var agreed = false
        }

        /// One thing a job does to one item.
        struct Step: Sendable {
            enum Action: Sendable {
                case makeFolder
                case copyFile
                case remove
                case write(Data?)
            }

            var action: Action
            var from: ItemPlace?
            var to: ItemPlace?
            var bytes: UInt64 = 0
        }

        struct State: Sendable {
            var files: [Int64: [String: Node]] = [:]
            var views: [ItemPlace: FolderViewSettings] = [:]
            var showHidden: [Int64: Bool] = [:]
            var favourites: [FavouritePlace] = []
            /// Rows that stand for something kept elsewhere (SPEC §6.9): the
            /// mark each wears and where the real thing is.
            var placeholders: [ItemPlace: Placeholder] = [:]
            /// Files of a vault whose content is cut short (SPEC §10.4).
            var damaged: Set<ItemPlace> = []
            /// Where a file's content is, for a folder iCloud keeps
            /// (SPEC §8.2). A location with any entry is a cloud location.
            var cloud: [ItemPlace: CloudState] = [:]
            /// Locations whose store makes pictures of its own files.
            var storeThumbnails: Set<Int64> = []
            var recents: [RecentPlace] = []
            /// Where documents were left, and their bookmarks.
            var reading: [ItemPlace: ReadingPlace] = [:]
            var readingLayout = ReadingLayout.continuous
            /// What was read, the last first, for Continue Reading.
            var underWay: [ItemPlace] = []
            var readingPace: [ItemPlace: (UInt64, UInt32)] = [:]
            var bookmarks: [ItemPlace: [UInt32]] = [:]
            var jobs: [Int64: Job] = [:]
            var reports: [Int64: TransferReport] = [:]
            var faults: [ItemPlace: FerryError] = [:]
            var offline: Set<Int64> = []
            /// Locations that take no writes: Archive, a bucket kept as it is.
            var readOnly: Set<Int64> = [4]
            /// Locations whose top is a server's list of shares (SPEC §8.11).
            var shareTops: Set<Int64> = [8]
            var vaults: Set<Int64> = [3, 7]
            var locked: Set<Int64> = [3]
            var nextID: Int64 = 100
            var nextRegistration: UInt64 = 1
            var clock: Int64 = PreviewData.now
            var pace: Duration = .milliseconds(140)
            var listDelay: Duration = .zero
            /// Folders the core has no earlier list of.
            var unlisted: Set<ItemPlace> = []
            /// How the folders were asked for, in order.
            var asked: [BrowseMode] = []
            /// The device is on mobile data, and a job that sends or receives
            /// more than this asks first (SPEC §9.7). `nil`: nothing asks.
            var asksAbove: UInt64? = LaunchArguments.string("FerryMobileData").flatMap { UInt64($0) }
            /// Locations reached over the network.
            var remote: Set<Int64> = [2, 4, 5, 6, 8]
        }

        let hub = EventHub()
        let state: Mutex<State>

        init() {
            var seeded = State()
            PreviewSeed.fill(&seeded)
            state = Mutex(seeded)
        }

        // MARK: Arranging things

        /// How long each step of a job takes. Zero in unit tests.
        var pace: Duration {
            get { state.withLock { $0.pace } }
            set { state.withLock { $0.pace = newValue } }
        }

        /// How long a listing takes, to see the loading state.
        var listDelay: Duration {
            get { state.withLock { $0.listDelay } }
            set { state.withLock { $0.listDelay = newValue } }
        }

        /// Makes a folder one that was never listed.
        func setUnlisted(_ place: ItemPlace) {
            state.withLock { _ = $0.unlisted.insert(place) }
        }

        /// How folders were asked for since the last time this was asked.
        func takeAsked() -> [BrowseMode] {
            state.withLock { state in
                defer { state.asked = [] }
                return state.asked
            }
        }

        /// Puts the device on mobile data, with the size above which a job
        /// asks first, or takes it off again. What is asked and need not be
        /// any more goes on by itself.
        func setAsksAbove(_ bytes: UInt64?) {
            state.withLock { $0.asksAbove = bytes }
            letGo()
        }

        /// Makes listing a folder fail, as a store would.
        func fail(_ place: ItemPlace, with error: FerryError?) {
            state.withLock { $0.faults[place] = error }
        }

        /// Takes a location off the network: its cached folders still list,
        /// with the reason beside them (SPEC §16.4, "Offline").
        func setOffline(_ offline: Bool, location: Int64) {
            state.withLock { state in
                if offline { state.offline.insert(location) } else { state.offline.remove(location) }
            }
        }

        /// Which locations are the insides of vaults, and which of those are
        /// locked. `PreviewCore` passes on what `PreviewSetup` knows.
        func setVaults(_ vaults: Set<Int64>, locked: Set<Int64>) {
            state.withLock { state in
                state.vaults = vaults
                state.locked = locked
                for place in state.reading.keys where locked.contains(place.locationId) {
                    state.reading[place] = nil
                }
            }
        }

        // MARK: All of a server's shares (SPEC §8.11)

        /// Refuses what would make, rename, remove or put something among a
        /// server's shares, as the core does.
        static func refuseShareLevel(_ location: Int64, _ paths: [String], in state: State) throws {
            guard state.shareTops.contains(location),
                let path = paths.first(where: { !$0.contains("/") })
            else { return }
            throw PreviewSetup.error(.unsupported, ShareLevel.code, path: path, message: "only shares are here")
        }

        func isShareTop(_ place: ItemPlace) -> Bool {
            state.withLock { $0.shareTops.contains(place.locationId) && place.path.isEmpty }
        }

        /// What the top of a location on an SMB connection is, as the
        /// connection now stands: its shares, one share's own files, or a
        /// server that will not say what it has.
        func setTop(of location: Int64, smb: SmbSettings) {
            state.withLock { state in
                let top = ItemPlace(locationId: location, path: "")
                state.faults[top] = nil
                let all = smbMode(settings: smb) == .allShares
                let held = state.shareTops.contains(location)
                if all, smb.host == PreviewSetup.unlistedHost {
                    state.faults[top] = PreviewSetup.sharesNotListed
                    state.shareTops.insert(location)
                    state.files[location] = nil
                } else if all {
                    state.shareTops.insert(location)
                    PreviewSeed.fillShares(&state, location: location)
                } else if held || state.files[location] == nil {
                    state.shareTops.remove(location)
                    PreviewSeed.fillOneShare(&state, location: location)
                }
            }
            send(.folderChanged(locationId: location, path: ""))
        }

        /// The computers of the ssh scenario.
        func seedComputers() {
            state.withLock { state in
                PreviewSeed.fillOneShare(&state, location: 11)
                PreviewSeed.fillOneShare(&state, location: 12)
                PreviewSeed.fillOneShare(&state, location: 33)
                state.remote.formUnion([11, 12, 33])
                state.faults[ItemPlace(locationId: 33, path: "")] = PreviewSetup.error(
                    .unsupported, SshCode.filesAnotherWay)
                state.faults[ItemPlace(locationId: 12, path: "")] = PreviewSetup.error(.auth, SshCode.hostKeyChanged)
            }
        }

        func isVault(_ location: Int64) -> Bool {
            state.withLock { $0.vaults.contains(location) }
        }

        /// Changes a file behind the app's back, as another device would.
        func touch(_ place: ItemPlace, content: Data) {
            state.withLock { state in
                let now = Self.tick(&state)
                guard var node = state.files[place.locationId]?[place.path] else { return }
                node.content = content
                node.size = UInt64(content.count)
                node.modifiedMs = now
                node.version += 1
                state.files[place.locationId]?[place.path] = node
            }
        }

        func node(_ place: ItemPlace) -> Node? {
            state.withLock { $0.files[place.locationId]?[place.path] }
        }

        func names(in folder: ItemPlace) -> [String] {
            state.withLock { Self.children(of: folder, in: $0).map(\.name) }.sorted()
        }

        func send(_ event: Event) {
            hub.onEvent(event: event)
        }

        // MARK: Reading

        func browse(_ request: BrowseRequest) async throws -> BrowsePage {
            let delay = listDelay
            if delay > .zero { try await Task.sleep(for: delay) }
            try await PreviewListWait.once()
            defer { Task { @MainActor in PreviewLate.listed() } }
            return try state.withLock { state in
                let place = ItemPlace(locationId: request.locationId, path: request.path)
                try Self.check(place, in: state)
                state.asked.append(request.mode)
                if request.mode != .cacheOnly {
                    state.unlisted.remove(place)
                } else if state.unlisted.contains(place) {
                    throw FerryError.previewNotFound(place.path)
                }
                let view = Self.resolvedView(place, in: state)
                let sort = request.sort ?? view.sort
                let showHidden = request.showHidden ?? view.showHidden
                let all = Self.children(of: place, in: state)
                let shown = all.filter { showHidden || !$0.hidden }
                let ownHidden = all.count { $0.hidden && $0.isFerryInternal && !showHidden }
                let sorted = Self.sorted(shown, by: sort)
                let start = min(Int(request.offset), sorted.count)
                let end = min(start + Int(max(request.limit, 1)), sorted.count)
                let offline = state.offline.contains(request.locationId)
                return BrowsePage(
                    locationId: request.locationId, path: request.path, items: Array(sorted[start..<end]),
                    total: UInt32(sorted.count), offset: UInt32(start),
                    nextOffset: end < sorted.count ? UInt32(end) : nil,
                    hiddenCount: UInt32(all.count - shown.count), hiddenFerryOwn: UInt32(ownHidden),
                    listedMs: state.clock, fromCache: offline,
                    refreshing: false, refreshError: offline ? .previewUnreachable : nil,
                    view: FolderViewResolved(
                        view: view.view, sort: sort, iconSize: view.iconSize, showHidden: showHidden))
            }
        }

        func stat(_ place: ItemPlace) throws -> FileEntry {
            try state.withLock { state in
                try Self.checkLocked(place.locationId, in: state)
                guard let node = state.files[place.locationId]?[place.path] else {
                    throw FerryError.previewNotFound(place.path)
                }
                return Self.entry(place.path, node, share: Self.isShare(place, in: state))
            }
        }

        func content(_ place: ItemPlace) throws -> Data {
            let (node, name) = try state.withLock { state -> (Node, String) in
                try Self.checkLocked(place.locationId, in: state)
                guard let node = state.files[place.locationId]?[place.path], node.kind == .file else {
                    throw FerryError.previewNotFound(place.path)
                }
                if state.damaged.contains(place) { throw Self.damagedError(place.path) }
                return (node, FileNames.name(of: place.path))
            }
            return node.content ?? PreviewContent.data(named: name)
        }

        func measure(locationId: Int64, paths: [String]) -> SelectionSize {
            state.withLock { state in
                var files: UInt64 = 0
                var folders: UInt64 = 0
                var bytes: UInt64 = 0
                for (path, node) in state.files[locationId] ?? [:]
                where paths.contains(where: { path == $0 || path.hasPrefix($0 + "/") }) {
                    if node.kind == .folder { folders += 1 } else { files += 1 }
                    bytes += node.size ?? 0
                }
                return SelectionSize(files: files, folders: folders, bytes: bytes)
            }
        }

        func search(locationId: Int64, path: String, query: String, includeHidden: Bool) throws -> [BrowseItem] {
            try state.withLock { state in
                try Self.checkLocked(locationId, in: state)
                let needle = query.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
                let prefix = path.isEmpty ? "" : path + "/"
                return (state.files[locationId] ?? [:])
                    .filter { $0.key.hasPrefix(prefix) }
                    .map { path, node in
                        let favourite = state.favourites.contains { $0.locationId == locationId && $0.path == path }
                        return Self.dressed(Self.item(locationId, path, node, favourite: favourite), in: state)
                    }
                    .filter { item in
                        (includeHidden || !item.hidden)
                            && item.name.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
                                .contains(needle)
                    }
                    .sorted { $0.path.localizedStandardCompare($1.path) == .orderedAscending }
            }
        }

        // MARK: Views, favourites, recents

        func folderView(_ place: ItemPlace) -> FolderViewSettings {
            state.withLock {
                $0.views[place]
                    ?? FolderViewSettings(
                        view: nil, sortKey: nil, sortDescending: nil, foldersFirst: nil, iconSize: nil, showHidden: nil)
            }
        }

        func setFolderView(_ place: ItemPlace, _ settings: FolderViewSettings) {
            state.withLock { $0.views[place] = settings }
        }

        func setShowHidden(_ show: Bool, location: Int64) {
            state.withLock { $0.showHidden[location] = show }
        }

        /// Whether a location shows its hidden files.
        func resolvedShowHidden(_ location: Int64) -> Bool {
            state.withLock { $0.showHidden[location] ?? true }
        }

        func favourites() -> [FavouritePlace] {
            state.withLock { $0.favourites }
        }

        func addFavourite(_ place: ItemPlace) throws -> FavouritePlace {
            try state.withLock { state in
                if let already = state.favourites.first(where: {
                    $0.locationId == place.locationId && $0.path == place.path
                }) {
                    return already
                }
                if state.vaults.contains(place.locationId), !place.path.isEmpty {
                    // Only a vault's root can be a favourite (ARCHITECTURE §9.7).
                    throw FerryError.Unsupported(
                        detail: ErrorDetail(
                            code: "browse.vault.not-kept", retryable: false, path: place.path, message: nil))
                }
                let node = state.files[place.locationId]?[place.path]
                state.nextID += 1
                let made = FavouritePlace(
                    id: state.nextID, locationId: place.locationId, path: place.path,
                    isFolder: node.map { $0.kind == .folder } ?? true,
                    name: place.path.isEmpty ? PreviewSeed.name(of: place.locationId) : FileNames.name(of: place.path))
                state.favourites.append(made)
                return made
            }
        }

        func removeFavourite(_ place: ItemPlace) -> Bool {
            state.withLock { state in
                let before = state.favourites.count
                state.favourites.removeAll { $0.locationId == place.locationId && $0.path == place.path }
                return state.favourites.count != before
            }
        }

        func reorderFavourites(_ order: [Int64]) {
            state.withLock { state in
                let byID = Dictionary(uniqueKeysWithValues: state.favourites.map { ($0.id, $0) })
                let named = order.compactMap { byID[$0] }
                state.favourites = named + state.favourites.filter { !order.contains($0.id) }
            }
        }

        func recents(folders: Bool?, limit: UInt32) -> [RecentPlace] {
            state.withLock { state in
                Array(state.recents.filter { folders == nil || $0.isFolder == folders }.prefix(Int(limit)))
            }
        }

        func noteRecent(_ place: ItemPlace, isFolder: Bool) {
            // Places in a vault are never recents (ARCHITECTURE §9.7).
            state.withLock { state in
                guard !state.vaults.contains(place.locationId) else { return }
                let now = Self.tick(&state)
                state.recents.removeAll { $0.locationId == place.locationId && $0.path == place.path }
                state.recents.insert(
                    RecentPlace(locationId: place.locationId, path: place.path, isFolder: isFolder, openedMs: now),
                    at: 0)
            }
        }

        func removeRecent(_ place: ItemPlace) -> Bool {
            state.withLock { state in
                let before = state.recents.count
                state.recents.removeAll { $0.locationId == place.locationId && $0.path == place.path }
                return state.recents.count != before
            }
        }

        func readingPlace(_ place: ItemPlace) -> ReadingPlace {
            state.withLock {
                $0.reading[place]
                    ?? ReadingPlace(
                        layout: $0.readingLayout, page: 0, rightToLeft: false, trimMargins: false, asText: false,
                        pages: 0, lastSeen: 0)
            }
        }

        func setReadingPlace(_ place: ItemPlace, _ reading: ReadingPlace, chosen: Bool) {
            state.withLock { state in
                guard !state.locked.contains(place.locationId) else { return }
                state.reading[place] = reading
                state.underWay.removeAll { $0 == place }
                if !state.vaults.contains(place.locationId) { state.underWay.insert(place, at: 0) }
                if chosen, !state.vaults.contains(place.locationId) { state.readingLayout = reading.layout }
            }
        }

        func readingUnderWay(limit: Int) -> [ReadingUnderWay] {
            state.withLock { state in
                let found = state.underWay.enumerated().compactMap { index, place -> ReadingUnderWay? in
                    guard let read = state.reading[place], read.page > 0 else { return nil }
                    guard max(read.page, read.lastSeen) + 1 < read.pages else { return nil }
                    return ReadingUnderWay(
                        locationId: place.locationId, path: place.path, page: read.page, pages: read.pages,
                        readMs: PreviewData.now - Int64(index) * 3_600_000)
                }
                return Array(found.prefix(limit))
            }
        }

        func removeReadingUnderWay(_ place: ItemPlace) {
            state.withLock { $0.underWay.removeAll { $0 == place } }
        }

        func readingDocuments() -> [ReadingDocument] {
            state.withLock { state in
                state.reading.keys.filter { !state.vaults.contains($0.locationId) }
                    .map { ReadingDocument(locationId: $0.locationId, path: $0.path) }
            }
        }

        func forgetReadingPlace(_ place: ItemPlace) {
            state.withLock { $0.reading[place] = nil }
        }

        /// The core's rule, without the fading.
        func readingPace(_ place: ItemPlace, ms: UInt64, pages: UInt32) -> UInt64? {
            state.withLock { state in
                var pace = state.readingPace[place] ?? (0, 0)
                if pages > 0, (3_000...600_000).contains(ms / UInt64(pages)) {
                    pace = (pace.0 + ms, pace.1 + pages)
                    state.readingPace[place] = pace
                }
                return pace.1 >= 5 ? pace.0 / UInt64(pace.1) : nil
            }
        }

        func readingBookmarks(_ place: ItemPlace) -> [UInt32] {
            state.withLock { $0.bookmarks[place] ?? [] }
        }

        func setReadingBookmark(_ place: ItemPlace, page: UInt32, on: Bool) throws -> [UInt32] {
            try state.withLock { state in
                guard !state.vaults.contains(place.locationId) else {
                    throw FerryError.Unsupported(
                        detail: ErrorDetail(
                            code: "browse.vault.not-kept", retryable: false, path: place.path, message: nil))
                }
                var pages = Set(state.bookmarks[place] ?? [])
                if on { pages.insert(page) } else { pages.remove(page) }
                state.bookmarks[place] = pages.sorted()
                return pages.sorted()
            }
        }

        func clearRecents() {
            state.withLock {
                $0.recents = []
                $0.underWay = []
            }
        }

        // MARK: Changing things at once

        func createFolder(_ place: ItemPlace) throws -> FileEntry {
            try put(place, Node(kind: .folder, size: nil, modifiedMs: 0), replace: false)
        }

        func write(_ place: ItemPlace, content: Data, replace: Bool) throws -> FileEntry {
            try put(
                place, Node(kind: .file, size: UInt64(content.count), modifiedMs: 0, content: content), replace: replace
            )
        }

        private func put(_ place: ItemPlace, _ new: Node, replace: Bool) throws -> FileEntry {
            let entry = try state.withLock { state -> FileEntry in
                try Self.checkLocked(place.locationId, in: state)
                try Self.refuseShareLevel(place.locationId, [place.path], in: state)
                var node = new
                if let old = state.files[place.locationId]?[place.path] {
                    guard replace, old.kind == new.kind else { throw FerryError.previewExists(place.path) }
                    node.version = old.version + 1
                }
                node.modifiedMs = Self.tick(&state)
                state.files[place.locationId, default: [:]][place.path] = node
                return Self.entry(place.path, node)
            }
            send(.folderChanged(locationId: place.locationId, path: FileNames.parent(of: place.path)))
            return entry
        }

        func rename(locationId: Int64, from: String, to: String) throws -> FileEntry {
            let entry = try state.withLock { state -> FileEntry in
                try Self.checkLocked(locationId, in: state)
                try Self.refuseShareLevel(locationId, [from, to], in: state)
                guard var files = state.files[locationId], let node = files[from] else {
                    throw FerryError.previewNotFound(from)
                }
                // A change of case only is a rename, never a clash (SPEC §9.1).
                if files[to] != nil, from.lowercased() != to.lowercased() { throw FerryError.previewExists(to) }
                for (path, child) in files where path == from || path.hasPrefix(from + "/") {
                    files[path] = nil
                    files[to + path.dropFirst(from.count)] = child
                    let (old, new) = (
                        ItemPlace(locationId: locationId, path: path),
                        ItemPlace(locationId: locationId, path: to + path.dropFirst(from.count))
                    )
                    state.reading[new] = state.reading.removeValue(forKey: old)
                    state.bookmarks[new] = state.bookmarks.removeValue(forKey: old)
                    state.favourites = state.favourites.map { pin in
                        guard pin.locationId == locationId, pin.path == path else { return pin }
                        return FavouritePlace(
                            id: pin.id, locationId: locationId, path: new.path, isFolder: pin.isFolder,
                            name: FileNames.name(of: new.path))
                    }
                }
                state.files[locationId] = files
                return Self.entry(to, node)
            }
            send(.folderChanged(locationId: locationId, path: FileNames.parent(of: from)))
            send(.definitionsChanged(what: .favourites))
            return entry
        }

        func nextRegistration() -> UInt64 {
            state.withLock { state in
                state.nextRegistration += 1
                return state.nextRegistration
            }
        }

        // MARK: Helpers over the state

        static func tick(_ state: inout State) -> Int64 {
            state.clock += 1000
            return state.clock
        }

        static func check(_ place: ItemPlace, in state: State) throws {
            try checkLocked(place.locationId, in: state)
            if let fault = state.faults[place] { throw fault }
            let files = state.files[place.locationId]
            // A location the stand-in has no files for is an empty folder
            // at its top: one just added, such as a Drive after sign-in.
            if files == nil, !place.path.isEmpty { throw FerryError.previewNotFound(place.path) }
            if !place.path.isEmpty, files?[place.path]?.kind != .folder {
                throw FerryError.previewNotFound(place.path)
            }
        }

        static func checkLocked(_ location: Int64, in state: State) throws {
            if state.locked.contains(location) {
                throw FerryError.Locked(
                    detail: ErrorDetail(code: "vault.locked", retryable: true, path: nil, message: nil))
            }
        }

        static func children(of folder: ItemPlace, in state: State) -> [BrowseItem] {
            let prefix = folder.path.isEmpty ? "" : folder.path + "/"
            return (state.files[folder.locationId] ?? [:]).compactMap { path, node in
                guard path.hasPrefix(prefix), !path.dropFirst(prefix.count).contains("/") else { return nil }
                let favourite = state.favourites.contains { $0.locationId == folder.locationId && $0.path == path }
                let row = item(folder.locationId, path, node, favourite: favourite)
                return dressed(row, in: state)
            }
        }

        /// A row with what it wears: a mark and what it stands for, damage,
        /// where iCloud has it. Listings and search hits alike (SPEC §17.5).
        static func dressed(_ row: BrowseItem, in state: State) -> BrowseItem {
            let place = ItemPlace(locationId: row.locationId, path: row.path)
            let stands = state.placeholders[place]
            let damaged = state.damaged.contains(place)
            let cloud = state.cloud[place]
            let share = isShare(place, in: state)
            if stands == nil, !damaged, cloud == nil, !share { return row }
            return BrowseItem(
                locationId: row.locationId, path: row.path, name: row.name, kind: row.kind,
                // No size is known for a file cut short.
                size: damaged ? nil : row.size,
                modifiedMs: share ? nil : row.modifiedMs, version: row.version, storeId: row.storeId,
                hidden: row.hidden || (share && row.name.hasSuffix("$")),
                readOnly: row.readOnly, extension: row.extension, mark: stands?.mark, source: stands?.source,
                isFavourite: row.isFavourite, isFerryInternal: row.isFerryInternal, isDamaged: damaged,
                isShare: share, cloud: cloud)
        }

        private static func isShare(_ place: ItemPlace, in state: State) -> Bool {
            state.shareTops.contains(place.locationId) && !place.path.isEmpty && !place.path.contains("/")
        }

        /// What a placeholder row wears and stands for.
        struct Placeholder: Sendable {
            let mark: ItemMark
            let source: ItemPlace?
        }

        /// Makes a row a placeholder for something kept elsewhere, as the
        /// core does for what Don't Sync This left out (SPEC §6.9).
        func setPlaceholder(_ place: ItemPlace, mark: ItemMark = .notOnThisDevice, source: ItemPlace?) {
            state.withLock { $0.placeholders[place] = Placeholder(mark: mark, source: source) }
        }

        // MARK: Damaged files, iCloud, pictures from the store

        /// Makes a file one whose content is cut short, as a vault reports
        /// it (SPEC §10.4): listed, never read.
        func setDamaged(_ place: ItemPlace, _ damaged: Bool = true) {
            state.withLock { state in
                if damaged { state.damaged.insert(place) } else { state.damaged.remove(place) }
            }
        }

        func isDamaged(_ place: ItemPlace) -> Bool {
            state.withLock { $0.damaged.contains(place) }
        }

        static func damagedError(_ path: String) -> FerryError {
            .Corrupt(detail: ErrorDetail(code: "store.corrupt.damaged", retryable: false, path: path, message: nil))
        }

        /// Says where a file's content is, as iCloud would (SPEC §8.2).
        func setCloud(_ place: ItemPlace, _ cloud: CloudState?) {
            state.withLock { $0.cloud[place] = cloud }
            send(.folderChanged(locationId: place.locationId, path: FileNames.parent(of: place.path)))
        }

        func setStoreThumbnails(_ has: Bool, location: Int64) {
            state.withLock { state in
                if has { state.storeThumbnails.insert(location) } else { state.storeThumbnails.remove(location) }
            }
        }

        func hasStoreThumbnails(_ location: Int64) -> Bool {
            state.withLock { $0.storeThumbnails.contains(location) && !$0.vaults.contains(location) }
        }

        private static let notACloudFolder = FerryError.Unsupported(
            detail: ErrorDetail(code: "cloud.not-a-cloud-folder", retryable: false, path: nil, message: nil))

        func cloudStatus(_ place: ItemPlace) throws -> CloudItem? {
            try state.withLock { state in
                guard state.cloud.keys.contains(where: { $0.locationId == place.locationId }) else {
                    throw Self.notACloudFolder
                }
                guard let node = state.files[place.locationId]?[place.path] else { return nil }
                let cloud =
                    state.cloud[place]
                    ?? CloudState(content: .downloaded, uploaded: true, uploading: false, percent: nil, error: nil)
                return CloudItem(
                    name: FileNames.name(of: place.path), isFolder: node.kind == .folder, size: node.size,
                    modifiedMs: node.modifiedMs, content: cloud.content, uploaded: cloud.uploaded,
                    uploading: cloud.uploading, percent: cloud.percent, conflicts: [], error: cloud.error)
            }
        }

        /// Download Now: the content is here at once.
        func cloudDownload(_ place: ItemPlace) throws {
            guard try cloudStatus(place) != nil else { throw FerryError.previewNotFound(place.path) }
            let here = CloudState(content: .downloaded, uploaded: true, uploading: false, percent: nil, error: nil)
            setCloud(place, here)
        }

        func cloudEvict(_ place: ItemPlace) throws {
            guard let now = try cloudStatus(place) else { throw FerryError.previewNotFound(place.path) }
            guard now.uploaded, !now.uploading else {
                throw FerryError.Conflict(
                    detail: ErrorDetail(code: "cloud.not-uploaded", retryable: true, path: place.path, message: nil))
            }
            setCloud(
                place, CloudState(content: .notDownloaded, uploaded: true, uploading: false, percent: nil, error: nil))
        }

        static func item(_ location: Int64, _ path: String, _ node: Node, favourite: Bool = false) -> BrowseItem {
            let name = FileNames.name(of: path)
            return BrowseItem(
                locationId: location, path: path, name: name, kind: node.kind, size: node.size,
                modifiedMs: node.modifiedMs, version: "v\(node.version)", storeId: node.storeId,
                hidden: name.hasPrefix("."),
                readOnly: false, extension: node.kind == .folder ? "" : FileNames.extension(of: name), mark: nil,
                source: nil, isFavourite: favourite,
                // As the core marks them in a folder a sync uses (SPEC §17.5).
                isFerryInternal: path.split(separator: "/").contains(".sync-trash"))
        }

        static func entry(_ path: String, _ node: Node, share: Bool = false) -> FileEntry {
            let name = FileNames.name(of: path)
            let kind: EntryKind =
                switch node.kind {
                case .file: .file
                case .folder: .folder
                case .link: .link
                case .other: .other
                }
            return FileEntry(
                name: name, path: path, kind: kind, size: node.size, modifiedMs: node.modifiedMs,
                version: "v\(node.version)", storeId: node.storeId, hidden: name.hasPrefix("."), readOnly: false,
                share: share)
        }

        static func resolvedView(_ place: ItemPlace, in state: State) -> FolderViewResolved {
            let own = state.views[place]
            return FolderViewResolved(
                view: own?.view ?? .list,
                sort: BrowseSort(
                    key: own?.sortKey ?? .name, descending: own?.sortDescending ?? false,
                    foldersFirst: own?.foldersFirst ?? true),
                iconSize: own?.iconSize ?? .medium,
                showHidden: own?.showHidden ?? state.showHidden[place.locationId] ?? true)
        }

        static func sorted(_ items: [BrowseItem], by sort: BrowseSort) -> [BrowseItem] {
            func byName(_ a: BrowseItem, _ b: BrowseItem) -> Bool {
                a.name.localizedStandardCompare(b.name) == .orderedAscending
            }
            func ascending(_ a: BrowseItem, _ b: BrowseItem) -> Bool {
                switch sort.key {
                case .name: return byName(a, b)
                case .date:
                    let x = a.modifiedMs ?? 0
                    let y = b.modifiedMs ?? 0
                    return x == y ? byName(a, b) : x < y
                case .size:
                    let x = a.size ?? 0
                    let y = b.size ?? 0
                    return x == y ? byName(a, b) : x < y
                case .kind: return a.extension == b.extension ? byName(a, b) : a.extension < b.extension
                }
            }
            return items.sorted { a, b in
                if sort.foldersFirst, (a.kind == .folder) != (b.kind == .folder) { return a.kind == .folder }
                return sort.descending ? ascending(b, a) : ascending(a, b)
            }
        }
    }

    extension FerryError {
        static let previewUnreachable = FerryError.Unreachable(
            detail: ErrorDetail(
                code: "store.unreachable", retryable: true, path: nil, message: "connection timed out after 10 s"))

        static func previewNotFound(_ path: String) -> FerryError {
            .NotFound(detail: ErrorDetail(code: "store.not_found", retryable: false, path: path, message: nil))
        }

        static func previewExists(_ path: String) -> FerryError {
            .Conflict(detail: ErrorDetail(code: "conflict.already_exists", retryable: false, path: path, message: nil))
        }
    }

    /// `-FerryListAfterTouch 0.2`: folders stay at Loading until a finger
    /// comes down, and are there 0.2 seconds later: the moment a tap meets
    /// an arriving listing. Only the first time.
    @MainActor enum PreviewListWait {
        private static var over = false

        static func once() async throws {
            guard !over, let after = LaunchArguments.string("FerryListAfterTouch").flatMap(Double.init) else { return }
            let asked = ProcessInfo.processInfo.systemUptime
            while !over, RowPress.lastBegan < asked { try await Task.sleep(for: .milliseconds(5)) }
            guard !over else { return }
            try await Task.sleep(for: .seconds(after))
            over = true
        }
    }

    /// `-FerryPreviewLate 0.5`: what stands above a folder's files is not
    /// known until the files are listed, a finger comes down after that, and
    /// half a second has passed: so a test sees the folder without it first,
    /// however slow the Mac is.
    @MainActor enum PreviewLate {
        private static let late = LaunchArguments.string("FerryPreviewLate").flatMap(Double.init)
        private static var since: TimeInterval?

        static func listed() {
            if late != nil, since == nil { since = ProcessInfo.processInfo.systemUptime }
        }

        static func wait() async throws {
            guard let late else { return }
            while RowPress.lastBegan <= (since ?? .infinity) { try await Task.sleep(for: .milliseconds(50)) }
            try await Task.sleep(for: .seconds(late))
        }
    }
#endif

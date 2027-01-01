import FerryCore
import Observation
import SwiftUI

/// A folder to show: where it is, and the name of its location for the
/// path bar and the title of its root.
struct FolderRef: Hashable, Sendable, Identifiable {
    var locationId: Int64
    var path: String
    var locationName: String
    /// Reached by opening a placeholder (SPEC §17.3): this is the source's
    /// folder, shown in place of one that is not on this device. The path
    /// bar marks it; Back returns to where the placeholder was.
    var viaPlaceholder = false

    var id: String { "\(locationId):\(path)" }
    var place: ItemPlace { ItemPlace(locationId: locationId, path: path) }
    var isRoot: Bool { path.isEmpty }
    /// Whether an item is directly in this folder.
    func holds(_ item: ItemPlace) -> Bool {
        item.locationId == locationId && !item.path.isEmpty && FileNames.parent(of: item.path) == path
    }
    var title: String { path.isEmpty ? locationName : FileNames.name(of: path) }

    func child(_ name: String) -> FolderRef {
        FolderRef(
            locationId: locationId, path: FileNames.join(path, name), locationName: locationName,
            viaPlaceholder: viaPlaceholder)
    }

    func at(_ path: String) -> FolderRef {
        FolderRef(locationId: locationId, path: path, locationName: locationName, viaPlaceholder: viaPlaceholder)
    }
}

/// Where Browse can go.
enum BrowseRoute: Hashable, Sendable {
    case folder(FolderRef)
    /// Inside a zip, which opens as a read-only folder (SPEC §9.1).
    case archive(ArchiveRef)
    /// A terminal on the location's computer (SPEC §8.12), by its ID in
    /// `TerminalKeeper`.
    case terminal(UUID)
}

struct ArchiveRef: Hashable, Sendable {
    var archive: ItemPlace
    var inner: String
    var title: String
}

/// A file to show in a viewer, with its neighbours to swipe through
/// (SPEC §16.2, "Viewer").
struct ViewerRequest: Identifiable, Equatable {
    let id = UUID()
    var items: [BrowseItem]
    var index: Int
    /// Open text straight into editing.
    var editing = false
    /// Set when the items are entries of a zip: each is unpacked to be
    /// shown, and is read-only (SPEC §9.1).
    var archive: ItemPlace?
}

/// One pane of a window: a whole Ferry, with a way back of its own (SPEC
/// §16.1). Which of the three places it shows, how far it has gone in each,
/// and the file that is open over them.
///
/// A window has one or two (`PaneDeck`). A screen reads its own from the
/// environment:
///
///     @Environment(BrowsePane.self) private var pane
@MainActor
@Observable
final class BrowsePane: Identifiable {
    nonisolated let id: PaneID

    /// The place it shows.
    var place = Place.browse
    /// In Browse: the location or favorite it began at, and what is above.
    var root: FolderRef?
    var path: [BrowseRoute] = []
    /// In Syncs: what is above the list, oldest first.
    var syncPath: [SyncRoute] = []
    /// A screen of a sync that a link, a notification or a test asked for.
    var syncRoute: SyncRoute?
    /// The file that is shown, over the place.
    var viewer: ViewerRequest?
    /// A larger screen over the place: a repository, a form, Transfers.
    var sheet: PaneSheetRequest?
    /// Asks whether a form that is open may go, and what waits for that.
    var askingToLeave: LeaveRequest?
    /// What the open file says of itself: whether it holds unsaved text.
    let chrome = ViewerChrome()
    /// A file to bring into sight and mark, once its folder is on screen.
    var showing: ItemPlace?
    /// What was open here and closed as its vault locked.
    var closedByLock: ClosedByLock?
    /// It wants the foot of the window for itself: its selection's actions,
    /// or a picture alone on the screen.
    var hidesBar = false
    /// A terminal needs the room too. Read from the way here, because the
    /// folder under it says `hidesBar` for itself, and may say it later.
    var isWithoutBar: Bool { if case .terminal? = path.last { true } else { hidesBar } }

    init(id: PaneID = .main) {
        self.id = id
    }

    /// The folder on screen.
    var current: FolderRef? {
        for route in path.reversed() {
            if case .folder(let ref) = route { return ref }
        }
        return root
    }

    /// Whether what is on top is this folder's screen: not one it leads
    /// to, and not a zip opened over it.
    func endsAt(_ ref: FolderRef) -> Bool {
        guard let top = path.last else { return root == ref }
        return top == .folder(ref)
    }

    /// Goes to a folder from anywhere: its location's root, then each
    /// folder down to it, so Back climbs one level at a time.
    func show(_ ref: FolderRef) {
        showing = nil
        root = ref.at("")
        path = FileNames.crumbs(of: ref.path).map { .folder(ref.at($0.path)) }
    }

    func push(_ route: BrowseRoute) {
        path.append(route)
    }

    /// Shows screens of a sync over the list of them.
    func showSyncs(_ routes: [SyncRoute] = []) {
        syncRoute = nil
        syncPath = routes
        place = .syncs
    }

    /// Whether a file or a larger screen lies over the place.
    var isCovered: Bool { viewer != nil || sheet != nil }

    /// Goes on to something else in place of the file that is open. One
    /// with unsaved text asks first, and nothing happens if it stays.
    func leave(_ then: @escaping () -> Void) {
        guard isCovered else { return then() }
        let go = { [weak self] in
            self?.closeSheet()
            self?.viewer = nil
            then()
        }
        if let sheet, sheet.isForm {
            askingToLeave = LeaveRequest(go: go)
        } else if chrome.holdsClose {
            closeSheet()
            chrome.afterClose = go
            chrome.closeRequested = true
        } else {
            go()
        }
    }

    private func closeSheet() {
        let open = sheet
        sheet = nil
        open?.closed()
    }

    /// Back to the first screen of the place it shows.
    func toTop() {
        switch place {
        case .browse:
            root = nil
            path = []
        case .syncs: showSyncs()
        case .recents: break
        }
    }

    /// What it shows, in a word or two: for the row of a pane that waits.
    func title(_ services: BrowseServices) -> String {
        if let viewer { return viewer.items[min(viewer.index, viewer.items.count - 1)].name }
        switch place {
        case .browse:
            if case .terminal(let id)? = path.last, let terminal = services.terminals[id] { return terminal.title }
            return current?.title ?? String(localized: place.title)
        case .syncs, .recents: return String(localized: place.title)
        }
    }

    /// A new pane begins at the folder of the one it was asked for from,
    /// or at the list of places when that one has none.
    func begin(like other: BrowsePane) {
        clear()
        if let folder = other.current { show(folder) }
    }

    /// As it was made: what it had open is over.
    func clear() {
        place = .browse
        root = nil
        path = []
        syncPath = []
        syncRoute = nil
        closeSheet()
        viewer = nil
        showing = nil
        closedByLock = nil
        hidesBar = false
    }
}

/// What every Browse screen shares: the core, thumbnails, the transfer
/// queue, the names of the locations, and what is presented over the app
/// (a viewer, the Transfers sheet).
///
/// Made once by `BrowseHost` and read from the environment:
///
///     @Environment(BrowseServices.self) private var services
@MainActor
@Observable
final class BrowseServices {
    let core: any CoreClient
    let thumbnails: ThumbnailStore
    let transfers: TransfersModel
    /// What the share extension left for the app (SPEC §21.6).
    let shareInbox: ShareInboxModel

    /// The window's panes (SPEC §16.1, "Two panes").
    let deck: PaneDeck
    /// The pane in use. For what a window has once; a screen inside a pane
    /// reads its own from the environment.
    var pane: BrowsePane { deck.inUse }

    private(set) var locations: [LocationRecord] = []
    private(set) var vaults: [VaultStatus] = []
    /// Which vault a location reaches into. Never taken out: a vault that is
    /// removed closes its files too, and its locations are gone by then.
    private(set) var insides: [Int64: Int64] = [:]
    @ObservationIgnored private(set) lazy var vaultUse = VaultUse(core: core)
    /// The terminals of this window, and which locations can have one.
    let terminals: TerminalKeeper
    /// Locations left out of lists of places: a vault's encrypted files, a
    /// folder a sync made a location for (`PlaceVisibility`).
    private(set) var tuckedAway: Set<Int64> = []
    /// Locations whose top is a server's list of shares (SPEC §8.11).
    private(set) var shareTops: Set<Int64> = []
    /// Locations on Google Drive, which has a trash and pages of its own.
    private(set) var drives: Set<Int64> = []
    /// Shows a page in the browser, or in Google's own app where it is
    /// installed. A test puts its own here.
    @ObservationIgnored var openPage: (URL) -> Void = { UIApplication.shared.open($0) }
    /// The locations to list in Browse home and in the destination picker.
    var places: [LocationRecord] { locations.filter { !tuckedAway.contains($0.id) } }
    /// Whether small embellishments are wanted (SPEC §22.6).
    private(set) var embellishments = true

    /// The file the pane in use shows.
    var viewer: ViewerRequest? {
        get { deck.inUse.viewer }
        set { deck.inUse.viewer = newValue }
    }
    var showsTransfers = false
    /// Something that failed with nowhere of its own to say so: shown over
    /// the app, so that no tap ends in nothing.
    var problem: Problem?
    /// One line for a few seconds, once Ferry is in front and unlocked.
    var notice: String? { didSet { noticeSymbol = "lock.fill" } }
    private(set) var noticeSymbol = "lock.fill"
    /// The vault a locked folder asked to have unlocked.
    var unlocking: UnlockRequest?
    /// Where the app was when it was last open, read once at launch, and
    /// whether Browse has gone back there: nothing is remembered before.
    let lastPlace: LastPlace?
    /// Each window its own: the panes it had (SPEC §16.1).
    let lastWindow: WindowMemory?
    private(set) var restored = false
    /// Unsaved text found at launch, to be offered back (SPEC §22.2).
    var keptDraft: EditorDraft?
    private let drafts: any DraftKeeping

    private var follower: Task<Void, Never>?

    init(
        core: any CoreClient, deck: PaneDeck? = nil, drafts: any DraftKeeping = EditorDrafts.disk,
        lastPlace: LastPlace? = Restoration.isOn ? Restoration.load() : nil, lastWindow: WindowMemory? = nil
    ) {
        self.core = core
        let deck = deck ?? PaneDeck()
        self.deck = deck
        terminals = TerminalKeeper(core: core, deck: deck)
        self.drafts = drafts
        self.lastPlace = lastPlace
        self.lastWindow = lastWindow
        thumbnails = ThumbnailStore(core: core)
        transfers = TransfersModel(core: core)
        shareInbox = ShareInboxModel(core: core)
    }

    /// Begins following the core. Safe to call again.
    func start() {
        guard follower == nil else { return }
        transfers.start()
        let events = core.events()
        follower = Task { [weak self] in
            await self?.reloadDefinitions()
            await self?.applyLaunchArguments()
            self?.restoreLastFolder()
            self?.restored = true
            for await event in events {
                await self?.apply(event)
            }
        }
    }

    func reloadDefinitions() async {
        if let found = try? await core.locations() {
            locations = found
            for location in found { if let vault = location.vaultId { insides[location.id] = vault } }
            // Text for a vault that is gone can go nowhere.
            EditorDrafts.memory.forget(in: Set(insides.keys).subtracting(found.map(\.id)))
        }
        if let found = try? await core.vaults() { vaults = found }
        tuckedAway = await PlaceVisibility.tuckedAway(core: core, locations: locations, vaults: vaults)
        shareTops = await ShareLevel.tops(core: core, among: locations)
        if let found = try? await core.connections() {
            drives = DrivePlaces.among(locations, connections: found)
            terminals.learn(locations, found)
        }
        embellishments = await core.browseSetting(key: "appearance.embellishments") != "false"
    }

    /// At once, and not when the lists have been read again: a row that says
    /// "unlocked" for that long leads nowhere.
    private func sayLocked(_ vault: Int64) {
        vaults = vaults.map { $0.vault.id == vault ? $0.locked : $0 }
    }

    private func apply(_ event: Event) async {
        switch event {
        case .definitionsChanged:
            await reloadDefinitions()
        case .vaultUnlocked(let vault):
            vaultUse.forget(vault)
            for pane in [deck.main, deck.second] { pane.closedByLock = nil }
            await reloadDefinitions()
        case .missed:
            await reloadDefinitions()
            // The word of a lock may have been among what was missed.
            for vault in vaults where !vault.unlocked { closeWhatIsIn(vault: vault.vault.id, because: .stopped) }
        case .vaultLocked(let vault, let reason):
            sayLocked(vault)
            closeWhatIsIn(vault: vault, because: reason)
            // Nothing of a locked vault's files stays in memory (SPEC §10.5)
            // but text that was not saved, which would be lost.
            thumbnails.forgetAll()
            await reloadDefinitions()
        case .settingChanged(let key)
        where key == "appearance.embellishments" || key == PlaceVisibility.showAllKey
            || key == SetupSession.vaultStorageKey || key == SettingKey.vaultLockAfterSecs.name:
            await reloadDefinitions()
        default:
            break
        }
    }

    /// `-FerryBrowse 1:Photos` opens a folder at launch (`-FerryIcons YES`:
    /// as icons; `-FerryPanes YES`: with a second pane), `-FerryView
    /// 1:Photos/Fog.png` a file (`-FerryEdit YES`: in the editor),
    /// `-FerryTransfers YES` the Transfers sheet. For screenshots and the
    /// interface tests; a person never sets them.
    private func applyLaunchArguments() async {
        func place(_ key: String) -> ItemPlace? {
            guard let text = LaunchArguments.string(key), let colon = text.firstIndex(of: ":"),
                let location = Int64(text[..<colon])
            else { return nil }
            return ItemPlace(locationId: location, path: String(text[text.index(after: colon)...]))
        }
        if let folder = place("FerryBrowse") {
            // `-FerryIcons YES`, or `-FerryShow tree|slideshow`.
            var shown: ViewKind? = LaunchArguments.bool("FerryIcons") ? .icons : nil
            switch LaunchArguments.string("FerryShow") {
            case "tree": shown = .tree
            case "slideshow": shown = .slideshow
            default: break
            }
            if let shown {
                try? await core.setFolderView(
                    locationId: folder.locationId, path: folder.path,
                    settings: FolderViewSettings(
                        view: shown, sortKey: nil, sortDescending: nil, foldersFirst: nil, iconSize: nil,
                        showHidden: nil))
            }
            pane.show(ref(folder))
            if LaunchArguments.bool("FerryPanes") {
                deck.openOther()
                deck.use(.main)
            }
        }
        if let file = place("FerryView"),
            let page = try? await core.browse(
                request: BrowseRequest(
                    locationId: file.locationId, path: FileNames.parent(of: file.path), sort: nil, showHidden: nil,
                    mode: .cacheThenRefresh, offset: 0, limit: 500)),
            let item = page.items.first(where: { $0.path == file.path })
        {
            open(item, among: page.items, editing: LaunchArguments.bool("FerryEdit"))
        }
        if LaunchArguments.bool("FerryTransfers") { showsTransfers = true }
    }

    /// Tells the share extension which places it may offer.
    func publishSharePlaces(appLock: Bool) async {
        let favourites = (try? await core.favourites()) ?? []
        shareInbox.publish(
            places: places, favourites: favourites, names: locationName, appLock: appLock, shareTops: shareTops)
    }

    /// A file was asked for in its folder and is not there.
    func sayNotThere(_ name: String) {
        notice = String(localized: "“\(name)” is no longer in this folder.")
        noticeSymbol = "questionmark.folder"
    }

    func location(_ id: Int64) -> LocationRecord? {
        locations.first { $0.id == id }
    }

    func locationName(_ id: Int64) -> String {
        guard let location = location(id) else { return "" }
        // A place that is listed has its own name, a repository inside
        // another place too.
        return tuckedAway.contains(id) ? PlaceVisibility.name(of: location, among: locations) : location.name
    }

    /// Whether a place is where a server's shares are listed: nothing can
    /// be put there (SPEC §8.11).
    func isShareLevel(_ place: ItemPlace) -> Bool {
        place.path.isEmpty && shareTops.contains(place.locationId)
    }

    /// Google's page for an item that has no content to read, or `nil`
    /// for everything Ferry opens itself.
    func drivePage(of item: BrowseItem) -> URL? {
        drives.contains(item.locationId) ? DrivePlaces.page(of: item) : nil
    }

    /// The chosen rows that Copy, Move, Share and Compress act on: not a
    /// Google document or a Drive shortcut, which has nothing to carry.
    func withContent(_ items: [BrowseItem]) -> [BrowseItem] {
        items.filter { drivePage(of: $0) == nil }
    }

    func isVault(_ id: Int64) -> Bool {
        location(id)?.kind == .vault
    }

    func vault(inside locationId: Int64) -> VaultStatus? {
        vaults.first { $0.vault.locationId == locationId }
    }

    func ref(_ place: ItemPlace) -> FolderRef {
        FolderRef(locationId: place.locationId, path: place.path, locationName: locationName(place.locationId))
    }

    /// Where a place is, in words: "NAS › Documents › Lease.pdf".
    func describe(locationId: Int64, path: String) -> String {
        ([locationName(locationId)] + path.split(separator: "/").map(String.init)).joined(separator: " › ")
    }

    // MARK: Opening things

    /// Opens a file in its viewer, with the other files of the list to
    /// swipe through.
    /// - Parameter pane: where it is shown; the pane in use when not said.
    func open(_ item: BrowseItem, among siblings: [BrowseItem], editing: Bool = false, in pane: BrowsePane? = nil) {
        // What Google shows on a page of its own opens there (SPEC §8.5).
        if let page = drivePage(of: item) {
            openPage(page)
            Task { try? await core.noteRecent(locationId: item.locationId, path: item.path, isFolder: false) }
            return
        }
        let pane = pane ?? deck.inUse
        let files = siblings.filter { $0.kind != .folder && drivePage(of: $0) == nil && ViewerRegistry.pages($0) }
        if let index = files.firstIndex(where: { $0.path == item.path && $0.locationId == item.locationId }) {
            pane.viewer = ViewerRequest(items: files, index: index, editing: editing)
        } else {
            pane.viewer = ViewerRequest(items: [item], index: 0, editing: editing)
        }
        Task { try? await core.noteRecent(locationId: item.locationId, path: item.path, isFolder: false) }
    }

    // MARK: Where the user was (Restoration)

    /// Whether a folder may be remembered across launches: not one inside
    /// a vault, and not one in a place that lists of places leave out.
    func mayRemember(_ ref: FolderRef) -> Bool {
        guard let location = location(ref.locationId) else { return false }
        return location.kind != .vault && location.vaultId == nil && !ref.viaPlaceholder
    }

    /// At launch: back to the folder Browse was showing, if it is still a
    /// place and nothing else has already said where to start.
    func restoreLastFolder() {
        guard let window = lastWindow else { return restore(lastPlace, in: pane) }
        for kept in window.panes { restore(kept.last, in: deck[kept.id]) }
    }

    private func restore(_ last: LastPlace?, in pane: BrowsePane) {
        guard pane.root == nil, let last, let id = last.locationId, let path = last.path,
            places.contains(where: { $0.id == id })
        else { return }
        let ref = ref(ItemPlace(locationId: id, path: path))
        if mayRemember(ref) { pane.show(ref) }
    }

    /// The window as it is now: each pane's place, and in Browse its
    /// folder, where that may be remembered.
    var memory: WindowMemory {
        WindowMemory(
            panes: deck.order.map { id in
                let folder = deck[id].current
                return WindowMemory.Pane(
                    id: id,
                    last: Restoration.record(
                        place: deck[id].place, folder: folder.map { ($0.locationId, $0.path) },
                        keepsFolder: folder.map(mayRemember) ?? false))
            }, active: deck.active)
    }

    // MARK: Unsaved text from last time (SPEC §22.2)

    /// At launch: the newest draft whose location still exists is offered.
    /// One whose location is gone can never be saved back and is removed.
    func offerKeptDraft() {
        // With no locations known there is nothing to judge a draft by: a
        // list that failed to load must never cost anyone their text.
        guard viewer == nil, keptDraft == nil, !locations.isEmpty else { return }
        var offered: EditorDraft?
        for draft in drafts.all() {
            if location(draft.locationId) == nil {
                // Its location was removed: the text can go nowhere.
                drafts.remove(locationId: draft.locationId, path: draft.path)
            } else if offered == nil {
                offered = draft
            }
        }
        keptDraft = offered
    }

    /// Opens the file a draft is of, in the editor, which offers the text.
    func openKeptDraft(_ draft: EditorDraft) async {
        keptDraft = nil
        do {
            let entry = try await core.stat(locationId: draft.locationId, path: draft.path)
            let item = LiveBrowse.item(entry, locationId: draft.locationId)
            open(item, among: [item], editing: false)
        } catch {
            // The file is gone or cannot be reached now: the draft stays,
            // and is offered again next time.
        }
    }

    func discardKeptDraft(_ draft: EditorDraft) {
        keptDraft = nil
        drafts.remove(locationId: draft.locationId, path: draft.path)
    }

    /// Opens the file a placeholder stands for, from where it really is
    /// (SPEC §17.3): the user is never told to go and find it.
    func openSource(of item: BrowseItem, in pane: BrowsePane? = nil) async throws {
        guard let source = item.source else { return }
        let entry = try await core.stat(locationId: source.locationId, path: source.path)
        let real = LiveBrowse.item(entry, locationId: source.locationId)
        open(real, among: [real], in: pane)
    }

    /// Shows files inside a zip, without extracting the zip.
    func open(entry: ArchiveEntry, among entries: [ArchiveEntry], of archive: ItemPlace, in pane: BrowsePane) {
        func item(_ entry: ArchiveEntry) -> BrowseItem {
            BrowseItem(
                locationId: archive.locationId, path: entry.path, name: entry.name, kind: .file, size: entry.size,
                modifiedMs: entry.modifiedMs, version: nil, storeId: nil, hidden: false, readOnly: true,
                extension: FileNames.extension(of: entry.name), mark: nil, source: nil)
        }
        let files = entries.filter { !$0.isFolder }.map(item)
        let paged = files.filter { ViewerRegistry.pages($0) }
        if let index = paged.firstIndex(where: { $0.path == entry.path }) {
            pane.viewer = ViewerRequest(items: paged, index: index, archive: archive)
        } else {
            pane.viewer = ViewerRequest(items: [item(entry)], index: 0, archive: archive)
        }
    }
}

/// Puts `BrowseServices` in the environment and presents what sits above
/// the whole app: the viewer, the Transfers sheet, a name clash that needs
/// an answer, and the unlock sheet. Applied once, at the root.
struct BrowseHost: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(PaneDeck.self) private var deck
    @State private var holder = Holder()
    /// The system keeps this for each window (`WindowMemory`).
    @SceneStorage("window.panes") private var kept = ""

    @MainActor
    final class Holder {
        var services: BrowseServices?

        func services(for core: any CoreClient, deck: PaneDeck, kept: String) -> BrowseServices {
            if let services { return services }
            let window =
                Restoration.isOn && !Restoration.startsFresh
                ? WindowMemory(text: kept) ?? Restoration.loadWindow() : nil
            let made = BrowseServices(core: core, deck: deck, lastWindow: window)
            services = made
            return made
        }
    }

    func body(content: Content) -> some View {
        let services = holder.services(for: model.core, deck: deck, kept: kept)
        Presenter(services: services, running: model.coreState == .running) { content }
            .environment(services)
            .task {
                if Restoration.startsFresh { kept = "" }
                // The panes there were, each in its place.
                if let window = services.lastWindow {
                    deck.restore(order: window.panes.map(\.id), active: window.active)
                    for kept in window.panes {
                        if let place = Place(rawValue: kept.last.place) { deck[kept.id].place = place }
                    }
                }
                // `-FerryPlace recents`: start in another place, for screenshots.
                if let wanted = LaunchArguments.string("FerryPlace").flatMap(Place.init(rawValue:)) {
                    deck.inUse.place = wanted
                } else if services.lastWindow == nil,
                    let place = services.lastPlace.flatMap({ Place(rawValue: $0.place) })
                {
                    // Back to the place the app was left in.
                    deck.inUse.place = place
                }
            }
            // Where the user is now is where the window opens next time.
            .onChange(of: services.memory) { _, memory in remember(memory, services) }
            // A long press on the app's icon (QuickActions).
            .onChange(of: QuickActionInbox.shared.pending, initial: true) { _, action in
                guard let action else { return }
                QuickActionInbox.shared.pending = nil
                model.showsSettings = false
                let pane = deck.inUse
                pane.leave {
                    pane.place = action.place
                    if action == .transfers { services.showsTransfers = true }
                }
            }
    }

    /// Nothing is remembered until Browse has gone back to where it was:
    /// the app's first moments would otherwise overwrite that with "Browse,
    /// nowhere".
    private func remember(_ memory: WindowMemory, _ services: BrowseServices) {
        guard services.restored, Restoration.isOn else { return }
        kept = memory.text
        Restoration.save(memory)
        if let used = memory.panes.first(where: { $0.id == memory.active }) { Restoration.save(used.last) }
    }

    private struct Presenter<Content: View>: View {
        @Environment(SetupSession.self) private var setup: SetupSession?
        @Environment(\.scenePhase) private var scenePhase
        @Bindable var services: BrowseServices
        let running: Bool
        @ViewBuilder var content: Content

        /// The app is in front of its user and unlocked: only then is
        /// unsaved text from last time spoken of, since saying so names
        /// the file (SPEC §14.3).
        private var settled: Bool {
            running && services.restored && scenePhase == .active && setup?.appLock.isLocked != true
        }

        var body: some View {
            content
                .onChange(of: setup?.appLock.isLocked) { _, locked in if locked == true { services.closeAllVaults() } }
                .task(id: running) {
                    if running { services.start() }
                }
                .task(id: settled) {
                    if settled, LaunchArguments.keepsAcrossLaunches(.drafts) { services.offerKeptDraft() }
                }
                // What was shared to Ferry is filed when the app is in front
                // of its user and unlocked, and at no other time: filing
                // names files and places.
                .task(id: settled) {
                    guard settled else { return }
                    await services.shareInbox.collect(locations: services.locations)
                    await services.publishSharePlaces(appLock: setup?.appLock.isEnabled == true)
                }
                .onChange(of: setup?.appLock.isEnabled) { _, enabled in
                    guard services.restored else { return }
                    Task { await services.publishSharePlaces(appLock: enabled == true) }
                }
                .overlay(alignment: .bottom) {
                    if settled, let notice = services.notice {
                        ShareNotice(text: notice, symbol: services.noticeSymbol) { services.notice = nil }
                    } else if let notice = services.shareInbox.notice {
                        ShareNotice(text: notice) { services.shareInbox.notice = nil }
                    }
                }
                .sheet(
                    item: Binding(
                        get: { settled && services.viewer == nil ? services.shareInbox.current : nil },
                        set: { if $0 == nil { services.shareInbox.later() } })
                ) { parcel in
                    ShareInboxSheet(parcel: parcel)
                        .environment(services)
                }
                .paneSheet("transfers", isPresented: $services.showsTransfers) {
                    TransfersView()
                        .environment(services)
                }
                .sheet(item: $services.unlocking) { request in
                    VaultGateSheet(location: request.location)
                        .environment(services)
                }
                .modifier(ClashAsker(transfers: services.transfers, covered: services.showsTransfers))
                .modifier(MobileDataAsker(transfers: services.transfers, covered: services.showsTransfers))
                .problemAlert($services.problem)
                // A tap in the hand when a job ends (SPEC §22.6): felt, not
                // shown, and silent when the system's haptics are off.
                .sensoryFeedback(.success, trigger: services.transfers.finishedWell)
                .sensoryFeedback(.error, trigger: services.transfers.finishedBadly)
                .alert(
                    Text("Unsaved changes to “\(services.keptDraft?.name ?? "")”"),
                    isPresented: Binding(
                        get: { services.keptDraft != nil && services.viewer == nil },
                        set: { if !$0 { services.keptDraft = nil } }),
                    presenting: services.keptDraft
                ) { draft in
                    Button("Open") { Task { await services.openKeptDraft(draft) } }
                    Button("Discard", role: .destructive) { services.discardKeptDraft(draft) }
                    Button("Later", role: .cancel) { services.keptDraft = nil }
                } message: { draft in
                    Text(
                        "Ferry kept what you had typed in \(services.describe(locationId: draft.locationId, path: draft.path)) when it was last closed. Open the file to get it back."
                    )
                }
        }
    }
}

/// A locked vault's inside that a screen wants unlocked.
struct UnlockRequest: Identifiable, Equatable {
    var location: LocationRecord
    var id: Int64 { location.id }
}

#if DEBUG
    extension View {
        /// Everything a Browse screen needs to run in a preview: a started
        /// model over `PreviewCore`, and the services.
        func browsePreview(_ core: PreviewCore = PreviewCore()) -> some View {
            BrowsePreviewHost(core: core) { self }
        }
    }
#endif

#if DEBUG
    private struct BrowsePreviewHost<Content: View>: View {
        @State private var model: AppModel
        @State private var deck = PaneDeck()
        private let content: Content

        init(core: PreviewCore, @ViewBuilder content: () -> Content) {
            _model = State(initialValue: AppModel(core: core))
            self.content = content()
        }

        var body: some View {
            content
                .modifier(BrowseHost())
                .environment(model)
                .environment(deck)
                .task { await model.start() }
        }
    }
#endif

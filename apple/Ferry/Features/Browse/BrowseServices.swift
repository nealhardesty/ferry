import FerryCore
import Observation
import SwiftUI

/// A folder to show: where it is, and the name of its location for the
/// path bar and the title of its root.
struct FolderRef: Hashable, Sendable, Identifiable {
    var locationId: Int64
    var path: String
    var locationName: String

    var id: String { "\(locationId):\(path)" }
    var place: ItemPlace { ItemPlace(locationId: locationId, path: path) }
    var isRoot: Bool { path.isEmpty }
    var title: String { path.isEmpty ? locationName : FileNames.name(of: path) }

    func child(_ name: String) -> FolderRef {
        FolderRef(locationId: locationId, path: FileNames.join(path, name), locationName: locationName)
    }

    func at(_ path: String) -> FolderRef {
        FolderRef(locationId: locationId, path: path, locationName: locationName)
    }
}

/// Where Browse can go.
enum BrowseRoute: Hashable, Sendable {
    case folder(FolderRef)
    /// Inside a zip, which opens as a read-only folder (SPEC §9.1).
    case archive(ArchiveRef)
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

/// Where one pane of Browse is: its root place and the folders above it.
@MainActor
@Observable
final class BrowsePane {
    var root: FolderRef?
    var path: [BrowseRoute] = []

    /// The folder on screen.
    var current: FolderRef? {
        for route in path.reversed() {
            if case .folder(let ref) = route { return ref }
        }
        return root
    }

    /// Goes to a folder from anywhere: its location's root, then each
    /// folder down to it, so Back climbs one level at a time.
    func show(_ ref: FolderRef) {
        root = ref.at("")
        path = FileNames.crumbs(of: ref.path).map { .folder(ref.at($0.path)) }
    }

    func push(_ route: BrowseRoute) {
        path.append(route)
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

    /// The first pane, and on iPad an optional second (SPEC §17.4, "Two panes").
    let pane = BrowsePane()
    var secondPane: BrowsePane?

    private(set) var locations: [LocationRecord] = []
    private(set) var vaults: [VaultStatus] = []
    /// Locations left out of lists of places: a vault's encrypted files, a
    /// folder a sync made a location for (`PlaceVisibility`).
    private(set) var tuckedAway: Set<Int64> = []
    /// The locations to list in Browse home and in the destination picker.
    var places: [LocationRecord] { locations.filter { !tuckedAway.contains($0.id) } }
    /// Whether small embellishments are wanted (SPEC §22.6).
    private(set) var embellishments = true

    var viewer: ViewerRequest?
    var showsTransfers = false
    /// The vault a locked folder asked to have unlocked.
    var unlocking: UnlockRequest?

    private var follower: Task<Void, Never>?

    init(core: any CoreClient) {
        self.core = core
        thumbnails = ThumbnailStore(core: core)
        transfers = TransfersModel(core: core)
    }

    /// Begins following the core. Safe to call again.
    func start() {
        guard follower == nil else { return }
        transfers.start()
        let events = core.events()
        follower = Task { [weak self] in
            await self?.reloadDefinitions()
            await self?.applyLaunchArguments()
            for await event in events {
                await self?.apply(event)
            }
        }
    }

    func reloadDefinitions() async {
        if let found = try? await core.locations() { locations = found }
        if let found = try? await core.vaults() { vaults = found }
        tuckedAway = await PlaceVisibility.tuckedAway(core: core, locations: locations, vaults: vaults)
        embellishments = await core.browseSetting(key: "appearance.embellishments") != "false"
    }

    private func apply(_ event: Event) async {
        switch event {
        case .folderChanged(let location, let path):
            // Heard here too, for the folders no screen is showing.
            StaleFolders.note(ItemPlace(locationId: location, path: path))
        case .syncRunFinished:
            // A run writes where it needs to and names no folder.
            StaleFolders.noteAll()
        case .definitionsChanged, .vaultUnlocked, .missed:
            await reloadDefinitions()
        case .vaultLocked:
            // Nothing of a locked vault's files stays in memory (SPEC §10.5).
            thumbnails.forgetAll()
            await reloadDefinitions()
        case .settingChanged(let key)
        where key == "appearance.embellishments" || key == PlaceVisibility.showAllKey
            || key == SetupSession.vaultStorageKey:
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
            if LaunchArguments.bool("FerryIcons") {
                try? await core.setFolderView(
                    locationId: folder.locationId, path: folder.path,
                    settings: FolderViewSettings(
                        view: .icons, sortKey: nil, sortDescending: nil, foldersFirst: nil, iconSize: nil,
                        showHidden: nil))
            }
            pane.show(ref(folder))
            if LaunchArguments.bool("FerryPanes") {
                let second = BrowsePane()
                second.show(ref(ItemPlace(locationId: 2, path: "")))
                secondPane = second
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

    func location(_ id: Int64) -> LocationRecord? {
        locations.first { $0.id == id }
    }

    func locationName(_ id: Int64) -> String {
        location(id).map { PlaceVisibility.name(of: $0, among: locations) } ?? ""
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
    func open(_ item: BrowseItem, among siblings: [BrowseItem], editing: Bool = false) {
        let files = siblings.filter { $0.kind != .folder && ViewerRegistry.pages($0) }
        if let index = files.firstIndex(where: { $0.path == item.path && $0.locationId == item.locationId }) {
            viewer = ViewerRequest(items: files, index: index, editing: editing)
        } else {
            viewer = ViewerRequest(items: [item], index: 0, editing: editing)
        }
        Task { try? await core.noteRecent(locationId: item.locationId, path: item.path, isFolder: false) }
    }

    /// Shows files inside a zip, without extracting the zip.
    func open(entry: ArchiveEntry, among entries: [ArchiveEntry], in archive: ItemPlace) {
        func item(_ entry: ArchiveEntry) -> BrowseItem {
            BrowseItem(
                locationId: archive.locationId, path: entry.path, name: entry.name, kind: .file, size: entry.size,
                modifiedMs: entry.modifiedMs, version: nil, storeId: nil, hidden: false, readOnly: true,
                extension: FileNames.extension(of: entry.name), mark: nil, source: nil)
        }
        let files = entries.filter { !$0.isFolder }.map(item)
        let paged = files.filter { ViewerRegistry.pages($0) }
        if let index = paged.firstIndex(where: { $0.path == entry.path }) {
            viewer = ViewerRequest(items: paged, index: index, archive: archive)
        } else {
            viewer = ViewerRequest(items: [item(entry)], index: 0, archive: archive)
        }
    }
}

/// Puts `BrowseServices` in the environment and presents what sits above
/// the whole app: the viewer, the Transfers sheet, a name clash that needs
/// an answer, and the unlock sheet. Applied once, at the root.
struct BrowseHost: ViewModifier {
    @Environment(AppModel.self) private var model
    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var services: BrowseServices?

        func services(for core: any CoreClient) -> BrowseServices {
            if let services { return services }
            let made = BrowseServices(core: core)
            services = made
            return made
        }
    }

    func body(content: Content) -> some View {
        let services = holder.services(for: model.core)
        Presenter(services: services, running: model.coreState == .running) { content }
            .environment(services)
            .task {
                // `-FerryPlace recents`: start in another place, for screenshots.
                if let wanted = LaunchArguments.string("FerryPlace").flatMap(Place.init(rawValue:)) {
                    model.place = wanted
                }
            }
    }

    private struct Presenter<Content: View>: View {
        @Bindable var services: BrowseServices
        let running: Bool
        @ViewBuilder var content: Content

        var body: some View {
            content
                .task(id: running) {
                    if running { services.start() }
                }
                .fullScreenCover(item: $services.viewer) { request in
                    ViewerScreen(request: request)
                        .environment(services)
                }
                .sheet(isPresented: $services.showsTransfers) {
                    TransfersView()
                        .environment(services)
                }
                .sheet(item: $services.unlocking) { request in
                    VaultGateSheet(location: request.location)
                        .environment(services)
                }
                .modifier(ClashAsker(transfers: services.transfers, covered: services.showsTransfers))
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
        private let content: Content

        init(core: PreviewCore, @ViewBuilder content: () -> Content) {
            _model = State(initialValue: AppModel(core: core))
            self.content = content()
        }

        var body: some View {
            content
                .modifier(BrowseHost())
                .environment(model)
                .task { await model.start() }
        }
    }
#endif

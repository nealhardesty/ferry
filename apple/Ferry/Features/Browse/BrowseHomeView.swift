import FerryCore
import Observation
import SwiftUI

/// What Browse home lists: favourites in the order the user set, every
/// location, and the folders visited lately (SPEC §16.2).
@MainActor
@Observable
final class BrowseHomeModel {
    private let core: any CoreClient
    private(set) var favourites: [FavouritePlace] = []
    private(set) var recentFolders: [RecentPlace] = []
    private(set) var connections: [Int64: ConnectionRecord] = [:]
    private(set) var loaded = false
    private(set) var failure: FerryError?

    private var follower: Task<Void, Never>?

    init(core: any CoreClient) {
        self.core = core
    }

    func appear() async {
        if follower == nil {
            let events = core.events()
            follower = Task { [weak self] in
                for await event in events {
                    switch event {
                    case .definitionsChanged, .connectionStateChanged, .missed, .vaultLocked, .vaultUnlocked:
                        await self?.load()
                    default:
                        break
                    }
                }
            }
        }
        await load()
    }

    func load() async {
        do {
            favourites = try await core.favourites()
            recentFolders = try await core.recents(folders: true, limit: 6)
            let found = (try? await core.connections()) ?? []
            connections = Dictionary(found.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            failure = nil
        } catch let error as FerryError {
            failure = error
        } catch {
            failure = .unexpected(error)
        }
        loaded = true
    }

    func moveFavourites(from source: IndexSet, to destination: Int) async {
        favourites.move(fromOffsets: source, toOffset: destination)
        try? await core.reorderFavourites(order: favourites.map(\.id))
        await load()
    }

    func removeFavourite(_ favourite: FavouritePlace) async {
        _ = try? await core.removeFavourite(locationId: favourite.locationId, path: favourite.path)
        await load()
    }

    /// Whether the location's connection is known not to be answering.
    func isUnreachable(_ location: LocationRecord) -> Bool {
        guard let id = location.connectionId, let connection = connections[id] else { return false }
        return connection.state == .unreachable || connection.state == .needsSignIn
    }
}

/// Which sidebar Browse home is, when it is one (SPEC §16.1).
enum SidebarKind: Sendable {
    /// Browse's own, beside the panes, under a tab bar.
    case browse
    /// The iPad's: Syncs and Recents above Browse's places, and what is
    /// chosen fills the window.
    case everything
}

/// Browse home (SPEC §16.2): Favourites, Locations with their state, and
/// recent folders. On iPad it is the app's sidebar, under Syncs and
/// Recents.
struct BrowseHomeView: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.browseSetup) private var setup
    /// For the device's circumstances: whether Tailscale is connected.
    @Environment(AppModel.self) private var app: AppModel?
    /// The pane a tapped place opens in.
    let pane: BrowsePane
    /// In a sidebar the current place is marked.
    var sidebar: SidebarKind?

    private var marksCurrent: Bool { sidebar != nil }
    private var holdsEverything: Bool { sidebar == .everything }
    /// Whether Browse is what the window shows: always, under a tab bar.
    private var browsing: Bool { !holdsEverything || pane.place == .browse }

    @Environment(GitSession.self) private var git: GitSession?
    @State private var holder = Holder()
    /// A favorite that was opened and is gone.
    @State private var missing: FavouritePlace?

    @MainActor
    final class Holder {
        var model: BrowseHomeModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        List {
            WholePlacesCard()
            if !holdsEverything { favourites(model) }
            Section("Locations") {
                ForEach(services.places, id: \.id) { location in
                    let vault = services.vault(inside: location.id)
                    // A favourite inside it is the one marked, when there is one.
                    let current =
                        marksCurrent && browsing && pane.root?.locationId == location.id
                        && !model.favourites.contains(where: isCurrent)
                    Button {
                        show(FolderRef(locationId: location.id, path: "", locationName: location.name))
                        // Locked while it is what the right side shows, its
                        // screen is not made anew and asks nothing itself.
                        if current, let vault, !vault.unlocked {
                            services.unlocking = UnlockRequest(location: location)
                        }
                    } label: {
                        PlaceRow(
                            title: location.name, subtitle: subtitle(location, vault, model),
                            symbol: git?.repository(inLocation: location.id) == nil
                                ? PlaceSymbol.name(for: location, vault: vault) : "arrow.triangle.branch",
                            tint: location.kind == .vault ? .indigo : .accentColor,
                            warning: model.isUnreachable(location),
                            current: current, chevron: !holdsEverything)
                    }
                    .buttonStyle(.row)
                    .sidebarSelection(current, in: sidebar)
                    .accessibilityIdentifier("home.location.\(location.name)")
                    .dropDestination(for: DroppedThing.self) { things, _ in
                        return drop(things, onto: ItemPlace(locationId: location.id, path: ""))
                    }
                    .locationActions(
                        location, vaultId: vault?.vault.id,
                        extra: extraActions(location, vault))
                }
                if let add = setup.addConnection {
                    Button(action: add) {
                        Label("Add Location", systemImage: "plus")
                    }
                    .sidebarSelection(false, in: sidebar)
                    .accessibilityIdentifier("home.add-connection")
                }
                if let newVault = setup.newVault {
                    Button(action: newVault) {
                        Label("New Vault", systemImage: "lock.shield")
                    }
                    .sidebarSelection(false, in: sidebar)
                    .accessibilityIdentifier("home.new-vault")
                }
            }
            if holdsEverything {
                favourites(model)
                SidebarPlaces()
            }
            if !model.recentFolders.isEmpty {
                Section("Recent Folders") {
                    ForEach(model.recentFolders, id: \.self) { recent in
                        Button {
                            show(services.ref(ItemPlace(locationId: recent.locationId, path: recent.path)))
                        } label: {
                            PlaceRow(
                                title: recent.path.isEmpty
                                    ? services.locationName(recent.locationId) : FileNames.name(of: recent.path),
                                subtitle: services.describe(
                                    locationId: recent.locationId, path: FileNames.parent(of: recent.path)),
                                symbol: "clock", tint: .secondary, chevron: !holdsEverything)
                        }
                        .buttonStyle(.plain)
                        .sidebarSelection(false, in: sidebar)
                        .accessibilityIdentifier("home.recent.\(FileNames.name(of: recent.path))")
                        .dropDestination(for: DroppedThing.self) { things, _ in
                            return drop(things, onto: ItemPlace(locationId: recent.locationId, path: recent.path))
                        }
                    }
                }
            }
        }
        .modifier(HomeListStyle(sidebar: sidebar))
        .overlay {
            // In the iPad's sidebar the list is never empty: Syncs and
            // Recents are in it, and so is Add Connection.
            if services.places.isEmpty, model.loaded, !holdsEverything {
                ContentUnavailableView {
                    Label("No locations yet", systemImage: "externaldrive.badge.plus")
                } description: {
                    Text("Servers, accounts and folders on this device will be listed here.")
                } actions: {
                    if let add = setup.addConnection {
                        Button(action: add) {
                            Label("Add Location", systemImage: "plus")
                        }
                        .buttonStyle(.borderedProminent)
                    }
                }
                .accessibilityIdentifier("browse.empty")
            }
        }
        .refreshable {
            await services.reloadDefinitions()
            await model.load()
        }
        .task { await model.appear() }
        .alert(
            "That is no longer there", isPresented: Binding(get: { missing != nil }, set: { if !$0 { missing = nil } }),
            presenting: missing
        ) { favourite in
            Button("Remove from Favorites") { Task { await model.removeFavourite(favourite) } }
            Button("Cancel", role: .cancel) {}
        } message: { favourite in
            Text(verbatim: services.describe(locationId: favourite.locationId, path: favourite.path))
        }
        .accessibilityIdentifier("browse.home")
    }

    /// The favorites. First on an iPhone; in the iPad's sidebar under the
    /// locations, which head it (SPEC §16.1), and there also when there
    /// are none: a heading that is missing looks like a fault.
    @ViewBuilder
    private func favourites(_ model: BrowseHomeModel) -> some View {
        if !model.favourites.isEmpty || (holdsEverything && model.loaded) {
            Section("Favorites") {
                if model.favourites.isEmpty {
                    Text("Long-press a folder or file, then choose Add to Favorites.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("home.favourites.none")
                }
                ForEach(model.favourites, id: \.id) { favourite in
                    Button {
                        open(favourite)
                    } label: {
                        PlaceRow(
                            title: favourite.name, subtitle: services.locationName(favourite.locationId),
                            symbol: favourite.isFolder
                                ? "star.fill" : FileKind(extension: FileNames.extension(of: favourite.name)).symbol,
                            tint: .yellow, current: isCurrent(favourite), chevron: !holdsEverything)
                    }
                    .showsInFolder(
                        favourite.isFolder ? nil : ItemPlace(locationId: favourite.locationId, path: favourite.path),
                        in: pane, services
                    )
                    .sidebarSelection(isCurrent(favourite), in: sidebar)
                    .accessibilityIdentifier("home.favourite.\(favourite.name)")
                    .swipeActions {
                        Button(role: .destructive) {
                            Task { await model.removeFavourite(favourite) }
                        } label: {
                            Label("Remove", systemImage: "star.slash")
                        }
                    }
                    .dropDestination(for: DroppedThing.self) { things, _ in
                        guard favourite.isFolder else { return false }
                        return drop(things, onto: ItemPlace(locationId: favourite.locationId, path: favourite.path))
                    }
                }
                .onMove { source, destination in
                    Task { await model.moveFavourites(from: source, to: destination) }
                }
            }
        }
    }

    private func make() -> BrowseHomeModel {
        let model = BrowseHomeModel(core: services.core)
        holder.model = model
        return model
    }

    /// Shows a folder in the pane, and in the iPad's sidebar makes Browse
    /// what the window shows.
    private func show(_ ref: FolderRef) {
        guard holdsEverything else { return pane.show(ref) }
        pane.leave {
            pane.show(ref)
            pane.place = .browse
        }
    }

    /// Whether a favourite is the very folder the pane began at.
    private func isCurrent(_ favourite: FavouritePlace) -> Bool {
        marksCurrent && browsing && favourite.isFolder && pane.root?.locationId == favourite.locationId
            && pane.root?.path == favourite.path && !favourite.path.isEmpty
    }

    private func open(_ favourite: FavouritePlace) {
        let place = ItemPlace(locationId: favourite.locationId, path: favourite.path)
        if favourite.isFolder {
            show(services.ref(place))
        } else {
            Task {
                do {
                    try await services.open(place, in: pane)
                } catch {
                    let error = FerryError.from(error)
                    if error.kind() == .notFound {
                        missing = favourite
                    } else {
                        services.problem = Problem(
                            error, title: "Could not open “\(favourite.name)”", in: place.locationId,
                            retry: { open(favourite) })
                    }
                }
            }
        }
    }

    /// What a row's menu has besides a location's own actions: Lock for a
    /// vault that is open, and the repository's screen for a repository.
    private func extraActions(_ location: LocationRecord, _ vault: VaultStatus?) -> AnyView? {
        if let vault, vault.unlocked {
            return AnyView(
                Button {
                    Task {
                        do {
                            _ = try await services.core.lockVault(id: vault.vault.id)
                        } catch {
                            services.problem = Problem(
                                FerryError.from(error), title: "Could not lock the vault", in: nil)
                        }
                    }
                } label: {
                    Label("Lock", systemImage: "lock")
                })
        }
        if let git, let repository = git.repository(inLocation: location.id) {
            return AnyView(
                Button {
                    git.open(repository.id)
                } label: {
                    Label("Open Repository", systemImage: "arrow.triangle.branch")
                }
                .accessibilityIdentifier("home.menu.repository"))
        }
        if services.terminals.hasTerminal(location.id) {
            return AnyView(OpenTerminalButton(keeper: services.terminals, location: location, pane: pane))
        }
        return nil
    }

    private func subtitle(_ location: LocationRecord, _ vault: VaultStatus?, _ model: BrowseHomeModel) -> String {
        switch location.kind {
        case .device:
            if let repository = git?.repository(inLocation: location.id) {
                return repository.needsAttention
                    ? "\(repository.branch) · \(GitWords.standing(repository))" : repository.branch
            }
            if let caption = location.deviceCaption { return caption }
            return location.isInICloud ? String(localized: "iCloud Drive") : String(localized: "On this device")
        case .iCloud: return String(localized: "iCloud Drive")
        case .vault:
            return vault?.unlocked == true ? String(localized: "Vault, unlocked") : String(localized: "Vault, locked")
        case .remote:
            let connection = location.connectionId.flatMap { model.connections[$0] }
            let name = connection?.name ?? ""
            // A tailnet connection is marked, and "Tailscale is off" is
            // said in place of "not answering" when that is why (SPEC §8.8).
            let up = Tailnet.isUp(app?.environment)
            let use = connection.map { TailnetUse($0.settings) } ?? .none
            if use == .only, up == false { return String(localized: "\(name) · Tailscale is off") }
            if connection?.needsFingerprint == true { return String(localized: "\(name) · Check its fingerprint") }
            if connection?.state == .needsSignIn { return String(localized: "\(name) · Needs sign-in") }
            if model.isUnreachable(location) { return String(localized: "\(name) · Can't reach it") }
            return use.mark(up: up).map { "\(name) · \($0)" } ?? name
        }
    }

    private func drop(_ things: [DroppedThing], onto destination: ItemPlace) -> Bool {
        if services.isShareLevel(destination) {
            services.problem = Problem(
                ShareLevel.refusal, title: "Could not put it in “\(services.locationName(destination.locationId))”",
                in: destination.locationId)
            return false
        }
        let plans = DropPlan.plan(for: things, onto: destination)
        guard !plans.isEmpty else { return false }
        let core = services.core
        Task {
            for plan in plans {
                switch plan {
                case .nothing: break
                case .transfer(let location, let paths, let move):
                    if move {
                        _ = try? await core.queueMove(from: location, paths: paths, to: destination, clash: .ask)
                    } else {
                        _ = try? await core.queueCopy(from: location, paths: paths, to: destination, clash: .ask)
                    }
                case .importing(let urls):
                    _ = try? await core.importFiles(urls, to: destination)
                }
            }
        }
        return true
    }
}

/// One place in Browse home.
struct PlaceRow: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    let title: String
    var subtitle = ""
    let symbol: String
    var tint: Color = .accentColor
    /// The place is known not to be answering. Said in words too.
    var warning = false
    var current = false
    /// The arrow that says a row leads somewhere. Not in the iPad's
    /// sidebar, where what is chosen shows beside it.
    var chevron = true

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.title3)
                // As large as its column takes: the words grow on beside it.
                .dynamicTypeSize(...DynamicTypeSize.xxLarge)
                .foregroundStyle(tint)
                .frame(width: 32)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: title)
                    .foregroundStyle(.primary)
                    .fontWeight(current ? .semibold : .regular)
                if !subtitle.isEmpty {
                    Text(verbatim: subtitle)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                }
            }
            Spacer(minLength: 8)
            if warning {
                Image(systemName: "wifi.exclamationmark")
                    .foregroundStyle(.orange)
                    .accessibilityHidden(true)
            }
            if chevron {
                Image(systemName: "chevron.forward")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The list as its place wants it: grouped cards on iPhone and in Browse's
/// own sidebar, the system's sidebar look for the iPad's.
private struct HomeListStyle: ViewModifier {
    let sidebar: SidebarKind?

    func body(content: Content) -> some View {
        if sidebar == .everything {
            content.listStyle(.sidebar)
        } else {
            content.listStyle(.insetGrouped)
        }
    }
}

extension View {
    /// Marks a sidebar's row as the one whose content the window shows:
    /// a tinted ground, and "selected" for VoiceOver. The row's title is
    /// heavier too, so the mark is not colour alone (SPEC §22.7).
    @ViewBuilder
    func sidebarSelection(_ selected: Bool, in sidebar: SidebarKind?) -> some View {
        if sidebar == .everything {
            listRowBackground(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(selected ? AnyShapeStyle(.tint.opacity(0.18)) : AnyShapeStyle(.clear))
                    .padding(.horizontal, 6)
            )
            .accessibilityAddTraits(selected ? .isSelected : [])
        } else {
            self
        }
    }
}

/// What the setup screens supply to Browse home: the way to add a
/// connection (SPEC §16.2, "Add Connection"). Browse shows the button only
/// when there is somewhere for it to go.
///
///     .environment(\.browseSetup, BrowseSetup(addConnection: { model.showsAddConnection = true }))
struct BrowseSetup {
    var addConnection: (@MainActor () -> Void)?
    /// New Vault (SPEC §10.7): an encrypted folder is a place like any
    /// other, so it is made from the list of places.
    var newVault: (@MainActor () -> Void)?
}

extension EnvironmentValues {
    @Entry var browseSetup = BrowseSetup()
}

#if DEBUG
    #Preview("Browse home") {
        NavigationStack {
            BrowseHomeView(pane: BrowsePane()).navigationTitle("Browse")
        }
        .browsePreview()
    }
#endif

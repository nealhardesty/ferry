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

/// Browse home (SPEC §16.2): Favourites, Locations with their state, and
/// recent folders. On iPad it is the sidebar of Browse.
struct BrowseHomeView: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.browseSetup) private var setup
    /// For the device's circumstances: whether Tailscale is connected.
    @Environment(AppModel.self) private var app: AppModel?
    /// The pane a tapped place opens in.
    let pane: BrowsePane
    /// In a sidebar the current place is marked.
    var marksCurrent = false

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: BrowseHomeModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        List {
            if !model.favourites.isEmpty {
                Section("Favourites") {
                    ForEach(model.favourites, id: \.id) { favourite in
                        Button {
                            open(favourite)
                        } label: {
                            PlaceRow(
                                title: favourite.name, subtitle: services.locationName(favourite.locationId),
                                symbol: favourite.isFolder
                                    ? "star.fill" : FileKind(extension: FileNames.extension(of: favourite.name)).symbol,
                                tint: .yellow)
                        }
                        .buttonStyle(.plain)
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
            Section("Locations") {
                ForEach(services.places, id: \.id) { location in
                    let vault = services.vault(inside: location.id)
                    Button {
                        pane.show(FolderRef(locationId: location.id, path: "", locationName: location.name))
                    } label: {
                        PlaceRow(
                            title: location.name, subtitle: subtitle(location, vault, model),
                            symbol: PlaceSymbol.name(for: location, vault: vault),
                            tint: location.kind == .vault ? .indigo : .accentColor,
                            warning: model.isUnreachable(location),
                            current: marksCurrent && pane.root?.locationId == location.id)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("home.location.\(location.name)")
                    .dropDestination(for: DroppedThing.self) { things, _ in
                        return drop(things, onto: ItemPlace(locationId: location.id, path: ""))
                    }
                    .contextMenu {
                        if let vault, vault.unlocked {
                            Button {
                                Task { _ = try? await services.core.lockVault(id: vault.vault.id) }
                            } label: {
                                Label("Lock", systemImage: "lock")
                            }
                        }
                    }
                }
                if let add = setup.addConnection {
                    Button(action: add) {
                        Label("Add Connection", systemImage: "plus")
                    }
                    .accessibilityIdentifier("home.add-connection")
                }
                if let newVault = setup.newVault {
                    Button(action: newVault) {
                        Label("New Vault", systemImage: "lock.shield")
                    }
                    .accessibilityIdentifier("home.new-vault")
                }
            }
            if !model.recentFolders.isEmpty {
                Section("Recent Folders") {
                    ForEach(model.recentFolders, id: \.self) { recent in
                        Button {
                            pane.show(services.ref(ItemPlace(locationId: recent.locationId, path: recent.path)))
                        } label: {
                            PlaceRow(
                                title: recent.path.isEmpty
                                    ? services.locationName(recent.locationId) : FileNames.name(of: recent.path),
                                subtitle: services.describe(
                                    locationId: recent.locationId, path: FileNames.parent(of: recent.path)),
                                symbol: "clock", tint: .secondary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("home.recent.\(FileNames.name(of: recent.path))")
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .overlay {
            if services.places.isEmpty, model.loaded {
                ContentUnavailableView {
                    Label("No locations yet", systemImage: "externaldrive.badge.plus")
                } description: {
                    Text("Servers, cloud drives and folders on this device will be listed here.")
                } actions: {
                    if let add = setup.addConnection {
                        Button(action: add) {
                            Label("Add Connection", systemImage: "plus")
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
        .accessibilityIdentifier("browse.home")
    }

    private func make() -> BrowseHomeModel {
        let model = BrowseHomeModel(core: services.core)
        holder.model = model
        return model
    }

    private func open(_ favourite: FavouritePlace) {
        let place = ItemPlace(locationId: favourite.locationId, path: favourite.path)
        if favourite.isFolder {
            pane.show(services.ref(place))
        } else {
            Task {
                guard let entry = try? await services.core.stat(locationId: place.locationId, path: place.path) else {
                    return
                }
                let item = LiveBrowse.item(entry, locationId: place.locationId)
                services.open(item, among: [item])
            }
        }
    }

    private func subtitle(_ location: LocationRecord, _ vault: VaultStatus?, _ model: BrowseHomeModel) -> String {
        switch location.kind {
        case .device:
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
            if model.isUnreachable(location) { return String(localized: "\(name) · Not answering") }
            return use.mark(up: up).map { "\(name) · \($0)" } ?? name
        }
    }

    private func drop(_ things: [DroppedThing], onto destination: ItemPlace) -> Bool {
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

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.title3)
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
            Image(systemName: "chevron.forward")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(.tertiary)
                .accessibilityHidden(true)
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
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

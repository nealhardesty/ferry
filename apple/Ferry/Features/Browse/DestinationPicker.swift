import FerryCore
import SwiftUI

/// A copy or a move that needs somewhere to go.
struct DestinationRequest: Identifiable {
    let id = UUID()
    var locationId: Int64
    var paths: [String]
    var move: Bool
    /// Something from outside is being saved (shared to Ferry), not
    /// copied from a folder: the words say so.
    var incoming = false
    /// A folder for the backups is being chosen (SPEC §13): not inside a
    /// vault, which is locked most of the time.
    var keepsBackups = false

    var title: LocalizedStringKey {
        keepsBackups ? "Back Up To" : incoming ? "Save To" : move ? "Move To" : "Copy To"
    }
    var action: LocalizedStringKey {
        keepsBackups ? "Back Up Here" : incoming ? "Save Here" : move ? "Move Here" : "Copy Here"
    }

    /// Whether a location is listed.
    func lists(_ location: LocationRecord) -> Bool {
        !keepsBackups || (location.kind != .vault && !location.waitsToBePicked)
    }

    /// The same for a folder that is a favorite or was open lately.
    func lists(_ locationId: Int64, in locations: [LocationRecord]) -> Bool {
        !keepsBackups || locations.contains { $0.id == locationId && lists($0) }
    }

    /// Whether a folder can take the selection: not the folder it is
    /// already in (for a move), and never a folder inside itself.
    func allows(_ destination: ItemPlace) -> Bool {
        guard destination.locationId == locationId else { return true }
        return !paths.contains { path in
            destination.path == path || destination.path.hasPrefix(path + "/")
                || (move && FileNames.parent(of: path) == destination.path)
        }
    }
}

/// The folder picker for Copy and Move (SPEC §17.1): favourites first,
/// then every location, then down through folders.
struct DestinationPicker: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.dismiss) private var dismiss
    let request: DestinationRequest
    let choose: (ItemPlace) -> Void

    @State private var path: [FolderRef] = []
    @State private var favourites: [FavouritePlace] = []
    @State private var recents: [RecentPlace] = []
    @State private var started = false

    /// Where the picker opens: the folder the things are in, with its
    /// location and the folders above it behind Back. Most moves go
    /// somewhere near. Something from outside starts at the list.
    static func start(for request: DestinationRequest, name: String) -> [FolderRef] {
        guard !request.incoming, let first = request.paths.first else { return [] }
        let here = FileNames.parent(of: first)
        let top = FolderRef(locationId: request.locationId, path: "", locationName: name)
        return [top] + FileNames.crumbs(of: here).map { top.at($0.path) }
    }

    var body: some View {
        NavigationStack(path: $path) {
            List {
                let folders = favourites.filter(\.isFolder)
                if !folders.isEmpty {
                    Section("Favorites") {
                        ForEach(folders, id: \.id) { favourite in
                            NavigationLink(
                                value: services.ref(ItemPlace(locationId: favourite.locationId, path: favourite.path))
                            ) {
                                Label {
                                    VStack(alignment: .leading) {
                                        Text(verbatim: favourite.name)
                                        Text(verbatim: services.locationName(favourite.locationId))
                                            .font(.footnote)
                                            .foregroundStyle(.secondary)
                                    }
                                } icon: {
                                    Image(systemName: "star.fill").foregroundStyle(.yellow)
                                }
                            }
                        }
                    }
                }
                if !recents.isEmpty {
                    Section("Recent Folders") {
                        ForEach(recents, id: \.path) { recent in
                            NavigationLink(
                                value: services.ref(ItemPlace(locationId: recent.locationId, path: recent.path))
                            ) {
                                Label {
                                    VStack(alignment: .leading) {
                                        Text(verbatim: FileNames.name(of: recent.path))
                                        Text(verbatim: services.locationName(recent.locationId))
                                            .font(.footnote)
                                            .foregroundStyle(.secondary)
                                    }
                                } icon: {
                                    Image(systemName: "clock")
                                }
                            }
                        }
                    }
                }
                Section("Locations") {
                    ForEach(services.places.filter(request.lists), id: \.id) { location in
                        NavigationLink(value: FolderRef(locationId: location.id, path: "", locationName: location.name))
                        {
                            Label {
                                Text(verbatim: location.name)
                            } icon: {
                                Image(
                                    systemName: PlaceSymbol.name(
                                        for: location, vault: services.vault(inside: location.id)))
                            }
                        }
                        .accessibilityIdentifier("destination.location.\(location.name)")
                    }
                }
            }
            .navigationTitle(request.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
            .navigationDestination(for: FolderRef.self) { ref in
                DestinationFolder(ref: ref, request: request, toLocations: { path = [] }) { place in
                    choose(place)
                    dismiss()
                }
            }
        }
        .task {
            if !started {
                started = true
                path = Self.start(for: request, name: services.locationName(request.locationId))
            }
            let places = services.locations
            favourites = ((try? await services.core.favourites()) ?? [])
                .filter { request.lists($0.locationId, in: places) }
            recents = ((try? await services.core.recents(folders: true, limit: 5)) ?? [])
                .filter { !$0.path.isEmpty && request.lists($0.locationId, in: places) }
        }
        .accessibilityIdentifier("destination.picker")
    }
}

/// One folder inside the picker: its sub-folders, a New Folder button, and
/// the button that chooses it.
private struct DestinationFolder: View {
    @Environment(BrowseServices.self) private var services
    let ref: FolderRef
    let request: DestinationRequest
    /// Back to the list of locations in one tap: the picker opens some
    /// folders down, and another location is as likely a destination.
    let toLocations: () -> Void
    let choose: (ItemPlace) -> Void

    @State private var holder = Holder()
    @State private var naming: NameRequest?

    @MainActor
    final class Holder {
        var model: FolderModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        // Only shares are at the top of a server: one is opened, and
        // nothing can be put beside them (SPEC §8.11).
        let onlyShares = model.isShareLevel || services.isShareLevel(ref.place)
        Group {
            switch model.phase {
            case .loading:
                LoadingState()
            case .locked:
                LockedVaultState(ref: ref)
            case .failed(let error):
                ErrorState(title: "Could not open “\(ref.title)”", error: error, locationId: ref.locationId) {
                    Task { await model.load(.refresh) }
                }
            case .loaded:
                List {
                    ForEach(model.items, id: \.path) { item in
                        if item.kind == .folder {
                            NavigationLink(value: ref.child(item.name)) {
                                Label {
                                    Text(verbatim: item.name)
                                } icon: {
                                    Image(systemName: FileKind(item).symbol)
                                }
                            }
                            .accessibilityIdentifier("destination.folder.\(item.name)")
                        } else {
                            // Files are shown, dimmed, so the folder is recognisable.
                            Label {
                                Text(verbatim: item.name)
                            } icon: {
                                Image(systemName: FileKind(item).symbol)
                            }
                            .foregroundStyle(.tertiary)
                        }
                    }
                }
                .overlay {
                    if model.items.isEmpty, onlyShares {
                        ContentUnavailableView(
                            "No Shares", systemImage: FileKind.share.symbol,
                            description: Text("This server has no share that this account can open."))
                    } else if model.items.isEmpty {
                        ContentUnavailableView("Empty Folder", systemImage: "folder")
                    }
                }
            }
        }
        .navigationTitle(Text(verbatim: ref.title))
        // Why the button is grey, beside the button.
        .safeAreaInset(edge: .bottom) {
            if onlyShares, model.phase == .loaded { OpenAShareHint() }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    toLocations()
                } label: {
                    Label("Locations", systemImage: "list.bullet")
                }
                .accessibilityIdentifier("destination.locations")
            }
            if !onlyShares {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        naming = NameRequest(purpose: .newFolder)
                    } label: {
                        Label("New Folder", systemImage: "folder.badge.plus")
                    }
                    .disabled(model.phase != .loaded)
                    .accessibilityIdentifier("destination.new-folder")
                }
            }
            ToolbarItem(placement: .bottomBar) {
                Button {
                    choose(ref.place)
                } label: {
                    Text(request.action)
                        .font(.headline)
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .disabled(model.phase != .loaded || onlyShares || !request.allows(ref.place))
                .accessibilityIdentifier("destination.choose")
            }
        }
        .sheet(item: $naming) { naming in
            NameSheet(request: naming, taken: model.names) { name in
                await model.newFolder(named: name)
            }
        }
        .task { await model.appear() }
        .onDisappear { model.disappear() }
    }

    private func make() -> FolderModel {
        let model = FolderModel(ref: ref, core: services.core)
        holder.model = model
        return model
    }
}

/// Why nothing can be chosen where a server's shares are listed.
struct OpenAShareHint: View {
    var body: some View {
        Text("Open a share to choose a folder.")
            .font(.footnote)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 8)
            .accessibilityIdentifier("shares.open-one")
    }
}

/// The symbol of a place, by what it is.
enum PlaceSymbol {
    static func name(for location: LocationRecord, vault: VaultStatus?) -> String {
        switch location.kind {
        case .device: location.deviceSymbol
        case .iCloud: "icloud"
        case .remote: "server.rack"
        case .vault: vault?.unlocked == true ? "lock.open.fill" : "lock.fill"
        }
    }
}

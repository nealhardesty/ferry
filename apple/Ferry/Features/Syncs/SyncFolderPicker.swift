import FerryCore
import SwiftUI

/// What a folder is being picked for.
enum SyncSideRole: Hashable, Sendable {
    /// The folder a sync starts from.
    case hub
    /// A folder a sync goes to.
    case target
}

/// The folder picker of New Sync: every place, unlocked vaults included,
/// then down through folders to the one to use. A folder below a place's
/// top, a vault's too, becomes the side through `SyncPlaces.location`.
///
/// For a target it leads with the three plain choices of SPEC §19.6, each
/// with its consequence in one line. Only what is true in this build is
/// said: nothing here promises a sync while Ferry is closed.
struct SyncFolderPicker: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let role: SyncSideRole
    /// Locations that cannot be chosen: the other side of the same sync.
    var taken: Set<Int64> = []
    /// A name for a private folder, from the sync being made.
    var suggestedName = ""
    let choose: (LocationRecord) -> Void

    @State private var path: [PickerFolder] = []
    @State private var unlocking: Unlocking?
    @State private var picksFolder = false
    @State private var showsWhy = false
    @State private var problem: Problem?
    @State private var working = false

    var body: some View {
        NavigationStack(path: $path) {
            List {
                section("On this device", syncs.places.filter { $0.kind == .device })
                section("Vaults", syncs.places.filter { $0.kind == .vault })
                section("Servers and Accounts", syncs.places.filter { $0.kind == .remote || $0.kind == .iCloud })
                if role == .target { deviceChoices }
            }
            .navigationTitle(role == .hub ? "Sync What?" : "Sync Where To?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("syncpicker.cancel")
                }
            }
            .navigationDestination(for: PickerFolder.self) { folder in
                PickerFolderView(folder: folder, role: role, deeper: { $0 }) { location in
                    choose(location)
                    dismiss()
                }
            }
            .overlay {
                if working { ProgressView().controlSize(.large) }
            }
        }
        .task { await syncs.reloadPlaces() }
        .sheet(item: $unlocking) { unlocking in
            VaultGateSheet(location: unlocking.location)
        }
        .sheet(isPresented: $showsWhy) { WhyFoldersView() }
        .fileImporter(isPresented: $picksFolder, allowedContentTypes: [.folder]) { result in
            guard case .success(let url) = result, let setup else { return }
            act { try await setup.addPickedFolder(url) }
        }
        .problemAlert($problem)
        .accessibilityIdentifier("syncpicker")
    }

    /// The three choices of SPEC §19.6.
    private var deviceChoices: some View {
        Section {
            Button {
                act {
                    try await SyncPlaces.privateLocation(named: suggestedName, among: syncs.locations, core: model.core)
                }
            } label: {
                choice(
                    "Hidden from Other Apps",
                    "Only Ferry can see these files. They are NOT in the Files app.",
                    symbol: "eye.slash")
            }
            .accessibilityIdentifier("syncpicker.private")
            if setup != nil {
                Button {
                    picksFolder = true
                } label: {
                    choice(
                        "A Folder from Files…",
                        "A folder in iCloud Drive or in another app. Ferry asks the system for it once.",
                        symbol: "folder.badge.questionmark")
                }
                .accessibilityIdentifier("syncpicker.other")
            }
        } header: {
            Text("New on this device")
        } footer: {
            Button("Why these choices?") { showsWhy = true }
                .font(.footnote)
                .accessibilityIdentifier("syncpicker.why")
        }
    }

    private func choice(_ title: LocalizedStringResource, _ detail: LocalizedStringResource, symbol: String)
        -> some View
    {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).foregroundStyle(.primary)
                Text(detail).font(.footnote).foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: symbol)
        }
    }

    @ViewBuilder
    private func section(_ title: LocalizedStringResource, _ locations: [LocationRecord]) -> some View {
        if !locations.isEmpty {
            Section {
                ForEach(locations, id: \.id) { location in
                    row(location)
                }
            } header: {
                Text(title)
            }
        }
    }

    @ViewBuilder
    private func row(_ location: LocationRecord) -> some View {
        let vault = syncs.vault(inside: location.id)
        if let vault, !vault.unlocked {
            Button {
                unlocking = Unlocking(location: location)
            } label: {
                label(location, detail: "Locked. Tap to unlock it, then choose it.", symbol: "lock.fill")
            }
            .accessibilityIdentifier("syncpicker.locked.\(location.name)")
        } else if vault != nil {
            // The whole vault, or a folder inside it: one level down, as
            // for any other place.
            NavigationLink(value: PickerFolder(location: location, path: "")) {
                label(location, detail: vaultDetail(location), symbol: "lock.open.fill")
            }
            .accessibilityIdentifier("syncpicker.location.\(location.name)")
        } else {
            NavigationLink(value: PickerFolder(location: location, path: "")) {
                label(location, detail: detail(for: location), symbol: symbol(for: location))
            }
            .accessibilityIdentifier("syncpicker.location.\(location.name)")
        }
    }

    private func label(_ location: LocationRecord, detail: LocalizedStringResource?, symbol: String) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: location.name).foregroundStyle(.primary)
                if let detail {
                    Text(detail).font(.footnote).foregroundStyle(.secondary)
                }
            }
        } icon: {
            Image(systemName: symbol)
        }
    }

    private func vaultDetail(_ location: LocationRecord) -> LocalizedStringResource {
        if taken.contains(location.id) { return "Already in this sync." }
        return "A vault. Files are encrypted as they arrive."
    }

    private func symbol(for location: LocationRecord) -> String {
        switch location.kind {
        case .device: location.deviceSymbol
        case .iCloud: "icloud"
        case .remote: "server.rack"
        case .vault: "lock.shield"
        }
    }

    private func detail(for location: LocationRecord) -> LocalizedStringResource? {
        if syncs.vaults.contains(where: { $0.vault.storageLocationId == location.id }) {
            return "These are a vault's encrypted files."
        }
        guard role == .target, location.kind == .device else { return nil }
        // Ferry's own iCloud folder is the exception among folders outside
        // Ferry's storage: it can be reached at any time (SPEC §19.6).
        if ICloudNames.isOwnContainer(path: location.path) {
            return "Ferry's folder in iCloud Drive. Syncs in the background, and reaches your other devices."
        }
        if PlaceWhere.of(location) == .hidden { return "Hidden from other apps. Not in the Files app." }
        return location.hasBookmark
            ? "A folder from Files. Syncs while Ferry is open." : "In Ferry. Visible in the Files app."
    }

    private func act(_ work: @escaping () async throws -> LocationRecord) {
        working = true
        Task {
            defer { working = false }
            do {
                let location = try await work()
                await syncs.reloadPlaces()
                choose(location)
                dismiss()
            } catch {
                problem = Problem(FerryError.from(error))
            }
        }
    }
}

struct Unlocking: Identifiable {
    let location: LocationRecord
    var id: Int64 { location.id }
}

/// A folder inside the picker.
struct PickerFolder: Hashable, Sendable {
    var location: LocationRecord
    var path: String

    var title: String { path.isEmpty ? location.name : FileNames.name(of: path) }
}

/// One folder of the picker: its sub-folders, New Folder, and the button
/// that uses it.
struct PickerFolderView<Route: Hashable>: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(AppModel.self) private var model
    let folder: PickerFolder
    let role: SyncSideRole
    /// What a folder inside this one is, as a value of the stack this
    /// view is pushed on. The picker's own stack takes the folder itself.
    let deeper: (PickerFolder) -> Route
    let choose: (LocationRecord) -> Void

    @State private var folders: [BrowseItem] = []
    @State private var files = 0
    @State private var loaded = false
    @State private var failure: FerryError?
    @State private var naming = false
    @State private var newName = ""
    @State private var problem: Problem?
    @State private var choosing = false

    /// Only a server's shares are here: a sync's folder is inside one
    /// (SPEC §8.11).
    private var onlyShares: Bool {
        folder.path.isEmpty
            && (syncs.shareTops.contains(folder.location.id) || folders.contains(where: \.isShare))
    }

    var body: some View {
        Group {
            if let failure {
                ErrorState(title: "Could not open “\(folder.title)”", error: failure, locationId: folder.location.id) {
                    Task { await load() }
                }
            } else if !loaded {
                LoadingState()
            } else {
                List {
                    Section {
                        ForEach(folders, id: \.path) { item in
                            NavigationLink(value: deeper(PickerFolder(location: folder.location, path: item.path))) {
                                Label {
                                    Text(verbatim: item.name)
                                } icon: {
                                    Image(systemName: FileKind(item).symbol)
                                }
                            }
                            .accessibilityIdentifier("syncpicker.folder.\(item.name)")
                        }
                    } footer: {
                        Text(summary)
                    }
                }
            }
        }
        .navigationTitle(Text(verbatim: folder.title))
        .toolbar {
            if !onlyShares {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        newName = ""
                        naming = true
                    } label: {
                        Label("New Folder", systemImage: "folder.badge.plus")
                    }
                    .disabled(!loaded)
                    .accessibilityIdentifier("syncpicker.newfolder")
                }
            }
        }
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 0) {
                // Why the button is grey, beside the button.
                if onlyShares, loaded, failure == nil { OpenAShareHint() }
                Button {
                    use()
                } label: {
                    Text(folder.path.isEmpty && !onlyShares ? "Use All of “\(folder.title)”" : "Use “\(folder.title)”")
                        .font(.headline)
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .disabled(!loaded || choosing || onlyShares)
                .accessibilityIdentifier("syncpicker.choose")
            }
            .padding()
            .background(.bar)
        }
        .alert("New Folder", isPresented: $naming) {
            TextField("Name", text: $newName)
                .accessibilityIdentifier("syncpicker.newfolder.name")
            Button("Cancel", role: .cancel) {}
            Button("Create") { create() }
        }
        .problemAlert($problem)
        .task { await load() }
    }

    private var summary: String {
        if onlyShares {
            return folders.isEmpty
                ? String(localized: "This server has no share that this account can open.")
                : SyncFormat.inflected("^[\(folders.count) share](inflect: true) here.")
        }
        if folders.isEmpty && files == 0 { return String(localized: "This folder is empty.") }
        return SyncFormat.inflected("^[\(folders.count) folder](inflect: true), ^[\(files) file](inflect: true) here.")
    }

    private func load() async {
        do {
            let page = try await model.core.browse(
                request: BrowseRequest(
                    locationId: folder.location.id, path: folder.path, sort: nil, showHidden: nil, mode: .refresh,
                    offset: 0, limit: 1000))
            folders = page.items.filter { $0.kind == .folder }
            files = page.items.count - folders.count
            failure = nil
        } catch {
            failure = FerryError.from(error)
        }
        loaded = true
    }

    private func create() {
        let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        Task {
            do {
                _ = try await model.core.createFolder(
                    locationId: folder.location.id, path: FileNames.join(folder.path, name))
                await load()
            } catch {
                problem = Problem(FerryError.from(error))
            }
        }
    }

    private func use() {
        choosing = true
        Task {
            defer { choosing = false }
            do {
                let location = try await SyncPlaces.location(
                    for: folder.path, in: folder.location, role: role, core: model.core)
                await syncs.reloadPlaces()
                choose(location)
            } catch {
                problem = Problem(FerryError.from(error))
            }
        }
    }
}

/// The one-screen explanation behind "Why?" (SPEC §19.6).
struct WhyFoldersView: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                reason(
                    "In Ferry", "iphone",
                    "Ferry's folder. You see it in the Files app under \(SetupSession.ownFolderName), and other apps can open what is in it. Ferry can always read and write it."
                )
                reason(
                    "Hidden from Other Apps", "eye.slash",
                    "A folder only Ferry can see. It is not in the Files app, and no other app can open what is in it. Use it for files from a vault, or anything other apps should not find."
                )
                reason(
                    "Another folder", "folder.badge.questionmark",
                    "A folder in iCloud Drive or inside another app, which you choose once. iOS can take that permission back, and gives no promise that it lasts, so Ferry checks it each time it opens and asks again if it is gone."
                )
                Section {
                    Text(
                        "Deleting Ferry deletes the folders that are in Ferry, mirrors included. A two-way sync is safe either way: the other folder still has everything."
                    )
                    Text(
                        "Only a sync whose folders are all in Ferry, or on a server, can run while Ferry is closed. A sync with a folder from Files runs while Ferry is open."
                    )
                }
                .font(.subheadline)
            }
            .navigationTitle("Where a Sync Can Put Files")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    private func reason(_ title: LocalizedStringResource, _ symbol: String, _ text: LocalizedStringResource)
        -> some View
    {
        Label {
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.body.weight(.semibold))
                Text(text).font(.subheadline).foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: symbol)
        }
    }
}

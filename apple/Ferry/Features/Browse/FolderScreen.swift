import FerryCore
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// A folder (SPEC §16.2): the file list in the chosen view, a path bar,
/// view, sort and select controls, search, and a New menu.
struct FolderScreen: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    let ref: FolderRef

    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var model: FolderModel?
        var search: FolderSearchModel?
    }

    var body: some View {
        let model = holder.model ?? make()
        FolderBody(model: model, search: holder.search ?? FolderSearchModel(ref: ref, core: services.core))
            .task { await model.appear() }
            // A screen that is not showing follows nothing: it asks again
            // when it is back (`appear`). Unless it is still what its pane
            // shows: an iPad calls this some 5 ms after the screen appeared
            // and never says that it is back (SPEC §27, 2026-12-28).
            .onDisappear { if !pane.endsAt(ref) { model.disappear() } }
    }

    private func make() -> FolderModel {
        let model = FolderModel(ref: ref, core: services.core)
        holder.model = model
        holder.search = FolderSearchModel(ref: ref, core: services.core)
        return model
    }
}

/// What a folder screen is asking the user: a name, a destination, a
/// confirmation. One at a time.
struct FolderPrompts {
    var naming: NameRequest?
    var deleting: DeleteRequest?
    var picking: DestinationRequest?
    var info: BrowseItem?
    var sharing: ShareRequest?
    var importingFiles = false
    var pickingPhotos = false
}

struct DeleteRequest: Identifiable {
    let id = UUID()
    var items: [BrowseItem]
}

private struct FolderBody: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Bindable var model: FolderModel
    @Bindable var search: FolderSearchModel

    @Environment(\.paneChrome) private var paneChrome
    @State private var paneSearching = false
    @State private var prompts = FolderPrompts()
    @State private var photos: [PhotosPickerItem] = []
    @State private var dropTargeted = false
    /// Whether this screen has shown the vault's files, or already asked
    /// for it to be unlocked: it asks once, by itself, when it is opened on
    /// a locked vault, and never when a vault locks under it.
    @State private var settledLock = false
    /// The slideshow has the whole screen: the bars and the path are away.
    @State private var immersed = false
    @Environment(AppModel.self) private var app

    private var hidesTabBar: Bool { (model.isSelecting && !paneChrome.inline) || immersed }

    private var ref: FolderRef { model.ref }
    private var actions: ItemActions {
        ItemActions(model: model, services: services, pane: pane, prompts: $prompts)
    }

    var body: some View {
        content
            .safeAreaInset(edge: .top, spacing: 0) { if !immersed { header } }
            .toolbar(immersed ? .hidden : .automatic, for: .navigationBar)
            .statusBarHidden(immersed)
            .navigationTitle(Text(verbatim: ref.title))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar }
            // Two panes side by side would pour both their bars into one:
            // each then carries its own, in its header.
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if paneChrome.inline, model.isSelecting {
                    HStack { SelectionBar(model: model, actions: actions) }
                        .labelStyle(.iconOnly)
                        .padding(.horizontal, 20)
                        .padding(.vertical, 12)
                        .background(.bar)
                }
            }
            .toolbar(model.isSelecting ? .visible : .automatic, for: .bottomBar)
            // The places give way to the selection's actions: on an iPhone
            // the tab bar floats over the bottom bar and would cover them.
            .toolbar(hidesTabBar ? .hidden : .automatic, for: .tabBar)
            .onChange(of: hidesTabBar, initial: true) { _, hidden in app.tabBarHidden = hidden }
            .onDisappear { if hidesTabBar { app.tabBarHidden = false } }
            .searchable(text: $search.query, prompt: Text("Search in “\(ref.title)”"))
            .searchScopes($search.scope, activation: .onSearchPresentation) {
                Text("This Folder").tag(FolderSearchModel.Scope.folder)
                Text(verbatim: ref.locationName).tag(FolderSearchModel.Scope.location)
            }
            // Search finds hidden files exactly when the folder shows them.
            .onChange(of: model.view.showHidden, initial: true) { _, show in search.includeHidden = show }
            .refreshable { await model.refresh() }
            .dropDestination(for: DroppedThing.self) { things, _ in
                return actions.drop(things, onto: ref.place)
            } isTargeted: {
                dropTargeted = $0 && !model.isShareLevel
            }
            .overlay {
                if dropTargeted {
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .strokeBorder(.tint, lineWidth: 3)
                        .padding(6)
                        .allowsHitTesting(false)
                }
            }
            .modifier(FolderPromptsPresenter(model: model, prompts: $prompts))
            .fileImporter(
                isPresented: $prompts.importingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true
            ) {
                if case .success(let urls) = $0 { Task { await model.importFiles(urls) } }
            }
            .photosPicker(
                isPresented: $prompts.pickingPhotos, selection: $photos, matching: .any(of: [.images, .videos])
            )
            .onChange(of: photos) { _, picked in
                guard !picked.isEmpty else { return }
                photos = []
                Task { await model.importFiles(await PhotoImport.files(from: picked)) }
            }
            // A locked vault that was tapped leads straight to the unlock
            // sheet, and then into the vault (SPEC §16.4).
            .onChange(of: model.phase, initial: true) { _, phase in
                switch phase {
                case .locked where !settledLock:
                    settledLock = true
                    if services.unlocking == nil, let location = services.location(ref.locationId) {
                        services.unlocking = UnlockRequest(location: location)
                    }
                case .loaded, .failed:
                    settledLock = true
                default:
                    break
                }
            }
            // The unlock sheet has gone: whatever was heard or missed
            // meanwhile, a folder still showing "locked" looks again.
            .onChange(of: services.unlocking) { _, request in
                if request == nil, model.phase == .locked { Task { await model.load(.refresh) } }
            }
            // Keyboard shortcuts only: the same actions are in the menus, where
            // VoiceOver and the interface tests find them.
            .background { FolderShortcuts(model: model, prompts: $prompts, search: search).accessibilityHidden(true) }
    }

    // MARK: The states of SPEC §16.4

    @ViewBuilder private var content: some View {
        if search.isActive {
            SearchResultsView(search: search, actions: actions)
        } else {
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
                if model.items.isEmpty {
                    EmptyFolderState(model: model, prompts: $prompts)
                } else {
                    switch model.view.view {
                    case .icons: FolderGrid(model: model, actions: actions)
                    case .tree: FolderTree(model: model, actions: actions)
                    case .slideshow: FolderSlideshow(model: model, immersed: $immersed)
                    case .list: FolderList(model: model, actions: actions)
                    }
                }
            }
        }
    }

    /// The pane's own bar, when two are shown: back, the folder's name,
    /// and the same controls the navigation bar has.
    private var paneBar: some View {
        VStack(spacing: 8) {
            HStack(spacing: 16) {
                SidebarButton()
                if model.isSelecting {
                    Button(model.selection.count == model.items.count ? "Select None" : "Select All") {
                        if model.selection.count == model.items.count {
                            model.selection = []
                        } else {
                            model.selectAll()
                        }
                    }
                } else if !pane.path.isEmpty {
                    Button {
                        pane.path.removeLast()
                    } label: {
                        Label("Back", systemImage: "chevron.backward").tapArea()
                    }
                    .accessibilityIdentifier("pane.back")
                }
                Text(verbatim: ref.title)
                    .font(.headline)
                    .lineLimit(1)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 8)
                if model.isSelecting {
                    Button("Done") { model.isSelecting = false }
                        .fontWeight(.semibold)
                } else {
                    Button {
                        paneSearching.toggle()
                        if !paneSearching { search.query = "" }
                    } label: {
                        Label("Search", systemImage: "magnifyingglass")
                    }
                    .accessibilityIdentifier("pane.search")
                    FolderMenu(model: model, prompts: $prompts)
                    if let close = paneChrome.close {
                        Button(action: close) {
                            Label("Close Pane", systemImage: "xmark")
                        }
                        .accessibilityIdentifier("pane.close")
                    }
                }
            }
            .labelStyle(.iconOnly)
            .imageScale(.large)
            if paneSearching {
                TextField(text: $search.query, prompt: Text("Search in “\(ref.title)”")) {
                    Text("Search")
                }
                .textFieldStyle(.roundedBorder)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 10)
        .padding(.bottom, 2)
    }

    private var header: some View {
        VStack(spacing: 6) {
            if paneChrome.inline { paneBar }
            PathBar(ref: ref) { pane.show($0) }
            // A folder in a repository: its branch, and Sync (SPEC §11.1).
            RepositoryBar(
                place: ItemPlace(locationId: ref.locationId, path: ref.path),
                isWorkingCopy: services.location(ref.locationId)?.kind == .device
                    && model.items.contains { $0.name == ".git" && $0.kind == .folder })
            // Whether this folder is being synced, where the person is
            // looking (SPEC §16.1).
            FolderSyncMark(locationId: ref.locationId, path: ref.path)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
            // A folder no other app can see says so, where it is looked at.
            if let location = services.location(ref.locationId), PlaceWhere.of(location) == .hidden {
                Label("Hidden from other apps · not in Files", systemImage: "eye.slash")
                    .font(.footnote)
                    .foregroundStyle(.orange)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .accessibilityIdentifier("folder.hidden-place")
            }
            // A folder whose listing has the signs of a vault says so, and
            // offers to unlock it right here (SPEC §10.3).
            if model.phase == .loaded, let finding = VaultSigns.find(in: model.items) {
                VaultHereCard(ref: ref, finding: finding)
            }
            if let reason = model.staleBecause, model.phase == .loaded {
                ListBanner(
                    symbol: "wifi.slash", text: reason.offlineReason, actionTitle: "Try Again",
                    action: { Task { await model.refresh() } }
                )
                .padding(.horizontal, 12)
                .accessibilityIdentifier("folder.offline")
            }
        }
        .padding(.bottom, 4)
        .background(.bar)
        .overlay(alignment: .bottom) {
            if model.isRefreshing {
                ProgressView()
                    .progressViewStyle(.linear)
                    .frame(height: 2)
                    .accessibilityLabel(Text("Checking for changes"))
            }
        }
    }

    // MARK: Toolbar

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        if model.isSelecting {
            ToolbarItem(placement: .topBarLeading) {
                Button(model.selection.count == model.items.count ? "Select None" : "Select All") {
                    if model.selection.count == model.items.count { model.selection = [] } else { model.selectAll() }
                }
                .accessibilityIdentifier("folder.select-all")
            }
            ToolbarItem(placement: .confirmationAction) {
                Button("Done") { model.isSelecting = false }
                    .accessibilityIdentifier("folder.select-done")
            }
            ToolbarItemGroup(placement: .bottomBar) {
                SelectionBar(model: model, actions: actions)
            }
        } else {
            ToolbarItem(placement: .topBarTrailing) {
                TransfersIndicator()
            }
            ToolbarItem(placement: .topBarTrailing) {
                FolderMenu(model: model, prompts: $prompts)
            }
        }
    }
}

/// Presents whatever the folder is asking.
private struct FolderPromptsPresenter: ViewModifier {
    @Environment(BrowsePane.self) private var pane
    @Environment(BrowseServices.self) private var services
    @Bindable var model: FolderModel
    @Binding var prompts: FolderPrompts

    func body(content: Content) -> some View {
        content
            .sheet(item: $prompts.naming) { request in
                NameSheet(request: request, taken: taken(for: request)) { name in
                    await commit(request, name)
                }
            }
            .sheet(item: $prompts.picking) { request in
                DestinationPicker(request: request) { destination in
                    Task {
                        await model.transfer(
                            request.paths, from: request.locationId, to: destination, move: request.move)
                    }
                }
            }
            .sheet(item: $prompts.info) { item in
                InfoSheet(item: item)
            }
            .sheet(item: $prompts.sharing) { request in
                ShareSheet(request: request)
            }
            .confirmationDialog(
                deleteTitle,
                isPresented: Binding(get: { prompts.deleting != nil }, set: { if !$0 { prompts.deleting = nil } }),
                titleVisibility: .visible, presenting: prompts.deleting
            ) { request in
                Button(deleteButton(request), role: .destructive) {
                    Task { await model.delete(request.items) }
                }
                .accessibilityIdentifier("folder.delete.confirm")
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("This cannot be undone.")
            }
            .problemAlert(
                Binding(
                    get: {
                        model.problem.map {
                            Problem($0.error, title: $0.title, in: $0.locationId ?? model.ref.locationId)
                        }
                    },
                    set: { if $0 == nil { model.problem = nil } }))
    }

    private var deleteTitle: Text {
        guard let items = prompts.deleting?.items else { return Text("Delete") }
        if items.count == 1, let only = items.first { return Text("Delete “\(only.name)”?") }
        return Text("Delete \(items.count) items?")
    }

    private func deleteButton(_ request: DeleteRequest) -> LocalizedStringResource {
        request.items.count == 1 ? "Delete" : "Delete \(request.items.count) Items"
    }

    /// The names the sheet refuses at once. For a file that is not in this
    /// folder (a search result) none are known here: the core refuses a
    /// taken name, and nothing is replaced.
    private func taken(for request: NameRequest) -> Set<String> {
        if case .rename(let item) = request.purpose { return model.names(besides: item) ?? [] }
        return model.names
    }

    private func commit(_ request: NameRequest, _ name: String) async -> Bool {
        switch request.purpose {
        case .rename(let item):
            return await model.rename(item, to: name)
        case .newFolder:
            guard await model.newFolder(named: name) else { return false }
            if !model.holdsEmptyFolders {
                // Nothing was made, and nothing will be listed: on this
                // store a folder exists once something is in it. So the
                // new folder is opened, ready to be put into.
                let made = name.trimmingCharacters(in: .whitespacesAndNewlines)
                pane.push(.folder(model.ref.child(made)))
            }
            return true
        case .newFile:
            guard let made = await model.newFile(named: name) else { return false }
            services.open(made, among: [made], editing: true)
            return true
        }
    }
}

/// The folder's menu: New, add from elsewhere, how the folder is shown.
private struct FolderMenu: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(BrowsePane.self) private var pane
    @Bindable var model: FolderModel
    @Binding var prompts: FolderPrompts
    @State private var removesLocation = false

    var body: some View {
        Menu {
            Section {
                Button {
                    model.isSelecting = true
                } label: {
                    Label("Select", systemImage: "checkmark.circle")
                }
                .accessibilityIdentifier("folder.menu.select")
                // Among a server's shares nothing is made and nothing is
                // put; the line under them says so (SPEC §8.11).
                if !model.isShareLevel {
                    Button {
                        prompts.naming = NameRequest(purpose: .newFolder)
                    } label: {
                        Label("New Folder", systemImage: "folder.badge.plus")
                    }
                    .disabled(!model.canWrite)
                    .accessibilityIdentifier("folder.menu.new-folder")
                    Menu {
                        ForEach(NewFileKind.allCases) { kind in
                            Button {
                                prompts.naming = NameRequest(purpose: .newFile(kind))
                            } label: {
                                Label(kind.title, systemImage: kind.symbol)
                            }
                            .accessibilityIdentifier("folder.menu.new-file.\(kind.rawValue)")
                        }
                    } label: {
                        Label("New File", systemImage: "doc.badge.plus")
                    }
                    .disabled(!model.canWrite)
                    .accessibilityIdentifier("folder.menu.new-file")
                }
            }
            if !model.isShareLevel {
                Section {
                    Button {
                        prompts.importingFiles = true
                    } label: {
                        Label("Add from Files…", systemImage: "square.and.arrow.down")
                    }
                    Button {
                        prompts.pickingPhotos = true
                    } label: {
                        Label("Add from Photos…", systemImage: "photo.on.rectangle")
                    }
                    // What another app copied: a file, a picture, some text.
                    if Clipboard.hasSomething {
                        Button {
                            Task { await model.paste() }
                        } label: {
                            Label("Paste", systemImage: "doc.on.clipboard")
                        }
                        .accessibilityIdentifier("folder.menu.paste")
                    }
                }
                .disabled(!model.canWrite)
            }
            Section {
                // The ring in the toolbar shows only while something runs
                // or has failed; what has finished is reached from here.
                Button {
                    services.showsTransfers = true
                } label: {
                    Label("Transfers", systemImage: "arrow.up.arrow.down.circle")
                }
                .accessibilityIdentifier("folder.menu.transfers")
            }
            Section {
                Picker("View", selection: viewBinding) {
                    Label("List", systemImage: "list.bullet").tag(ViewKind.list)
                    Label("Icons", systemImage: "square.grid.2x2").tag(ViewKind.icons)
                    Label("Tree", systemImage: "list.bullet.indent").tag(ViewKind.tree)
                    Label("Slideshow", systemImage: "play.rectangle").tag(ViewKind.slideshow)
                }
                .accessibilityIdentifier("folder.menu.view")
                if model.view.view == .icons {
                    Picker("Icon Size", selection: iconBinding) {
                        Text("Small").tag(IconSize.small)
                        Text("Medium").tag(IconSize.medium)
                        Text("Large").tag(IconSize.large)
                    }
                    .pickerStyle(.menu)
                }
            }
            Section("Sort By") {
                ForEach(SortChoice.all) { choice in
                    Button {
                        Task { await model.setSort(choice.key) }
                    } label: {
                        if model.view.sort.key == choice.key {
                            Label(choice.title, systemImage: model.view.sort.descending ? "chevron.down" : "chevron.up")
                        } else {
                            Text(choice.title)
                        }
                    }
                    .accessibilityIdentifier("folder.menu.sort.\(choice.id)")
                }
                Toggle("Folders First", isOn: foldersFirstBinding)
            }
            Section {
                Toggle(isOn: hiddenBinding) {
                    Label("Show Hidden Files", systemImage: "eye")
                }
                .accessibilityIdentifier("folder.menu.hidden")
                Button {
                    Task { await model.toggleFavourite() }
                } label: {
                    Label(
                        model.isFavourite ? "Remove from Favorites" : "Add to Favorites",
                        systemImage: model.isFavourite ? "star.slash" : "star")
                }
                .accessibilityIdentifier("folder.menu.favourite")
                // The folder on screen, as a sync (SPEC §17.1).
                // Not a list of shares: a sync's folder is inside one.
                if !model.isShareLevel {
                    SyncEntryMenuItems(locationId: model.ref.locationId, path: model.ref.path, isFolder: true)
                }
                // Where the Files app shows this folder, when it does.
                ShowInFilesButton(location: services.location(model.ref.locationId), inside: model.ref.path)
                // At a location's top, the location's own actions: where
                // the person already is.
                if model.ref.path.isEmpty, services.location(model.ref.locationId) != nil {
                    Button(role: .destructive) {
                        removesLocation = true
                    } label: {
                        Label("Remove Location…", systemImage: "minus.circle")
                    }
                    .accessibilityIdentifier("folder.menu.remove-location")
                }
                if sizeClass == .regular {
                    Button {
                        if services.secondPane == nil {
                            let second = BrowsePane()
                            second.show(model.ref)
                            services.secondPane = second
                        } else {
                            services.secondPane = nil
                        }
                    } label: {
                        Label(
                            services.secondPane == nil ? "Show Two Panes" : "Show One Pane",
                            systemImage: "rectangle.split.2x1")
                    }
                }
            }
        } label: {
            Label("Folder Actions", systemImage: "ellipsis.circle")
        }
        .accessibilityIdentifier("folder.menu")
        .background {
            if let location = services.location(model.ref.locationId) {
                RemoveFromFerryButton(
                    subject: location.vaultId.map { .vault($0) } ?? .location(location.id), trigger: $removesLocation
                ) { pane.path.removeAll() }
                .frame(width: 1, height: 1)
                .opacity(0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            }
        }
    }

    private var viewBinding: Binding<ViewKind> {
        Binding(
            get: { model.view.view },
            set: { kind in Task { await model.setView(kind) } })
    }

    private var iconBinding: Binding<IconSize> {
        Binding(get: { model.view.iconSize }, set: { size in Task { await model.setIconSize(size) } })
    }

    private var foldersFirstBinding: Binding<Bool> {
        Binding(get: { model.view.sort.foldersFirst }, set: { on in Task { await model.setFoldersFirst(on) } })
    }

    private var hiddenBinding: Binding<Bool> {
        Binding(get: { model.view.showHidden }, set: { on in Task { await model.setShowHidden(on) } })
    }
}

struct SortChoice: Identifiable {
    let key: BrowseSortKey
    let id: String
    let title: LocalizedStringResource

    static let all: [SortChoice] = [
        SortChoice(key: .name, id: "name", title: "Name"),
        SortChoice(key: .date, id: "date", title: "Date"),
        SortChoice(key: .size, id: "size", title: "Size"),
        SortChoice(key: .kind, id: "kind", title: "Kind"),
    ]
}

/// The toolbar while rows are selected: the same actions, by the same
/// names, as the long-press menu (SPEC §17.1).
private struct SelectionBar: View {
    @Bindable var model: FolderModel
    let actions: ItemActions

    var body: some View {
        let chosen = model.selectedItems
        // A damaged file is never read (SPEC §10.4): with one among the
        // chosen, nothing that reads is offered. Delete and Rename stay.
        let damaged = chosen.contains(where: \.isDamaged)
        // A share is copied out of, and is itself never changed (SPEC §8.11).
        let shares = chosen.contains(where: \.isShare)
        Button {
            actions.pick(chosen, move: false)
        } label: {
            Label("Copy", systemImage: "doc.on.doc")
        }
        .disabled(chosen.isEmpty || damaged)
        .accessibilityIdentifier("folder.selection.copy")
        Spacer()
        Button {
            actions.pick(chosen, move: true)
        } label: {
            Label("Move", systemImage: "folder")
        }
        .disabled(chosen.isEmpty || !model.canWrite || damaged || shares)
        .accessibilityIdentifier("folder.selection.move")
        Spacer()
        VStack(spacing: 0) {
            Text(chosen.isEmpty ? "Select Items" : "\(chosen.count) Selected")
                .font(.subheadline.weight(.medium))
                .accessibilityIdentifier("folder.selection.count")
            if damaged {
                // Why Copy and Move went grey, where the eye already is.
                Text("Damaged: delete or rename only")
                    .font(.caption2)
                    .foregroundStyle(.orange)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .accessibilityIdentifier("folder.selection.damaged")
            } else if shares {
                Text("Shares: copy only")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .accessibilityIdentifier("folder.selection.shares")
            }
        }
        Spacer()
        Button(role: .destructive) {
            actions.confirmDelete(chosen)
        } label: {
            Label("Delete", systemImage: "trash")
        }
        .disabled(chosen.isEmpty || !model.canWrite || shares)
        .accessibilityIdentifier("folder.selection.delete")
        Spacer()
        Menu {
            if damaged {
                Section("A damaged file cannot be opened, copied, shared or compressed.") {}
            }
            Button {
                Task { await model.compress(chosen) }
            } label: {
                Label("Compress", systemImage: "doc.zipper")
            }
            .disabled(!model.canWrite || damaged || shares)
            Button {
                actions.share(chosen)
            } label: {
                Label("Share…", systemImage: "square.and.arrow.up")
            }
            .disabled(damaged || chosen.contains { $0.kind == .folder })
            if chosen.count == 1, let only = chosen.first {
                Button {
                    actions.rename(only)
                } label: {
                    Label("Rename", systemImage: "pencil")
                }
                .disabled(shares)
                Button {
                    Task { await model.duplicate(only) }
                } label: {
                    Label("Duplicate", systemImage: "plus.square.on.square")
                }
                .disabled(damaged || shares)
                Button {
                    actions.info(only)
                } label: {
                    Label("Get Info", systemImage: "info.circle")
                }
                Section {
                    SyncEntryMenuItems(locationId: only.locationId, path: only.path, isFolder: only.kind == .folder)
                }
            }
        } label: {
            Label("More", systemImage: "ellipsis.circle")
        }
        .disabled(chosen.isEmpty)
        .accessibilityIdentifier("folder.selection.more")
    }
}

/// The keyboard shortcuts of SPEC §22.8, as buttons nobody sees.
private struct FolderShortcuts: View {
    @Environment(BrowseServices.self) private var services
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    @Bindable var model: FolderModel
    @Binding var prompts: FolderPrompts
    let search: FolderSearchModel

    var body: some View {
        Group {
            Button("New File") { prompts.naming = NameRequest(purpose: .newFile(.text)) }
                .keyboardShortcut("n", modifiers: .command)
                .disabled(model.isShareLevel)
            Button("New Folder") { prompts.naming = NameRequest(purpose: .newFolder) }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(model.isShareLevel)
            Button("Get Info") { prompts.info = model.selectedItems.first }
                .keyboardShortcut("i", modifiers: .command)
            Button("Delete") {
                if !model.selectedItems.isEmpty { prompts.deleting = DeleteRequest(items: model.selectedItems) }
            }
            .keyboardShortcut(.delete, modifiers: .command)
            .disabled(model.isShareLevel)
            Button("Select All") { model.selectAll() }
                .keyboardShortcut("a", modifiers: .command)
            Button("List") { Task { await model.setView(.list) } }
                .keyboardShortcut("1", modifiers: .command)
            Button("Icons") { Task { await model.setView(.icons) } }
                .keyboardShortcut("2", modifiers: .command)
            Button("Tree") { Task { await model.setView(.tree) } }
                .keyboardShortcut("3", modifiers: .command)
            Button("Slideshow") { Task { await model.setView(.slideshow) } }
                .keyboardShortcut("4", modifiers: .command)
            Button("Show Hidden Files") { Task { await model.setShowHidden(!model.view.showHidden) } }
                .keyboardShortcut(".", modifiers: [.command, .shift])
            Button("Refresh") { Task { await model.refresh() } }
                .keyboardShortcut("r", modifiers: [.command, .shift])
            // Command R: run the sync this folder is part of (SPEC §22.8).
            Button("Sync Now") {
                guard let syncs else { return }
                let carrying = SyncEntry.syncs(carrying: model.ref.locationId, path: model.ref.path, in: syncs)
                Task {
                    for sync in carrying where sync.sync.settings.enabled { _ = await syncs.run(sync.sync.id) }
                }
            }
            .keyboardShortcut("r", modifiers: .command)
            Button("Paste") { Task { await model.paste() } }
                .keyboardShortcut("v", modifiers: .command)
            Button("Transfers") { services.showsTransfers = true }
                .keyboardShortcut("t", modifiers: [.command, .shift])
            Button("Preview") {
                if let first = model.selectedItems.first { services.open(first, among: model.items) }
            }
            .keyboardShortcut(.space, modifiers: [])
            // A damaged file is never read, by this way either.
            .disabled(model.selectedItems.first.map(\.isDamaged) ?? true)
        }
        .opacity(0)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Turns what the Photos picker hands over into files Ferry can import.
enum PhotoImport {
    static func files(from picked: [PhotosPickerItem]) async -> [URL] {
        var urls: [URL] = []
        for item in picked {
            if let file = try? await item.loadTransferable(type: PickedMedia.self) { urls.append(file.url) }
        }
        return urls
    }

    struct PickedMedia: Transferable {
        let url: URL

        static var transferRepresentation: some TransferRepresentation {
            FileRepresentation(importedContentType: .item) { received in
                let folder = FileManager.default.temporaryDirectory.appending(
                    path: "photo-\(UUID().uuidString)", directoryHint: .isDirectory)
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                let kept = folder.appending(path: received.file.lastPathComponent)
                try FileManager.default.copyItem(at: received.file, to: kept)
                return PickedMedia(url: kept)
            }
        }
    }
}

#if DEBUG
    #Preview("Folder") {
        NavigationStack {
            FolderScreen(ref: FolderRef(locationId: 1, path: "", locationName: "On My iPhone"))
        }
        .environment(BrowsePane())
        .browsePreview()
    }
#endif

#if DEBUG
    #Preview("Offline, from the cache") {
        NavigationStack {
            FolderScreen(ref: FolderRef(locationId: 5, path: "", locationName: "Nextcloud"))
        }
        .environment(BrowsePane())
        .browsePreview()
    }
#endif

#if DEBUG
    #Preview("Locked vault") {
        NavigationStack {
            FolderScreen(ref: FolderRef(locationId: 3, path: "", locationName: "Papers"))
        }
        .environment(BrowsePane())
        .browsePreview()
    }
#endif

/// How a folder screen carries its controls: in the navigation bar, or,
/// when it is one of two panes, in a bar of its own.
struct PaneChrome {
    var inline = false
    /// Brings the sidebar back. Set for the first pane while the sidebar
    /// is closed: the pane's own bar is then where its button lives, since
    /// the column's bar is hidden (`PaneArea`).
    var showSidebar: (@MainActor () -> Void)?
    /// Closes the pane, for the second of two.
    var close: (@MainActor () -> Void)?
}

extension EnvironmentValues {
    @Entry var paneChrome = PaneChrome()
    /// How everything beside the iPad's sidebar brings it back (SPEC §16.1).
    @Entry var sidebarOpener = SidebarOpener()
}

/// Brings the iPad's sidebar back. `show` is set for everything beside the
/// sidebar while it is closed, and `nil` otherwise. `shared` says that
/// the content is the iPad's, one place of several, whichever way the
/// sidebar is.
struct SidebarOpener {
    var shared = false
    var show: (@MainActor () -> Void)?
}

/// "Show Sidebar" at the leading end of a navigation bar, while the
/// sidebar is closed: what Syncs, Recents and every screen pushed from
/// them carry, so that the sidebar is one tap away wherever the user is.
struct SidebarToolbarItem: ToolbarContent {
    @Environment(\.sidebarOpener) private var opener

    var body: some ToolbarContent {
        if let show = opener.show {
            ToolbarItem(placement: .topBarLeading) {
                Button(action: show) {
                    Label("Show Sidebar", systemImage: "sidebar.left")
                }
                .accessibilityIdentifier("browse.sidebar.show")
            }
        }
    }
}

/// "Show Sidebar", in a pane's own bar, while the sidebar is closed
/// (SPEC §16.1). Nothing when it is open: the sidebar then has the button
/// that closes it.
struct SidebarButton: View {
    @Environment(\.paneChrome) private var paneChrome

    var body: some View {
        if let show = paneChrome.showSidebar {
            Button(action: show) {
                Label("Show Sidebar", systemImage: "sidebar.left")
            }
            .accessibilityIdentifier("browse.sidebar.show")
        }
    }
}

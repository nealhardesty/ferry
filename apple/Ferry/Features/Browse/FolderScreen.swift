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
    /// What the items hold, once the core has counted it.
    var size: SelectionSize?

    /// "12 files, 34 MB." in front of the warning; the warning alone for
    /// one file, an empty folder, and until the count is there.
    /// On Google Drive the warning is what becomes of it there.
    func warning(onDrive: Bool = false) -> String {
        let final = String(localized: DrivePlaces.deleteWords(count: items.count, onDrive: onDrive))
        guard let size, size.files + size.folders > 1 else { return final }
        let holds = SyncFormat.inflected(
            "^[\(size.files) file](inflect: true), \(SyncFormat.bytes(size.bytes)).")
        return "\(holds) \(final)"
    }
}

private struct FolderBody: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    @Bindable var model: FolderModel
    @Bindable var search: FolderSearchModel

    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.isShortPane) private var isShortPane
    @State private var prompts = FolderPrompts()
    @State private var photos: [PhotosPickerItem] = []
    @State private var dropTargeted = false
    @State private var comparesComputer = false
    /// Whether this screen has shown the vault's files, or already asked
    /// for it to be unlocked: it asks once, by itself, when it is opened on
    /// a locked vault, and never when a vault locks under it.
    @State private var settledLock = false
    /// The slideshow has the whole screen: the bars and the path are away.
    @State private var immersed = false

    private var hidesTabBar: Bool { model.isSelecting || immersed }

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
            .toolbar(model.isSelecting ? .visible : .automatic, for: .bottomBar)
            // The places give way to the selection's actions: on an iPhone
            // the tab bar floats over the bottom bar and would cover them.
            .onChange(of: hidesTabBar, initial: true) { _, hidden in withAnimation { pane.hidesBar = hidden } }
            .onDisappear { if hidesTabBar { pane.hidesBar = false } }
            .searchable(
                text: $search.query, placement: searchPlacement, prompt: Text("Search in “\(ref.title)”")
            )
            // In a short pane the field would take a row's height: a button in
            // the bar asks for it.
            .searchToolbarBehavior(isShortPane ? .minimize : .automatic)
            .searchScopes($search.scope, activation: .onSearchPresentation) {
                Text("This Folder").tag(FolderSearchModel.Scope.folder)
                Text(verbatim: ref.locationName).tag(FolderSearchModel.Scope.location)
            }
            // Search finds hidden files exactly when the folder shows them.
            .onChange(of: model.view.showHidden, initial: true) { _, show in search.includeHidden = show }
            .onChange(of: model.canWrite, initial: true) { _, can in
                if can {
                    services.deck.readOnly.remove(ref.locationId)
                } else {
                    services.deck.readOnly.insert(ref.locationId)
                }
            }
            .refreshable { await model.refresh() }
            .dropDestination(for: DroppedThing.self) { things, _ in
                return actions.drop(things, onto: ref.place)
            } isTargeted: {
                dropTargeted = $0 && !model.isShareLevel
            }
            // A folder that opens under what is dragged hears of no end.
            .onDisappear {
                dropTargeted = false
                model.rowTakesDrop = false
            }
            .onDropSessionUpdated { session in
                switch session.phase {
                case .ended, .dataTransferCompleted:
                    dropTargeted = false
                    model.rowTakesDrop = false
                default: break
                }
            }
            .overlay {
                if dropTargeted || (model.rowTakesDrop && !model.isShareLevel) {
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
            // Show in Folder led here.
            .onChange(of: pane.showing, initial: true) { _, place in
                guard let place, ref.holds(place) else { return }
                pane.showing = nil
                search.query = ""
                Task { await model.bring(place.path) }
            }
            .onChange(of: model.notThere) { _, path in
                if let path { services.sayNotThere(FileNames.name(of: path)) }
            }
            // The unlock sheet has gone: whatever was heard or missed
            // meanwhile, a folder still showing "locked" looks again.
            .onChange(of: services.unlocking) { _, request in
                if request == nil, model.phase == .locked { Task { await model.load(.refresh) } }
            }
            // Keyboard shortcuts only: the same actions are in the menus, where
            // VoiceOver and the interface tests find them.
            // Only in the pane in use: a key pressed once acts once.
            .background {
                if services.deck.active == pane.id, pane.place == .browse, !pane.isCovered {
                    FolderShortcuts(model: model, prompts: $prompts, search: search, actions: actions)
                        .accessibilityHidden(true)
                }
            }
    }

    /// A list hides its search field until it is pulled down, unless the
    /// field was there first: so it is, until there are rows. Where the
    /// system makes a button of it instead, it has its own place.
    private var searchPlacement: SearchFieldPlacement {
        guard sizeClass == .compact, !isShortPane else { return .automatic }
        return .navigationBarDrawer(displayMode: hasNoRows ? .always : .automatic)
    }

    // MARK: The states of SPEC §16.4

    @ViewBuilder private var content: some View {
        if model.phase == .locked {
            // Before what was found in it: that names its files too.
            LockedVaultState(ref: ref, closed: pane.closedByLock)
        } else if search.isActive {
            SearchResultsView(search: search, actions: actions)
        } else {
            switch model.phase {
            case .loading where model.view.view == .slideshow:
                LoadingState()
            case .loaded where model.view.view == .slideshow && !model.items.isEmpty && !marksOther:
                FolderSlideshow(model: model, immersed: $immersed)
            case .loading, .loaded:
                rows
            case .locked:
                EmptyView()
            case .failed(let error):
                ErrorState(
                    title: "Could not open “\(ref.title)”", error: error, locationId: ref.locationId,
                    openTerminal: {
                        if let location = services.location(ref.locationId) {
                            services.terminals.open(location, in: pane)
                        }
                    }
                ) {
                    Task { await model.load(.refresh) }
                }
            }
        }
    }

    /// The file to be seen here is none a slideshow shows: a list does.
    private var marksOther: Bool {
        guard let marked = model.marked else { return false }
        return !SlideshowItems.of(model.items).contains { $0.path == marked }
    }

    /// Nothing to list: not yet, or nothing at all.
    private var hasNoRows: Bool { model.phase == .loading || (model.phase == .loaded && model.items.isEmpty) }

    /// The folder's list is there from the start, unseen while there is
    /// nothing in it. When a list takes the place of something else, the
    /// system closes a menu that is open in the bar, or loses the tap that
    /// opens it: "…" on a server that is slow to answer (SPEC §27).
    private var rows: some View {
        Group {
            switch model.view.view {
            case .icons: FolderGrid(model: model, actions: actions)
            case .tree: FolderTree(model: model, actions: actions)
            // The slideshow has its own place, above: it is no list, and a
            // menu open while its first picture comes is still closed.
            case .list, .slideshow: FolderList(model: model, actions: actions)
            }
        }
        .bringsIntoSight(model)
        .opacity(hasNoRows ? 0 : 1)
        .allowsHitTesting(!hasNoRows)
        .accessibilityHidden(hasNoRows)
        .overlay {
            if model.phase == .loading {
                LoadingState()
            } else if hasNoRows {
                EmptyFolderState(model: model, prompts: $prompts)
            }
        }
    }

    private var header: some View {
        VStack(spacing: 6) {
            // In a short pane the title says it, and has the way up as its
            // menu: the line would cost a row.
            if !isShortPane { PathBar(ref: ref) { pane.show($0) } }
            // A folder in a repository: its branch, and Sync (SPEC §11.1).
            RepositoryBar(
                place: ItemPlace(locationId: ref.locationId, path: ref.path),
                isWorkingCopy: services.location(ref.locationId)?.kind == .device
                    && model.items.contains { $0.name == ".git" && $0.kind == .folder })
            // Whether this folder is being synced, where the person is
            // looking (SPEC §16.1).
            FolderSyncMark(
                locationId: ref.locationId, path: ref.path, onlyIfNeeded: isShortPane,
                open: { pane.showSyncs([.detail($0)]) }
            )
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
                let unproven = SshCode.isHostKey(reason.code)
                let connectionId = services.location(ref.locationId)?.connectionId
                let changed = SshCode.isOtherWay(reason.code) && connectionId != nil
                ListBanner(
                    symbol: unproven ? "exclamationmark.shield" : changed ? "exclamationmark.triangle" : "wifi.slash",
                    text: reason.offlineReason, detail: changed ? reason.advice : nil,
                    actionTitle: unproven ? "Compare…" : changed ? nil : "Try Again",
                    action: { if unproven { comparesComputer = true } else { Task { await model.refresh() } } }
                )
                .comparesFingerprints(
                    $comparesComputer, connectionId: connectionId
                ) { Task { await model.refresh() } }
                .padding(.horizontal, 12)
                .accessibilityIdentifier("folder.offline")
                if changed, let connectionId {
                    OtherWayButton(connectionId: connectionId) { Task { await model.refresh() } }
                        .buttonStyle(.bordered)
                        .padding(.horizontal, 16)
                }
            }
        }
        .padding(.bottom, isShortPane ? 0 : 4)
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
            SidebarToolbarItem()
            if isShortPane, !ref.path.isEmpty {
                ToolbarTitleMenu { PathMenu(ref: ref) { pane.show($0) } }
            }
            if isShortPane {
                DefaultToolbarItem(kind: .search, placement: .topBarTrailing)
            }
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
            } message: { request in
                Text(
                    verbatim: request.warning(
                        onDrive: request.items.allSatisfy { services.drives.contains($0.locationId) }))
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
            services.open(made, among: [made], editing: true, in: pane)
            return true
        }
    }
}

/// The folder's menu: New, add from elsewhere, how the folder is shown.
private struct FolderMenu: View {
    @Environment(BrowseServices.self) private var services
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
                if let location = services.location(model.ref.locationId) {
                    OpenTerminalButton(
                        keeper: services.terminals, location: location, pane: pane, folder: model.ref.path)
                }
                // The ring in the toolbar shows only while something runs
                // or has failed; what has finished is reached from here.
                Button {
                    services.showsTransfers = true
                } label: {
                    Label("Transfers", systemImage: "arrow.up.arrow.down.circle")
                }
                .accessibilityIdentifier("folder.menu.transfers")
                PaneMenuItems(pane: pane)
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
        // A Google document has no content: Copy, Move, Share and Compress
        // take the others and say how many they leave out (SPEC §8.5).
        let carried = actions.services.withContent(chosen)
        let leftOut = chosen.count - carried.count
        PickButton(items: carried, actions: actions, move: false)
            .disabled(carried.isEmpty || damaged)
            .accessibilityIdentifier("folder.selection.copy")
        Spacer()
        PickButton(items: carried, actions: actions, move: true)
            .disabled(carried.isEmpty || !model.canWrite || damaged || shares)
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
            } else if leftOut > 0 {
                Text("\(leftOut) can't be copied")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .accessibilityIdentifier("folder.selection.leftout")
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
            if leftOut > 0 {
                Section(
                    "Copy, Move, Share and Compress skip \(leftOut): Google documents and shortcuts have no content of their own."
                ) {}
            }
            Button {
                Task { await model.compress(carried) }
            } label: {
                Label("Compress", systemImage: "doc.zipper")
            }
            .disabled(carried.isEmpty || !model.canWrite || damaged || shares)
            Button {
                actions.share(carried)
            } label: {
                Label("Share…", systemImage: "square.and.arrow.up")
            }
            .disabled(carried.isEmpty || damaged || chosen.contains { $0.kind == .folder })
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
                .disabled(damaged || shares || leftOut > 0)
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
    @Environment(BrowsePane.self) private var pane
    @Bindable var model: FolderModel
    @Binding var prompts: FolderPrompts
    let search: FolderSearchModel
    let actions: ItemActions

    private func carry(move: Bool) {
        PaneCarry(deck: services.deck, pane: pane, services: services)
            .send(model.selectedItems, from: model, move: move)
    }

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
            Button("Delete") { actions.confirmDelete(model.selectedItems) }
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
            // To the folder in the other pane (SPEC §16.1).
            Button("Copy to the Other Pane") { carry(move: false) }
                .keyboardShortcut("c", modifiers: [.control, .command])
            Button("Move to the Other Pane") { carry(move: true) }
                .keyboardShortcut("m", modifiers: [.control, .command])
                .disabled(!model.canWrite)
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
                if let first = model.selectedItems.first { services.open(first, among: model.items, in: pane) }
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

extension EnvironmentValues {
    /// How everything beside the iPad's sidebar brings it back (SPEC §16.1).
    @Entry var sidebarOpener = SidebarOpener()
    /// One of two panes that has little height: what is not a row gives way.
    @Entry var isShortPane = false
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

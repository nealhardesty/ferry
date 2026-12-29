import FerryCore
import SwiftUI

/// The top of the app (SPEC §16.1): three places, as a tab bar at the bottom
/// on iPhone, and in the one sidebar on iPad.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        @Bindable var model = model
        Group {
            switch model.coreState {
            case .starting, .running:
                if UIDevice.current.userInterfaceIdiom == .pad, sizeClass == .regular {
                    // iPad: one sidebar that holds every place, and no
                    // tab bar (SPEC §16.1).
                    SidebarColumns()
                } else {
                    // iPhone, and an iPad window too narrow for a sidebar.
                    RootTabs()
                }
            case .failed(let error):
                CoreFailureView(error: error)
            }
        }
        .sheet(isPresented: $model.showsSettings) {
            SettingsView()
        }
        // A repository's screens, over everything else.
        .modifier(GitPresenter())
        .modifier(SyncStripAnnouncer())
        // The syncs: the session, and the app's hooks (time zone, run what
        // is due at launch and on coming forward). Inside the app lock.
        .modifier(SyncsHost())
        // Opens the location a setup screen asks for, in Browse.
        .modifier(SetupOpenRequests())
        // Browse's services, and what it presents over the whole app: the
        // viewer, Transfers, a name clash, the unlock sheet.
        .modifier(BrowseHost())
        // The setup screens' session and sheets, Welcome, the app lock, and
        // what Browse asks of them. Outside the others, so that every sheet inherits it.
        .modifier(SetupChrome())
        // The repositories, for the setup sheets too: Add Location clones
        // and Settings signs in.
        .modifier(GitHost())
        // How long a finger was down, for the rows that also have a menu.
        .watchesPresses()
    }
}

/// The three places as a tab bar (SPEC §16.1).
private struct RootTabs: View {
    @Environment(AppModel.self) private var model
    @Environment(SyncsSession.self) private var syncs

    var body: some View { tabs }

    /// What the Syncs tab's badge counts: only what needs the person, an
    /// approval or a conflict. A run under way changes the icon instead.
    private var needsThePerson: Int {
        syncs.syncs.filter { syncs.status(of: $0) == .needsApproval }.count + Int(syncs.openConflicts)
    }

    private func symbol(_ place: Place) -> String {
        place == .syncs && !syncs.stripRuns.isEmpty ? "arrow.triangle.2.circlepath.circle.fill" : place.symbol
    }

    /// The three places as a tab bar, each with a stack of its own, and
    /// Settings set apart at the bar's trailing end.
    ///
    /// Settings is in the tab bar so that no screen's top bar has to
    /// carry it (SPEC §16.1). It is not a place: tapping it presents the
    /// Settings sheet and the place that was showing stays selected.
    private var tabs: some View {
        let slot = Binding<TabSlot>(
            get: { .place(model.place) },
            set: { chosen in
                switch chosen {
                case .place(let place): model.place = place
                case .settings: model.showsSettings = true
                }
            })
        return TabView(selection: slot) {
            ForEach(Place.allCases) { place in
                Tab(value: TabSlot.place(place)) {
                    switch place {
                    case .browse: BrowseRoot()
                    case .syncs: SyncsPlace()
                    case .recents: RecentsPlace()
                    }
                } label: {
                    Label {
                        Text(place.title)
                    } icon: {
                        Image(systemName: symbol(place))
                    }
                }
                .badge(place == .syncs ? needsThePerson : 0)
            }
            // `.prominent` (iOS 27) sets a tab apart at the trailing end,
            // as `.search` does for search.
            Tab(value: TabSlot.settings, role: .prominent) {
                // Never shown: choosing this tab presents the sheet and
                // selects nothing. Should the system ever show it, it is
                // Settings itself and not an empty page.
                SettingsView()
            } label: {
                Label("Settings", systemImage: "gearshape")
            }
            .accessibilityIdentifier("root.settings")
        }
        // Never the system's sidebar of the three places: on iPad that
        // put two sidebars side by side (0.3.0).
        .tabViewStyle(.tabBarOnly)
        // The status strip (SPEC §16.1): docked above the tab bar by the
        // system, which moves it with the bar and keeps it off the
        // keyboard. There only while there is something to say.
        .tabViewBottomAccessory(isEnabled: SyncStatusStrip.isShown(syncs) && !model.tabBarHidden) {
            SyncStatusStrip(style: .accessory)
        }
        // The strip floats over the foot of what scrolls: while it is up,
        // everything that scrolls ends above it, so no row is ever under it.
        .contentMargins(
            .bottom, SyncStatusStrip.isShown(syncs) && !model.tabBarHidden ? SyncStatusStrip.accessoryHeight : 0,
            for: .scrollContent)
    }
}

/// What the tab bar holds: the three places, and the way into Settings.
private enum TabSlot: Hashable {
    case place(Place)
    case settings
}

/// Syncs as a place: the list, in a stack whose path the session holds, so
/// that the sidebar and a link can say which sync it shows.
struct SyncsPlace: View {
    @Environment(SyncsSession.self) private var syncs

    var body: some View {
        @Bindable var syncs = syncs
        NavigationStack(path: $syncs.path) {
            SyncsView()
                .navigationTitle(Text(Place.syncs.title))
                .toolbar { SidebarToolbarItem() }
                .placeHeader(Place.syncs.title) {
                    if syncs.syncs.count > 1 { EditButton().accessibilityIdentifier("syncs.edit") }
                    Button {
                        syncs.newSyncStart = nil
                        syncs.showsNewSync = true
                    } label: {
                        Label("New Sync", systemImage: "plus").tapArea()
                    }
                    .accessibilityIdentifier("syncs.new")
                }
        }
    }
}

struct RecentsPlace: View {
    var body: some View {
        NavigationStack {
            RecentsView()
                .navigationTitle(Text(Place.recents.title))
                .toolbar { SidebarToolbarItem() }
                .placeHeader(Place.recents.title) { EmptyView() }
        }
    }
}

/// The bar of a place's first screen, beside the iPad's sidebar.
///
/// There the system's bar is not to be had: the split view's column takes
/// the first screen of a stack inside it for its own, and that screen's
/// bar came up empty, with no title, no buttons and so no way to bring a
/// closed sidebar back (iPad simulator, iOS 27.3; screens pushed from it
/// have their bars). So the first screen hides the system's bar and
/// carries one of its own, as each pane of folders does. On an iPhone
/// nothing changes: the system's bar, with the same things in it.
private struct PlaceHeader<Trailing: View>: ViewModifier {
    @Environment(\.sidebarOpener) private var opener
    let title: LocalizedStringResource
    @ViewBuilder var trailing: Trailing

    func body(content: Content) -> some View {
        if opener.shared {
            content
                .toolbar(.hidden, for: .navigationBar)
                .safeAreaInset(edge: .top, spacing: 0) {
                    HStack(spacing: 16) {
                        if let show = opener.show {
                            Button(action: show) {
                                Label("Show Sidebar", systemImage: "sidebar.left")
                                    .labelStyle(.iconOnly)
                                    .tapArea()
                            }
                            .accessibilityIdentifier("browse.sidebar.show")
                        }
                        Text(title)
                            .font(.headline)
                            .accessibilityAddTraits(.isHeader)
                        Spacer(minLength: 0)
                        trailing.labelStyle(.iconOnly)
                    }
                    .font(.title3)
                    .padding(.horizontal, 20)
                    .frame(minHeight: 50)
                    .background(.bar)
                }
        } else {
            content
        }
    }
}

extension View {
    fileprivate func placeHeader(
        _ title: LocalizedStringResource, @ViewBuilder trailing: () -> some View
    ) -> some View {
        modifier(PlaceHeader(title: title, trailing: trailing))
    }
}

/// The way into Settings from the iPad's sidebar. Where there is a tab bar
/// instead, Settings is in it (`RootView.tabs`).
struct SettingsButton: ToolbarContent {
    @Environment(AppModel.self) private var model

    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Button {
                model.showsSettings = true
            } label: {
                Label("Settings", systemImage: "gearshape")
            }
            .accessibilityIdentifier("root.settings")
        }
    }
}

/// Shown instead of the app when the core cannot start (SPEC §16.4,
/// "Error"): what failed, what to do next, and the code under Details.
struct CoreFailureView: View {
    @Environment(AppModel.self) private var model
    let error: FerryError

    var body: some View {
        ContentUnavailableView {
            Label("Ferry could not start", systemImage: "exclamationmark.triangle")
        } description: {
            Text(error.headline)
            Text(error.advice)
            ErrorDetails(error: error)
        } actions: {
            Button("Try Again") {
                Task { await model.start() }
            }
            .buttonStyle(.borderedProminent)
        }
        .accessibilityIdentifier("root.failure")
    }
}

#if DEBUG
    #Preview("Running") {
        RootView().environment(AppModel(core: PreviewCore()))
    }
#endif

#if DEBUG
    #Preview("Core failed") {
        CoreFailureView(
            error: .Permission(
                detail: ErrorDetail(
                    code: "core.folder.support", retryable: false,
                    path: "/var/mobile/Library/Application Support", message: "Operation not permitted"))
        )
        .environment(AppModel(core: PreviewCore()))
    }
#endif

import FerryCore
import SwiftUI

/// Browse, under the tab bar (SPEC §16.1): one stack from home down through
/// folders, or on an iPhone wide enough a sidebar of places beside the
/// folder. The iPad at full width does not come here: its sidebar holds
/// every place (`SidebarSplit(everything: true)`, from `RootView`).
struct BrowseRoot: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        Group {
            if sizeClass == .regular {
                // A wide iPhone on its side: Browse's own sidebar, under
                // the tab bar. (The iPad's is `RootView`'s.)
                SidebarSplit()
            } else {
                BrowseStack(pane: services.pane)
            }
        }
        .onAppear { DragBridge.set(services.core) }
    }
}

/// iPhone: home, then folders, in one stack.
private struct BrowseStack: View {
    @Bindable var pane: BrowsePane

    /// The pane keeps its root apart from the folders above it, so the
    /// same state serves the sidebar layout; a stack wants them as one.
    private var path: Binding<[BrowseRoute]> {
        Binding {
            (pane.root.map { [BrowseRoute.folder($0)] } ?? []) + pane.path
        } set: { routes in
            if case .folder(let root)? = routes.first {
                pane.root = root
                pane.path = Array(routes.dropFirst())
            } else {
                pane.root = nil
                pane.path = []
            }
        }
    }

    var body: some View {
        NavigationStack(path: path) {
            BrowseHomeView(pane: pane)
                .navigationTitle("Browse")
                .toolbar { HomeToolbar(settings: false) }
                .browseDestinations(pane: pane)
        }
        .environment(pane)
    }
}

/// A sidebar beside the content, in one of two shapes (SPEC §16.1).
///
/// On iPad it is the app's one sidebar and holds every place: Syncs with
/// each sync beneath it, Recents, then Browse's favourites, locations and
/// recent folders. What is chosen there fills the rest of the window: the
/// panes for a folder, or Syncs or Recents at full width. There is no tab
/// bar. On a wide iPhone turned on its side, the tab bar stays and this
/// is Browse's own sidebar, as before.
///
/// It opens and closes, by its button, by a swipe from the edge and by
/// Control Command S, and each window remembers which way it was left.
struct SidebarSplit: View {
    /// The iPad's: every place is in the sidebar.
    var everything = false

    @Environment(BrowseServices.self) private var services
    @Environment(AppModel.self) private var model
    @SceneStorage("browse.sidebar.open") private var sidebarOpen = true

    private var visibility: Binding<NavigationSplitViewVisibility> {
        Binding {
            sidebarOpen ? .all : .detailOnly
        } set: { shown in
            // The system closes and opens it too: a swipe, a rotation.
            sidebarOpen = shown != .detailOnly
        }
    }

    var body: some View {
        NavigationSplitView(columnVisibility: visibility) {
            BrowseHomeView(pane: services.pane, sidebar: everything ? .everything : .browse)
                .navigationTitle(everything ? Text(verbatim: "Ferry") : Text("Browse"))
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button {
                            setSidebar(false)
                        } label: {
                            Label("Hide Sidebar", systemImage: "sidebar.left")
                        }
                        .accessibilityIdentifier("browse.sidebar.hide")
                    }
                    HomeToolbar(settings: everything)
                }
                // The system's own button would be a second one, and with
                // the sidebar closed it has no bar to sit in: the content
                // carries ours (`SidebarButton`).
                .toolbar(removing: .sidebarToggle)
                // The status strip, at the sidebar's foot (SPEC §16.1).
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    if everything { SyncStatusStrip(style: .footer) }
                }
        } detail: {
            if everything {
                PlaceArea(showSidebar: showSidebar)
                    // With the sidebar closed, a pill in the corner, in an
                    // inset: the content's last row scrolls above it.
                    .safeAreaInset(edge: .bottom, alignment: .leading, spacing: 0) {
                        if !sidebarOpen {
                            SyncStatusStrip(style: .pill)
                                .padding(.leading, 16)
                                .padding(.bottom, 8)
                        }
                    }
            } else {
                PaneArea(showSidebar: showSidebar)
            }
        }
        .navigationSplitViewStyle(.balanced)
        .task {
            // `-FerrySidebar open|closed`: a known state for the interface
            // tests, whatever the last window left. A person never sets it.
            switch LaunchArguments.string("FerrySidebar") {
            case "open": sidebarOpen = true
            case "closed": sidebarOpen = false
            default: break
            }
        }
        .background {
            // Keyboard shortcuts only (SPEC §22.8): the same things are
            // buttons and rows on screen.
            Group {
                Button("Show or Hide the Sidebar") { setSidebar(!sidebarOpen) }
                    .keyboardShortcut("s", modifiers: [.control, .command])
                if everything {
                    Button("Go to Browse") { model.place = .browse }
                        .keyboardShortcut("1", modifiers: [.option, .command])
                    Button("Go to Syncs") { model.place = .syncs }
                        .keyboardShortcut("2", modifiers: [.option, .command])
                    Button("Go to Recents") { model.place = .recents }
                        .keyboardShortcut("3", modifiers: [.option, .command])
                }
            }
            .opacity(0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    /// What the content's bar is given while the sidebar is closed.
    private var showSidebar: (@MainActor () -> Void)? {
        guard !sidebarOpen else { return nil }
        return { setSidebar(true) }
    }

    private func setSidebar(_ open: Bool) {
        withAnimation { sidebarOpen = open }
    }
}

/// The iPad's one sidebar and, beside it, the place chosen there (SPEC §16.1).
///
/// Two plain columns, not a `NavigationSplitView`. A split view's detail
/// column takes a navigation stack inside it for its own, and a stack that
/// had pushed a screen then did not give way: with a sync's screen showing,
/// a location's row changed what the sidebar marked and nothing else, until
/// Back was pressed; a sync chosen from Recents showed the list; and Syncs
/// chosen after that crashed in `NavigationColumnState.boundPathChange`
/// (the owner's report on 0.5.0 (306), reproduced on the iPad simulator,
/// iOS 27.3, 2026-12-28). Here the sidebar is a stack of its own and each
/// place has an ordinary stack, as on an iPhone, so a row always shows what
/// it names.
struct SidebarColumns: View {
    static let width: CGFloat = 320

    @Environment(BrowseServices.self) private var services
    @Environment(AppModel.self) private var model
    @SceneStorage("browse.sidebar.open") private var sidebarOpen = true

    var body: some View {
        HStack(spacing: 0) {
            if sidebarOpen {
                NavigationStack {
                    BrowseHomeView(pane: services.pane, sidebar: .everything)
                        .navigationTitle(Text(verbatim: "Ferry"))
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .topBarLeading) {
                                Button {
                                    setSidebar(false)
                                } label: {
                                    Label("Hide Sidebar", systemImage: "sidebar.left")
                                }
                                .accessibilityIdentifier("browse.sidebar.hide")
                            }
                            HomeToolbar(settings: true)
                        }
                        // The status strip, at the sidebar's foot (SPEC §16.1).
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            SyncStatusStrip(style: .footer)
                        }
                }
                .frame(width: Self.width)
                .transition(.move(edge: .leading))
                Divider().ignoresSafeArea()
            }
            PlaceArea(showSidebar: showSidebar)
                // With the sidebar closed, a pill in the corner, in an
                // inset: the content's last row scrolls above it.
                .safeAreaInset(edge: .bottom, alignment: .leading, spacing: 0) {
                    if !sidebarOpen {
                        SyncStatusStrip(style: .pill)
                            .padding(.leading, 16)
                            .padding(.bottom, 8)
                    }
                }
        }
        .task {
            // `-FerrySidebar open|closed`: a known state for the interface
            // tests, whatever the last window left. A person never sets it.
            switch LaunchArguments.string("FerrySidebar") {
            case "open": sidebarOpen = true
            case "closed": sidebarOpen = false
            default: break
            }
        }
        .background {
            // Keyboard shortcuts only (SPEC §22.8): the same things are
            // buttons and rows on screen.
            Group {
                Button("Show or Hide the Sidebar") { setSidebar(!sidebarOpen) }
                    .keyboardShortcut("s", modifiers: [.control, .command])
                Button("Go to Browse") { model.place = .browse }
                    .keyboardShortcut("1", modifiers: [.option, .command])
                Button("Go to Syncs") { model.place = .syncs }
                    .keyboardShortcut("2", modifiers: [.option, .command])
                Button("Go to Recents") { model.place = .recents }
                    .keyboardShortcut("3", modifiers: [.option, .command])
            }
            .opacity(0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    /// What the content's bar is given while the sidebar is closed.
    private var showSidebar: (@MainActor () -> Void)? {
        guard !sidebarOpen else { return nil }
        return { setSidebar(true) }
    }

    private func setSidebar(_ open: Bool) {
        withAnimation { sidebarOpen = open }
    }
}

/// The iPad's content beside the sidebar: the place chosen there.
///
/// A tab view with its bar hidden, and not a `switch`: a split view's
/// column adopts a navigation stack put straight into it, and one that has
/// pushed a screen does not give way to what replaces it (see `PaneArea`).
/// Inside a tab view each place keeps a stack, and a scroll position, of
/// its own, and comes back as it was left.
private struct PlaceArea: View {
    @Environment(AppModel.self) private var model
    var showSidebar: (@MainActor () -> Void)?

    var body: some View {
        @Bindable var model = model
        TabView(selection: $model.place) {
            Tab(value: Place.browse) {
                PaneArea(showSidebar: showSidebar)
                    .toolbar(.hidden, for: .tabBar)
            }
            Tab(value: Place.syncs) {
                SyncsPlace()
                    .toolbar(.hidden, for: .tabBar)
            }
            Tab(value: Place.recents) {
                RecentsPlace()
                    .toolbar(.hidden, for: .tabBar)
            }
        }
        .tabViewStyle(.tabBarOnly)
        .toolbar(.hidden, for: .navigationBar)
        .environment(\.sidebarOpener, SidebarOpener(shared: true, show: showSidebar))
        .overlay(alignment: .leading) { SidebarEdge(showSidebar: showSidebar) }
    }
}

/// A swipe in from the leading edge brings the sidebar back (SPEC §16.1).
/// The system's own does so only some of the time once the column is
/// closed for good, so this strip makes it certain. Narrow: the bar's
/// buttons begin beyond it.
private struct SidebarEdge: View {
    var showSidebar: (@MainActor () -> Void)?

    var body: some View {
        if let showSidebar {
            Color.clear
                .frame(width: 10)
                .contentShape(.rect)
                .gesture(
                    DragGesture(minimumDistance: 12).onEnded { drag in
                        if drag.translation.width > 40, abs(drag.translation.height) < 80 { showSidebar() }
                    }
                )
                .accessibilityHidden(true)
        }
    }
}

/// The panes, one or two.
///
/// A pane here is not a navigation stack. The column adopts a stack put in
/// it as its own, and once that has pushed a folder it will not give way:
/// a second pane asked for from inside a folder never appeared (found on
/// the iPad simulator, iOS 27.3), and two stacks side by side pour both
/// their bars into the column's one. So the column's bar is hidden and
/// each pane carries its own (`PaneChrome`), showing the newest of its path.
private struct PaneArea: View {
    @Environment(BrowseServices.self) private var services
    /// Set while the sidebar is closed: the first pane offers it back.
    var showSidebar: (@MainActor () -> Void)?
    @Environment(\.sidebarOpener) private var opener

    /// Whether this is one place of several, under `PlaceArea`.
    private var shared: Bool { opener.shared }

    var body: some View {
        HStack(spacing: 0) {
            PaneView(pane: services.pane, showSidebar: showSidebar)
            if let second = services.secondPane {
                Divider()
                PaneView(pane: second, closes: true)
            }
        }
        .toolbar(.hidden, for: .navigationBar)
        .overlay(alignment: .leading) {
            // Under the iPad's `PlaceArea` the strip is the area's own.
            if !shared { SidebarEdge(showSidebar: showSidebar) }
        }
    }
}

/// One pane: the folder its path ends at, under a bar of its own.
private struct PaneView: View {
    @Environment(BrowseServices.self) private var services
    @Bindable var pane: BrowsePane
    var closes = false
    var showSidebar: (@MainActor () -> Void)?

    private var chrome: PaneChrome {
        var chrome = PaneChrome(inline: true)
        chrome.showSidebar = showSidebar
        if closes {
            let services = services
            chrome.close = { services.secondPane = nil }
        }
        return chrome
    }

    var body: some View {
        top
            .environment(\.paneChrome, chrome)
            .environment(pane)
    }

    /// The newest of the pane's path; its own bar goes back.
    @ViewBuilder private var top: some View {
        switch pane.path.last {
        case .folder(let ref):
            FolderScreen(ref: ref).id(ref)
        case .archive(let ref):
            ArchiveScreen(ref: ref).id(ref)
        case nil:
            if let root = pane.root {
                FolderScreen(ref: root).id(root)
            } else {
                ContentUnavailableView {
                    Label("Choose a location", systemImage: "sidebar.left")
                } description: {
                    Text("Choose a location or a favorite from the sidebar.")
                } actions: {
                    if let showSidebar {
                        Button("Show Sidebar", action: showSidebar)
                            .buttonStyle(.borderedProminent)
                            .accessibilityIdentifier("browse.sidebar.show")
                    }
                }
            }
        }
    }
}

private struct HomeToolbar: ToolbarContent {
    /// Whether Settings is here: in the iPad's sidebar, which has no tab
    /// bar to hold it. With a tab bar, Settings is in that (SPEC §16.1).
    let settings: Bool

    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            TransfersIndicator()
        }
        if settings { SettingsButton() }
    }
}

extension View {
    /// Where Browse's routes lead. The pane is handed on by hand: what a
    /// stack pushes inside a split view's detail does not inherit it.
    func browseDestinations(pane: BrowsePane) -> some View {
        navigationDestination(for: BrowseRoute.self) { route in
            Group {
                switch route {
                // By its own identity: a stack whose path is replaced keeps
                // the screen at each depth, and without this the old
                // folder's contents stay under the new one's title (SPEC §27).
                case .folder(let ref): FolderScreen(ref: ref).id(ref)
                case .archive(let ref): ArchiveScreen(ref: ref).id(ref)
                }
            }
            .environment(pane)
        }
    }
}

#if DEBUG
    #Preview("Browse") {
        BrowseRoot().browsePreview()
    }
#endif

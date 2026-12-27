import FerryCore
import SwiftUI

/// Browse, as the space allows (SPEC §16.1): on iPhone one stack from home
/// down through folders; on iPad a sidebar of places beside the folder,
/// and optionally a second folder beside that.
struct BrowseRoot: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        Group {
            if sizeClass == .regular {
                BrowseSplit()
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
                .toolbar { HomeToolbar() }
                .browseDestinations(pane: pane)
        }
        .environment(pane)
    }
}

/// iPad: places in a sidebar, one or two panes of folders beside it.
///
/// This is the app's one sidebar (SPEC §16.1): the three places are a tab
/// bar above it, never a second sidebar. It opens and closes, by its
/// button, by a swipe from the edge and by Control Command S, and each
/// window remembers which way it was left.
private struct BrowseSplit: View {
    @Environment(BrowseServices.self) private var services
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
            BrowseHomeView(pane: services.pane, marksCurrent: true)
                .navigationTitle("Browse")
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button {
                            setSidebar(false)
                        } label: {
                            Label("Hide Sidebar", systemImage: "sidebar.left")
                        }
                        .accessibilityIdentifier("browse.sidebar.hide")
                    }
                    HomeToolbar()
                }
                // The system's own button would be a second one, and with
                // the sidebar closed it has no bar to sit in: the panes
                // carry theirs (`SidebarButton`).
                .toolbar(removing: .sidebarToggle)
        } detail: {
            PaneArea(showSidebar: showSidebar)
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
            Button("Show or Hide the Sidebar") { setSidebar(!sidebarOpen) }
                .keyboardShortcut("s", modifiers: [.control, .command])
                .opacity(0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }

    /// What the first pane's bar is given while the sidebar is closed.
    private var showSidebar: (@MainActor () -> Void)? {
        guard !sidebarOpen else { return nil }
        return { setSidebar(true) }
    }

    private func setSidebar(_ open: Bool) {
        withAnimation { sidebarOpen = open }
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
            // A swipe in from the leading edge brings the sidebar back
            // (SPEC §16.1). The system's own does so only some of the
            // time once the column is closed for good, so this strip
            // makes it certain. Narrow: the bar's buttons begin beyond it.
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
                    Label("Choose a place", systemImage: "sidebar.left")
                } description: {
                    Text("Pick a location or a favourite from the sidebar.")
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
    @Environment(AppModel.self) private var model

    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            TransfersIndicator()
        }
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

extension View {
    /// Where Browse's routes lead. The pane is handed on by hand: what a
    /// stack pushes inside a split view's detail does not inherit it.
    func browseDestinations(pane: BrowsePane) -> some View {
        navigationDestination(for: BrowseRoute.self) { route in
            Group {
                switch route {
                case .folder(let ref): FolderScreen(ref: ref)
                case .archive(let ref): ArchiveScreen(ref: ref)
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

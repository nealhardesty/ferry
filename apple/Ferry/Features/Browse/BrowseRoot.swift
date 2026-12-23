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
private struct BrowseSplit: View {
    @Environment(BrowseServices.self) private var services

    var body: some View {
        NavigationSplitView {
            BrowseHomeView(pane: services.pane, marksCurrent: true)
                .navigationTitle("Browse")
                .toolbar { HomeToolbar() }
        } detail: {
            PaneArea()
        }
        .navigationSplitViewStyle(.balanced)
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

    var body: some View {
        HStack(spacing: 0) {
            PaneView(pane: services.pane)
            if let second = services.secondPane {
                Divider()
                PaneView(pane: second, closes: true)
            }
        }
        .toolbar(.hidden, for: .navigationBar)
    }
}

/// One pane: the folder its path ends at, under a bar of its own.
private struct PaneView: View {
    @Environment(BrowseServices.self) private var services
    @Bindable var pane: BrowsePane
    var closes = false

    private var chrome: PaneChrome {
        var chrome = PaneChrome(inline: true)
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

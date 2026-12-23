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
                .browseDestinations()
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
            HStack(spacing: 0) {
                PaneView(pane: services.pane)
                if let second = services.secondPane {
                    Divider()
                    PaneView(pane: second, closes: true)
                }
            }
        }
        .navigationSplitViewStyle(.balanced)
    }
}

/// One pane: a stack of folders from a place's root.
private struct PaneView: View {
    @Environment(BrowseServices.self) private var services
    @Bindable var pane: BrowsePane
    var closes = false

    var body: some View {
        NavigationStack(path: $pane.path) {
            Group {
                if let root = pane.root {
                    FolderScreen(ref: root)
                        .id(root)
                } else {
                    ContentUnavailableView {
                        Label("Choose a place", systemImage: "sidebar.left")
                    } description: {
                        Text("Pick a location or a favourite from the sidebar.")
                    }
                }
            }
            .toolbar {
                if closes {
                    ToolbarItem(placement: .topBarLeading) {
                        Button {
                            services.secondPane = nil
                        } label: {
                            Label("Close Pane", systemImage: "xmark")
                        }
                        .accessibilityIdentifier("pane.close")
                    }
                }
            }
            .browseDestinations()
        }
        .environment(pane)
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
    /// Where Browse's routes lead.
    func browseDestinations() -> some View {
        navigationDestination(for: BrowseRoute.self) { route in
            switch route {
            case .folder(let ref): FolderScreen(ref: ref)
            case .archive(let ref): ArchiveScreen(ref: ref)
            }
        }
    }
}

#Preview("Browse") {
    BrowseRoot().browsePreview()
}

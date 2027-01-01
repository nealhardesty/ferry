import FerryCore
import SwiftUI

/// Browse in a pane (SPEC §16.1): one stack from the list of places down
/// through folders. Beside a sidebar, which is that list, the stack begins
/// at the folder that was chosen there.
struct BrowsePlace: View {
    @Environment(\.sidebarOpener) private var opener
    @Environment(\.isShortPane) private var isShortPane
    @Bindable var pane: BrowsePane
    /// A wide iPhone turned on its side, with one pane: the places stand
    /// beside the folder, and the tab bar stays.
    let isWide: Bool

    @SceneStorage("browse.sidebar.open") private var columnOpen = true

    private var hasColumn: Bool { isWide && columnOpen }
    /// The places are beside the stack, so its first folder leads back to
    /// nothing.
    private var isBeside: Bool { opener.shared || hasColumn }

    /// The pane keeps its root apart from the folders above it; a stack
    /// wants them as one.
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
        // The stack stands at one place in the code whether or not there
        // is a column beside it: a phone that is turned keeps it.
        HStack(spacing: 0) {
            if hasColumn {
                NavigationStack {
                    BrowseHomeView(pane: pane, sidebar: .browse)
                        .navigationTitle("Browse")
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .topBarLeading) {
                                Button {
                                    withAnimation { columnOpen = false }
                                } label: {
                                    Label("Hide Sidebar", systemImage: "sidebar.left")
                                }
                                .accessibilityIdentifier("browse.sidebar.hide")
                            }
                            HomeToolbar(settings: false)
                        }
                }
                .frame(width: WindowView.sidebarWidth)
                Divider().ignoresSafeArea()
            }
            NavigationStack(path: path) {
                Group {
                    if isBeside {
                        ChooseAPlace()
                    } else {
                        BrowseHomeView(pane: pane)
                            .modifier(ShortList())
                            .navigationTitle("Browse")
                            .navigationBarTitleDisplayMode(isShortPane ? .inline : .automatic)
                            .toolbar { HomeToolbar(settings: false) }
                    }
                }
                .browseDestinations(pane: pane, isBeside: isBeside)
            }
            .environment(\.sidebarOpener, isWide && !columnOpen ? columnOpener : opener)
            .overlay(alignment: .leading) {
                if isWide, !columnOpen { SidebarEdge { withAnimation { columnOpen = true } } }
            }
        }
    }

    private var columnOpener: SidebarOpener {
        SidebarOpener(shared: false, show: { withAnimation { columnOpen = true } })
    }
}

/// A swipe in from the leading edge brings the sidebar back (SPEC §16.1).
/// The system's own does so only some of the time once the column is
/// closed for good, so this strip makes it certain. Narrow: the bar's
/// buttons begin beyond it.
struct SidebarEdge: View {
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

/// Beside the list of places, before one is chosen.
private struct ChooseAPlace: View {
    @Environment(\.sidebarOpener) private var opener

    var body: some View {
        ContentUnavailableView {
            Label("Choose a location", systemImage: "sidebar.left")
        } description: {
            Text("Choose a location or a favorite from the sidebar.")
        } actions: {
            if let show = opener.show {
                Button("Show Sidebar", action: show)
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("browse.sidebar.show")
            }
        }
    }
}

/// The controls at the top of the list of places.
struct HomeToolbar: ToolbarContent {
    /// Whether Settings is here: in the iPad's sidebar, which has no tab
    /// bar to hold it. With a tab bar, Settings is in that (SPEC §16.1).
    let settings: Bool

    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            TransfersIndicator()
        }
        ToolbarItem(placement: .topBarTrailing) { PanesButton() }
        if settings { SettingsButton() }
    }
}

extension View {
    /// Where Browse's routes lead.
    /// - Parameter isBeside: the list of places is beside the stack, so
    ///   that the first folder has nothing to go back to.
    func browseDestinations(pane: BrowsePane, isBeside: Bool) -> some View {
        navigationDestination(for: BrowseRoute.self) { route in
            Group {
                switch route {
                // By its own identity: a stack whose path is replaced keeps
                // the screen at each depth, and without this the old
                // folder's contents stay under the new one's title (SPEC §27).
                case .folder(let ref):
                    FolderScreen(ref: ref).id(ref)
                        .navigationBarBackButtonHidden(isBeside && ref == pane.root)
                case .archive(let ref): ArchiveScreen(ref: ref).id(ref)
                case .terminal(let id): TerminalScreen(id: id).id(id)
                }
            }
            .environment(pane)
        }
    }
}

#if DEBUG
    #Preview("Browse") {
        RootView().environment(AppModel(core: PreviewCore()))
    }
#endif

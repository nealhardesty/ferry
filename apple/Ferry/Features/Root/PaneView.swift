import FerryCore
import SwiftUI

/// One pane: a whole Ferry (SPEC §16.1). Its three places, each with a
/// stack of its own that is kept as it was left.
///
/// A tab view whose bar is hidden, and not a `switch`: each place keeps its
/// stack and its scroll position. The bar that is seen is the window's.
struct PaneView: View {
    @Environment(PaneDeck.self) private var deck
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Bindable var pane: BrowsePane
    /// What the window's bar and strip lie over at the pane's foot.
    let foot: CGFloat
    /// What it has for itself, inside the screen's edges.
    let room: CGSize
    /// It has little height, the keyboard left out of it: a bar that is
    /// laid out anew when the keyboard comes takes the search's focus away.
    let isShort: Bool
    /// The other pane does not have all the room.
    let isShown: Bool
    let opener: SidebarOpener

    var body: some View {
        TabView(selection: $pane.place) {
            Tab(value: Place.browse) {
                BrowsePlace(pane: pane, isWide: room.width >= 640 && !opener.shared)
                    .keepsClear(foot: foot, unseen: unseen)
                    .toolbar(.hidden, for: .tabBar)
            }
            Tab(value: Place.syncs) {
                SyncsPlace(pane: pane)
                    .keepsClear(foot: foot, unseen: unseen)
                    .toolbar(.hidden, for: .tabBar)
            }
            Tab(value: Place.recents) {
                RecentsPlace()
                    .keepsClear(foot: foot, unseen: unseen)
                    .toolbar(.hidden, for: .tabBar)
            }
        }
        .tabViewStyle(.tabBarOnly)
        // Half an iPad is as wide as a phone, and is laid out as one.
        .environment(\.horizontalSizeClass, room.width < 640 ? .compact : sizeClass)
        .environment(\.isShortPane, isShort)
        .environment(\.sidebarOpener, opener)
        .environment(pane)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(verbatim: name))
        .accessibilityIdentifier("pane.\(pane.id.rawValue)")
        // Under a file there is nothing to find.
        .accessibilityHidden(pane.isCovered)
    }

    private var unseen: Bool { pane.isCovered || !isShown }

    private var name: String {
        guard deck.hasTwo else { return "" }
        return deck.order.first == pane.id ? String(localized: "First Pane") : String(localized: "Second Pane")
    }
}

/// What is shown over a pane's places: the file or the larger screen that
/// is open in it.
struct PaneCover: View {
    @Environment(AppModel.self) private var app
    @Environment(PaneDeck.self) private var deck
    @Environment(SetupSession.self) private var setup
    @Environment(BrowseServices.self) private var services
    @Environment(SyncsSession.self) private var syncs
    @Environment(GitSession.self) private var git
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Bindable var pane: BrowsePane
    let foot: CGFloat
    let room: CGSize

    var body: some View {
        ZStack {
            if let request = pane.viewer {
                ViewerScreen(request: request, foot: foot) { withAnimation { pane.viewer = nil } }
                    .id(request.id)
                    .background(Color(uiColor: .systemBackground), ignoresSafeAreaEdges: .all)
                    .accessibilityHidden(pane.sheet != nil)
                    .transition(.move(edge: .bottom))
            }
            PanePresenter(id: pane.sheet?.id, foot: foot, content: sheet) {
                let open = pane.sheet
                pane.sheet = nil
                open?.closed()
            }
            .ignoresSafeArea()
            .allowsHitTesting(pane.sheet != nil)
            .accessibilityHidden(pane.sheet == nil)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .clipped()
        .environment(\.horizontalSizeClass, room.width < 640 ? .compact : sizeClass)
        .environment(pane)
        .allowsHitTesting(pane.isCovered)
        // Empty, it would still be what VoiceOver finds under a finger.
        .accessibilityHidden(!pane.isCovered)
        .confirmationDialog(
            "Close the form that is open?",
            isPresented: Binding(get: { pane.askingToLeave != nil }, set: { if !$0 { pane.askingToLeave = nil } }),
            titleVisibility: .visible, presenting: pane.askingToLeave
        ) { request in
            Button("Close It", role: .destructive) { request.go() }
            Button("Keep It Open", role: .cancel) {}
        } message: { _ in
            Text("What was filled in is lost.")
        }
    }

    /// UIKit presents it, and hands on none of SwiftUI's environment.
    private var sheet: AnyView {
        guard let request = pane.sheet else { return AnyView(EmptyView()) }
        return AnyView(
            request.content
                .background(Color(uiColor: .systemGroupedBackground), ignoresSafeAreaEdges: .all)
                .environment(\.horizontalSizeClass, room.width < 640 ? .compact : sizeClass)
                .setupBridge(setup)
                .environment(pane)
                .environment(git)
                .environment(syncs)
                .environment(services)
                .environment(setup)
                .environment(deck)
                .environment(app)
                .tint(setup.settings.accent))
    }
}

/// Two panes or one, from a menu: a folder's, a file's.
struct PaneMenuItems: View {
    @Environment(PaneDeck.self) private var deck
    let pane: BrowsePane

    var body: some View {
        if deck.hasTwo {
            Button {
                PaneMoves(deck: deck).close(pane.id)
            } label: {
                Label("Close This Pane", systemImage: "xmark.rectangle")
            }
        } else {
            Button {
                PaneMoves(deck: deck).showTwo(from: pane)
            } label: {
                Label("Show Two Panes", systemImage: "rectangle.split.2x1")
            }
        }
    }
}

/// Two panes or one, at the top of the list of places.
struct PanesButton: View {
    @Environment(PaneDeck.self) private var deck

    var body: some View {
        Button {
            PaneMoves(deck: deck).oneOrTwo()
        } label: {
            if deck.hasTwo {
                Label("Show One Pane", systemImage: "rectangle")
            } else {
                Label("Show Two Panes", systemImage: "rectangle.split.2x1")
            }
        }
        .accessibilityIdentifier("panes.toggle")
    }
}

/// Less room between the groups of a list, in a pane that has little height.
struct ShortList: ViewModifier {
    @Environment(\.isShortPane) private var isShortPane

    func body(content: Content) -> some View {
        content
            .listSectionSpacing(isShortPane ? .compact : .default)
            .contentMargins(.top, isShortPane ? 4 : nil, for: .scrollContent)
    }
}

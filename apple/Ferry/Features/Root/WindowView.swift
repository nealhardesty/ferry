import FerryCore
import SwiftUI

/// What a window holds (SPEC §16.1): the sidebar or the tab bar, and one or
/// two panes, each a whole Ferry.
///
/// Each part stands at one place in this view, whatever the size of the
/// window and the way the panes are arranged. Turning, resizing, swapping,
/// enlarging and dragging the divider move a part and never make it anew,
/// so a film plays on and a list stays where it was. A pane that waits is
/// kept too, and only not shown. Keep it so.
struct WindowView: View {
    static let sidebarWidth: CGFloat = 320
    /// The system's tab bar, above the screen's own edge.
    static let barHeight: CGFloat = 49

    @Environment(AppModel.self) private var model
    @Environment(BrowseServices.self) private var services
    @Environment(PaneDeck.self) private var deck
    @Environment(SyncsSession.self) private var syncs
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.dynamicTypeSize) private var typeSize
    @SceneStorage("browse.sidebar.open") private var sidebarOpen = true
    @State private var keyboard: CGFloat = 0

    /// An iPad's window that is wide enough for one has the sidebar, with
    /// every place in it, and no tab bar.
    private var hasSidebar: Bool {
        UIDevice.current.userInterfaceIdiom == .pad && sizeClass == .regular
    }

    var body: some View {
        GeometryReader { window in
            let plan = WindowPlan(given(window))
            parts(plan, still: still(window))
                .ignoresSafeArea()
                .onChange(of: plan, initial: true) { _, plan in deck.plan = plan }
                .onChange(of: window.size, initial: true) { _, size in deck.isTall = size.height > size.width }
        }
        // The panes make room for the keyboard themselves (`WindowPlan`).
        .ignoresSafeArea(.keyboard)
        .background(Color(uiColor: .systemBackground), ignoresSafeAreaEdges: .all)
        .onKeyboardHeight { height in withAnimation(.easeOut(duration: 0.25)) { keyboard = height } }
        .watchesPanes(deck)
        .background { WindowShortcuts(setSidebar: hasSidebar ? { setSidebar(!sidebarOpen) } : nil) }
        .onAppear {
            DragBridge.set(services.core)
            // `-FerryWindows 2`: a second window beside this one, for the
            // test of two; `1` closes it again.
            let app = UIApplication.shared
            switch LaunchArguments.string("FerryWindows") {
            case "2" where app.connectedScenes.count == 1:
                app.activateSceneSession(for: UISceneSessionActivationRequest())
            case "1":
                let here = app.connectedScenes.first?.session
                for session in app.openSessions where session != here {
                    app.requestSceneSessionDestruction(session, options: nil)
                }
            default: break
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
    }

    private func setSidebar(_ open: Bool) {
        withAnimation { sidebarOpen = open }
    }

    // MARK: Where things stand

    /// A pane that reaches the foot of the window and wants it for itself:
    /// its selection's actions, or a picture alone on the screen. With two,
    /// also a file, once no pane at the foot shows anything else: the bar
    /// serves both, so half of it is never behind a film.
    private var barIsAway: Bool {
        if !deck.showsBoth { return deck.inUse.hidesBar }
        if deck.plan.arrangement == .stacked, let last = deck.order.last {
            return deck[last].hidesBar || deck[last].viewer != nil
        }
        return deck.order.contains { deck[$0].hidesBar } || deck.order.allSatisfy { deck[$0].viewer != nil }
    }

    private var showsBar: Bool { !hasSidebar && !barIsAway }
    private var stripIsUp: Bool { SyncStatusStrip.isShown(syncs) }

    /// Under this height a pane's bar gives way to its rows. Large letters
    /// need half as much again.
    private var shortBelow: CGFloat { typeSize.isAccessibilitySize ? 720 : 480 }

    /// The plan without what comes and goes by itself: how a pane's bar is
    /// laid out must not change under the hand of someone who types.
    private func still(_ window: GeometryProxy) -> WindowPlan {
        var given = given(window)
        given.keyboard = 0
        given.strip = 0
        given.bar = hasSidebar ? 0 : Self.barHeight
        return WindowPlan(given)
    }

    private func given(_ window: GeometryProxy) -> WindowPlan.Given {
        let edges = window.safeAreaInsets
        var given = WindowPlan.Given(
            size: CGSize(
                width: window.size.width + edges.leading + edges.trailing,
                height: window.size.height + edges.top + edges.bottom),
            top: edges.top, leading: edges.leading, bottom: edges.bottom, trailing: edges.trailing)
        given.sidebar = hasSidebar && sidebarOpen ? Self.sidebarWidth : 0
        given.bar = showsBar ? Self.barHeight : 0
        if stripIsUp, showsBar || (hasSidebar && !sidebarOpen) { given.strip = SyncStatusStrip.accessoryHeight }
        given.keyboard = keyboard
        given.hasTwo = deck.hasTwo
        given.enlarged = deck.enlarged
        given.split = deck.split
        given.sideShare = deck.share(of: .side)
        given.stackedShare = deck.share(of: .stacked)
        return given
    }

    private func parts(_ plan: WindowPlan, still: WindowPlan) -> some View {
        WindowParts {
            if hasSidebar, sidebarOpen {
                sidebar
                    .slot(CGRect(x: 0, y: 0, width: Self.sidebarWidth, height: plan.cover.height))
                    .accessibilityHidden(isCovered(plan))
                    .transition(.move(edge: .leading))
            }
            ForEach(PaneID.allCases, id: \.self) { id in
                if deck.order.contains(id) {
                    let isFirst = deck.order.first == id
                    let shown = plan.arrangement != .one || id == deck.active
                    let pane = deck[id]
                    PaneView(
                        pane: pane, foot: isFirst ? plan.firstFoot : plan.secondFoot,
                        room: plan.room(first: isFirst),
                        isShort: deck.hasTwo && still.room(first: isFirst).height < shortBelow,
                        opener: opener(isFirst: isFirst || plan.arrangement != .side, plan)
                    )
                    .modifier(PaneShown(shown: shown))
                    .slot(isFirst ? plan.first : plan.second)
                }
            }
            if hasSidebar, !sidebarOpen {
                // With the sidebar closed, a pill in the corner: the
                // content's last row scrolls above it.
                SyncStatusStrip(style: .pill)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
                    .padding(.leading, 16)
                    .padding(.bottom, 28)
                    .slot(
                        CGRect(
                            x: 0, y: plan.cover.height - 100, width: min(400, plan.cover.width),
                            height: stripIsUp && plan.waiting == nil ? 100 : 0)
                    )
                    .accessibilityHidden(isCovered(plan))
            }
            if hasSidebar, !sidebarOpen {
                SidebarEdge { setSidebar(true) }
                    .slot(CGRect(x: 0, y: 0, width: 24, height: plan.cover.height))
                    .accessibilityHidden(true)
            }
            if let waiting = plan.waiting {
                WaitingPane()
                    .slot(waiting)
                    .transition(.opacity)
            }
            if showsBar {
                WindowBar()
                    .slot(barSlot(plan))
                    .accessibilityHidden(isCovered(plan))
                    .transition(.move(edge: .bottom))
                    .zIndex(1)
            }
            // A file covers its pane, or, with one pane, the window.
            ForEach(PaneID.allCases, id: \.self) { id in
                if deck.order.contains(id) {
                    let isFirst = deck.order.first == id
                    let alone = !deck.hasTwo
                    PaneCover(
                        pane: deck[id], foot: alone ? 0 : isFirst ? plan.firstFoot : plan.secondFoot,
                        room: alone ? plan.cover.size : plan.room(first: isFirst)
                    )
                    .modifier(PaneShown(shown: plan.arrangement != .one || id == deck.active))
                    .slot(alone ? plan.cover : isFirst ? plan.first : plan.second)
                    // Under the tab bar while the bar serves two.
                    .zIndex(alone ? 2 : 0.5)
                }
            }
            // The line along the top of the pane in use. A part of its own:
            // within a pane it was an element without a name.
            if plan.arrangement != .one {
                Rectangle()
                    .fill(.tint)
                    .slot(plan.mark(first: deck.order.first == deck.active))
                    .zIndex(1.5)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            if let divider = plan.divider {
                PaneDivider(plan: plan)
                    // Thin to look at and wide to take hold of.
                    .slot(
                        plan.arrangement == .side
                            ? divider.insetBy(dx: -16, dy: 0) : divider.insetBy(dx: 0, dy: -16)
                    )
                    .zIndex(3)
            }
        }
    }

    /// Whether one pane's file covers the whole window.
    private func isCovered(_ plan: WindowPlan) -> Bool { !deck.hasTwo && deck.inUse.isCovered }

    private func barSlot(_ plan: WindowPlan) -> CGRect {
        let bottom = plan.cover.height
        // The screen's own edge, and the strip while it is there. No more
        // than that: what is under this rectangle takes no touch.
        let height = Self.barHeight + edge(plan) + (stripIsUp ? SyncStatusStrip.accessoryHeight : 0)
        return CGRect(x: 0, y: bottom - height, width: plan.cover.width, height: height)
    }

    private func edge(_ plan: WindowPlan) -> CGFloat { plan.edge }

    private func opener(isFirst: Bool, _ plan: WindowPlan) -> SidebarOpener {
        let closed = hasSidebar && !sidebarOpen
        // Stacked, the upper pane's bar is the one at the window's corner.
        var opener = SidebarOpener(shared: hasSidebar)
        if closed, isFirst { opener.show = { setSidebar(true) } }
        return opener
    }

    private var sidebar: some View {
        NavigationStack {
            BrowseHomeView(pane: deck.inUse, sidebar: .everything)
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
        // In a stack, or it lies across the middle instead of standing here.
        .overlay(alignment: .trailing) { HStack(spacing: 0) { Divider() }.ignoresSafeArea() }
    }
}

// MARK: The layout

private struct SlotKey: LayoutValueKey {
    static let defaultValue = CGRect.zero
}

extension View {
    /// Where a part of the window stands.
    fileprivate func slot(_ rect: CGRect) -> some View {
        layoutValue(key: SlotKey.self, value: rect)
    }
}

/// Puts each part where `WindowPlan` says. One layout for all of them, so
/// that a part that moves is the same part.
private struct WindowParts: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for part in subviews {
            let slot = part[SlotKey.self]
            part.place(
                at: CGPoint(x: bounds.minX + slot.minX, y: bounds.minY + slot.minY),
                proposal: ProposedViewSize(slot.size))
        }
    }
}

/// A pane that waits is there and is not shown.
private struct PaneShown: ViewModifier {
    let shown: Bool

    func body(content: Content) -> some View {
        content
            .opacity(shown ? 1 : 0)
            .allowsHitTesting(shown)
            .accessibilityHidden(!shown)
    }
}

// MARK: The tab bar

/// An iPhone's one tab bar, over whatever panes there are: it shows and
/// changes the place of the pane in use.
///
/// It is the system's own, with nothing in its tabs: the panes lie behind
/// it. The status strip is docked to it by the system (SPEC §16.1).
private struct WindowBar: View {
    @Environment(AppModel.self) private var model
    @Environment(PaneDeck.self) private var deck
    @Environment(SyncsSession.self) private var syncs

    private enum Slot: Hashable {
        case place(Place)
        case settings
    }

    /// What the Syncs tab's badge counts: only what needs the person, an
    /// approval or a conflict. A run under way changes the icon instead.
    private var needsThePerson: Int {
        syncs.syncs.filter { syncs.status(of: $0) == .needsApproval }.count + Int(syncs.openConflicts)
    }

    private func symbol(_ place: Place) -> String {
        place == .syncs && !syncs.stripRuns.isEmpty ? "arrow.triangle.2.circlepath.circle.fill" : place.symbol
    }

    private var chosen: Binding<Slot> {
        Binding {
            .place(deck.inUse.place)
        } set: { slot in
            switch slot {
            case .place(let place):
                let pane = deck.inUse
                pane.leave {
                    // The tab of the place that shows goes to its top.
                    if pane.place == place { pane.toTop() } else { pane.place = place }
                }
            // Not a place: it presents Settings, and what was showing stays.
            case .settings: model.showsSettings = true
            }
        }
    }

    var body: some View {
        TabView(selection: chosen) {
            ForEach(Place.allCases) { place in
                Tab(value: Slot.place(place)) {
                    ClearTab()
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
            Tab(value: Slot.settings, role: .prominent) {
                ClearTab()
            } label: {
                Label("Settings", systemImage: "gearshape")
            }
            .accessibilityIdentifier("root.settings")
        }
        .tabViewStyle(.tabBarOnly)
        .tabViewBottomAccessory(isEnabled: SyncStatusStrip.isShown(syncs)) {
            SyncStatusStrip(style: .accessory)
        }
    }
}

/// Nothing, and see-through: the system gives each tab a ground of its own.
private struct ClearTab: View {
    var body: some View {
        Color.clear.background(Ground()).accessibilityHidden(true)
    }

    private struct Ground: UIViewRepresentable {
        final class Finder: UIView {
            override func didMoveToWindow() {
                super.didMoveToWindow()
                // Once the tab's own views stand above this one.
                DispatchQueue.main.async { [weak self] in
                    var view: UIView? = self
                    while let here = view, !(here is UIWindow) {
                        here.backgroundColor = .clear
                        if here.next is UITabBarController { return }
                        view = here.superview
                    }
                }
            }
        }

        func makeUIView(context: Context) -> Finder {
            let view = Finder()
            view.isUserInteractionEnabled = false
            return view
        }

        func updateUIView(_ view: Finder, context: Context) {}
    }
}

// MARK: Keys

/// Keyboard shortcuts only (SPEC §22.8): the same things are buttons, rows
/// and menus on screen.
private struct WindowShortcuts: View {
    @Environment(PaneDeck.self) private var deck
    let setSidebar: (() -> Void)?

    private func go(_ place: Place) {
        let pane = deck.inUse
        pane.leave { pane.place = place }
    }

    var body: some View {
        Group {
            if let setSidebar {
                Button("Show or Hide the Sidebar", action: setSidebar)
                    .keyboardShortcut("s", modifiers: [.control, .command])
            }
            Button("Go to Browse") { go(.browse) }
                .keyboardShortcut("1", modifiers: [.option, .command])
            Button("Go to Syncs") { go(.syncs) }
                .keyboardShortcut("2", modifiers: [.option, .command])
            Button("Go to Recents") { go(.recents) }
                .keyboardShortcut("3", modifiers: [.option, .command])
            Button("One Pane or Two") { PaneMoves(deck: deck).oneOrTwo() }
                .keyboardShortcut("p", modifiers: [.control, .command])
            Button("Go to the Other Pane") { PaneMoves(deck: deck).other() }
                .keyboardShortcut("o", modifiers: [.control, .command])
            Button("Enlarge This Pane or Show Both") { PaneMoves(deck: deck).enlarge(!deck.enlarged) }
                .keyboardShortcut("e", modifiers: [.control, .command])
        }
        .opacity(0)
        .allowsHitTesting(false)
        .takesNoRoom()
    }
}

import CoreGraphics
import Foundation
import Observation

/// Which of a window's two panes: a name for the pane itself, and not for
/// the side it stands on, which changes when they are swapped.
enum PaneID: String, Codable, CaseIterable, Sendable {
    case main
    case second

    var other: PaneID { self == .main ? .second : .main }
}

/// The panes of one window (SPEC §16.1, "Two panes"): which there are, in
/// what order, which is in use, and how they share the room.
///
/// Each pane is a whole Ferry with a way back of its own (`BrowsePane`).
/// What a window has once, the sidebar or the tab bar, a link, the status
/// strip, works on the pane **in use**. A screen inside a pane does not ask
/// which that is: it takes its own pane from the environment, since the
/// other one may be in use by the time it matters.
@MainActor
@Observable
final class PaneDeck {
    let main = BrowsePane(id: .main)
    let second = BrowsePane(id: .second)
    @ObservationIgnored private let defaults: UserDefaults

    /// The panes that are shown, as they stand: from the leading edge or
    /// from the top.
    private(set) var order: [PaneID] = [.main]
    /// The pane in use: the one last touched, or with the keyboard's or
    /// VoiceOver's focus.
    private(set) var active: PaneID = .main
    /// The pane in use has all the room, and the other waits as it is.
    private(set) var enlarged = false

    /// Locations a folder of which was seen to take nothing.
    var readOnly: Set<Int64> = []
    /// Where everything stands, written by the window's layout.
    var plan = WindowPlan(WindowPlan.Given(size: .zero))
    /// A window higher than it is wide. How two panes stand is remembered
    /// for each kind.
    var isTall = true

    private var splits: [Bool: PaneSplit] = [:]
    private var shares: [PaneArrangement: CGFloat] = [:]

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        for tall in [true, false] {
            splits[tall] = defaults.string(forKey: Self.splitKey(tall)).flatMap(PaneSplit.init(rawValue:))
        }
        for way in [PaneArrangement.side, .stacked] {
            shares[way] = (defaults.object(forKey: Self.shareKey(way)) as? Double).map { CGFloat($0) }
        }
    }

    var hasTwo: Bool { order.count == 2 }
    /// The pane in use.
    var inUse: BrowsePane { self[active] }
    /// The pane that waits, or stands beside the one in use.
    var beside: BrowsePane? { hasTwo ? self[active.other] : nil }
    /// Both are on the screen.
    var showsBoth: Bool { plan.arrangement != .one }

    /// The pane at a point of the window, when a point is in one that shows.
    func pane(at point: CGPoint) -> PaneID? {
        guard showsBoth, let last = order.last else { return nil }
        if plan.first.contains(point) { return order.first }
        return plan.second.contains(point) ? last : nil
    }

    subscript(id: PaneID) -> BrowsePane { id == .main ? main : second }

    func other(than pane: BrowsePane) -> BrowsePane? {
        hasTwo ? self[pane.id.other] : nil
    }

    func isShown(_ id: PaneID) -> Bool {
        order.contains(id) && (showsBoth || id == active)
    }

    // MARK: What a person does with them

    func use(_ id: PaneID) {
        guard order.contains(id), active != id else { return }
        active = id
    }

    /// Goes to the other pane, or brings it back.
    func useOther() {
        guard hasTwo else { return }
        active = active.other
    }

    /// A second pane, which begins at the folder `from` is in and is then
    /// the one in use. Something else to show there is given to `then`.
    @discardableResult
    func openOther(from: BrowsePane? = nil, then show: ((BrowsePane) -> Void)? = nil) -> BrowsePane {
        let from = from ?? inUse
        let next = self[from.id.other]
        enlarged = false
        if !hasTwo {
            next.begin(like: from)
            order.append(next.id)
        }
        active = next.id
        show?(next)
        return next
    }

    /// Closes a pane; the one that is left has all the room. What the
    /// closed one had open is over.
    func close(_ id: PaneID) {
        guard hasTwo, order.contains(id) else { return }
        enlarged = false
        order.removeAll { $0 == id }
        active = id.other
        self[id].clear()
    }

    func swap() { order.reverse() }

    func enlarge(_ on: Bool) { enlarged = on && hasTwo }

    /// Both again, or, in a window with no room for both, the other one.
    func bringBack() {
        if plan.fitsTwo { enlarged = false } else { useOther() }
    }

    // MARK: How they stand

    var split: PaneSplit { splits[isTall] ?? .automatic }

    func choose(_ split: PaneSplit) {
        splits[isTall] = split
        enlarged = false
        defaults.set(split.rawValue, forKey: Self.splitKey(isTall))
    }

    func share(of way: PaneArrangement) -> CGFloat { shares[way] ?? 0.5 }

    /// - Parameter done: false while the divider is still being dragged.
    func setShare(_ share: CGFloat, of way: PaneArrangement, done: Bool) {
        guard way != .one else { return }
        shares[way] = share
        if done { defaults.set(Double(share), forKey: Self.shareKey(way)) }
    }

    private static func splitKey(_ tall: Bool) -> String { tall ? "FerryPaneSplitTall" : "FerryPaneSplitWide" }
    private static func shareKey(_ way: PaneArrangement) -> String { "FerryPaneShare-\(way.rawValue)" }

    // MARK: Across launches

    /// The panes there were, in their order, for a window that opens again.
    func restore(order wanted: [PaneID], active: PaneID?) {
        var seen: [PaneID] = []
        for id in wanted where !seen.contains(id) { seen.append(id) }
        guard let first = seen.first else { return }
        order = seen
        self.active = active.flatMap { seen.contains($0) ? $0 : nil } ?? first
        enlarged = false
    }
}

import CoreGraphics

/// Where everything in a window stands (SPEC §16.1): the sidebar or the tab
/// bar, one or two panes, and what is between them. Arithmetic only, in the
/// window's own points from its top leading corner.
struct WindowPlan: Equatable, Sendable {
    /// What the window is, and what was chosen in it.
    struct Given: Equatable, Sendable {
        /// The whole window, its edges included.
        var size: CGSize
        /// What the screen's edges take.
        var top: CGFloat = 0
        var leading: CGFloat = 0
        var bottom: CGFloat = 0
        var trailing: CGFloat = 0
        /// The sidebar's width while it is open.
        var sidebar: CGFloat = 0
        /// The tab bar's height above the screen's edge, while there is one.
        var bar: CGFloat = 0
        /// The room of what floats at the foot: the status strip. It comes
        /// and goes with a sync, so it moves no divider and no pane.
        var strip: CGFloat = 0
        /// How much of the window the keyboard covers.
        var keyboard: CGFloat = 0
        var hasTwo = false
        var enlarged = false
        var split = PaneSplit.automatic
        var sideShare: CGFloat = 0.5
        var stackedShare: CGFloat = 0.5
    }

    private(set) var arrangement = PaneArrangement.one
    /// Whether both would fit, with neither enlarged and no keyboard.
    private(set) var fitsTwo = false
    /// The first pane, or the only one shown.
    private(set) var first = CGRect.zero
    /// The second; where only one is shown, the same place, behind it.
    private(set) var second = CGRect.zero
    private(set) var divider: CGRect?
    /// The row at the foot that names the pane that waits, down to the
    /// window's edge: the tab bar lies over its lower part.
    private(set) var waiting: CGRect?
    /// What a file covers that is shown with one pane: the whole window.
    private(set) var cover = CGRect.zero
    /// What the bar and the strip lie over at the foot of each pane, beyond
    /// the screen's own edge: its rows end above that.
    private(set) var firstFoot: CGFloat = 0
    private(set) var secondFoot: CGFloat = 0
    /// Both panes' room along the way they share, and where it begins.
    private(set) var whole: CGFloat = 0
    private(set) var begins: CGFloat = 0
    /// What the screen takes at the top and at the foot.
    private(set) var top: CGFloat = 0
    private(set) var edge: CGFloat = 0

    /// The height of the row that names the pane that waits.
    static let waitingRow: CGFloat = 44

    init(_ given: Given) {
        let size = given.size
        let across = size.width - given.sidebar
        // Beside a sidebar the screen's leading edge is the sidebar's matter.
        let leading = given.sidebar > 0 ? 0 : given.leading
        let foot = given.bar + given.strip
        cover = CGRect(origin: .zero, size: size)
        top = given.top
        edge = given.bottom

        func room(keyboard: CGFloat) -> CGSize {
            CGSize(
                width: max(0, across - leading - given.trailing),
                height: max(0, size.height - given.top - max(keyboard, given.bottom + given.bar)))
        }
        let calm = PanePlan.arrangement(in: room(keyboard: 0), split: given.split)
        fitsTwo = calm != .one
        // Beside each other the keyboard takes the same from both, and one
        // pane alone would not have more of what it takes.
        let usable = room(keyboard: calm == .stacked ? given.keyboard : 0)
        let fits =
            calm == .stacked
            ? usable.height >= PanePlan.lowest * 2 + PanePlan.divider : fitsTwo

        guard given.hasTwo, !given.enlarged, fits else {
            var only = CGRect(x: given.sidebar, y: 0, width: across, height: size.height)
            if given.hasTwo {
                let edge = max(given.keyboard, given.bottom + foot)
                let row = max(0, size.height - edge - Self.waitingRow)
                waiting = CGRect(x: given.sidebar, y: row, width: across, height: size.height - row)
                only.size.height = row
            } else {
                firstFoot = foot
                secondFoot = foot
            }
            first = only
            second = only
            return
        }

        arrangement = calm
        let line = PanePlan.divider
        if calm == .side {
            let plan = PanePlan.of(usable, split: .side, share: given.sideShare)
            begins = given.sidebar + leading
            whole = usable.width
            let edge = begins + plan.first
            first = CGRect(x: given.sidebar, y: 0, width: edge - given.sidebar, height: size.height)
            second = CGRect(x: edge + line, y: 0, width: size.width - edge - line, height: size.height)
            divider = CGRect(x: edge, y: 0, width: line, height: size.height)
            firstFoot = foot
            secondFoot = foot
        } else {
            // Automatic may have come to this, so it is said outright.
            let plan = PanePlan.of(usable, split: .stacked, share: given.stackedShare)
            begins = given.top
            whole = usable.height
            let edge = begins + plan.first
            first = CGRect(x: given.sidebar, y: 0, width: across, height: edge)
            second = CGRect(
                x: given.sidebar, y: edge + line, width: across,
                height: size.height - given.keyboard - edge - line)
            divider = CGRect(x: given.sidebar, y: edge, width: across, height: line)
            secondFoot = given.keyboard > 0 ? 0 : foot
        }
    }

    /// What a pane has for itself: without the status bar, the tab bar and
    /// what else lies over it.
    func room(first isFirst: Bool) -> CGSize {
        let pane = isFirst ? first : second
        let foot = isFirst ? firstFoot : secondFoot
        let above = pane.minY == 0 ? top : 0
        let below = pane.maxY >= cover.maxY ? edge + foot : 0
        return CGSize(width: pane.width, height: max(0, pane.height - above - below))
    }

    /// The line that marks a pane as the one in use: along its top, and
    /// under the status bar where that lies over the pane, a little above
    /// where the bar's round buttons begin.
    func mark(first isFirst: Bool) -> CGRect {
        let pane = isFirst ? first : second
        return CGRect(x: pane.minX, y: pane.minY == 0 ? max(0, top - 5) : pane.minY, width: pane.width, height: 3)
    }

    /// The share the first pane has once the divider's middle is dragged here.
    func share(dividerAt place: CGFloat) -> CGFloat {
        PanePlan.share(first: place - PanePlan.divider / 2 - begins, of: whole)
    }
}

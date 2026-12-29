import CoreGraphics

/// How two panes stand: chosen by the person, or left to the window.
enum PaneSplit: String, Codable, CaseIterable, Sendable {
    case automatic
    case side
    case stacked
}

/// What two panes make of the room they have.
enum PaneArrangement: String, Codable, Sendable {
    /// One pane has it all: there is only one, or the other waits behind it.
    case one
    case side
    case stacked
}

/// How two panes share the room beside the sidebar, or above an iPhone's
/// tab bar (SPEC §16.1). Where neither way leaves both of them usable, and
/// while the keyboard takes the room, the pane in use has it all and the
/// other waits as it is.
///
/// Arithmetic only, so that it can be tested apart from any view. All of it
/// in points, and none of the room counts what the screen's edges take: the
/// status bar, the camera's side of an iPhone turned over, the tab bar.
struct PanePlan: Equatable, Sendable {
    var arrangement: PaneArrangement
    /// The first pane's length along the direction the two share.
    var first: CGFloat

    /// Side by side: the narrowest window an iPad gives an app, which every
    /// screen of Ferry is already made for.
    static let narrowest: CGFloat = 320
    /// One above the other: a navigation bar, the path, and three rows.
    /// Android's 220 is as many rows in dp, with lower bars.
    static let lowest: CGFloat = 280
    /// The divider. It is taken hold of over a wider strip than this.
    static let divider: CGFloat = 12

    static let one = PanePlan(arrangement: .one, first: 0)

    /// Which way they stand: as chosen when it fits, or else the way that does.
    static func arrangement(in room: CGSize, split: PaneSplit) -> PaneArrangement {
        let side = room.width >= narrowest * 2 + divider
        let stacked = room.height >= lowest * 2 + divider
        if split == .stacked, stacked { return .stacked }
        if side { return .side }
        return stacked ? .stacked : .one
    }

    /// - Parameter share: the first pane's part of the room, from 0 to 1.
    static func of(_ room: CGSize, split: PaneSplit, share: CGFloat) -> PanePlan {
        let arrangement = arrangement(in: room, split: split)
        let whole: CGFloat
        let least: CGFloat
        switch arrangement {
        case .one: return .one
        case .side: (whole, least) = (room.width - divider, narrowest)
        case .stacked: (whole, least) = (room.height - divider, lowest)
        }
        let wanted = (whole * (share.isFinite ? share : 0.5)).rounded()
        return PanePlan(arrangement: arrangement, first: min(max(wanted, least), whole - least))
    }

    /// The share a first pane of this length has, for a divider that is dragged.
    static func share(first: CGFloat, of whole: CGFloat) -> CGFloat {
        guard whole > divider else { return 0.5 }
        return min(max(first / (whole - divider), 0), 1)
    }
}

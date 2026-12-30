import CoreGraphics
import Testing

@testable import Ferry

/// How two panes share a window (SPEC §16.1). The rooms are those of real
/// screens, less what their edges and the tab bar take.
@Suite("How two panes share the room")
struct PanePlanTests {
    private func plan(_ width: CGFloat, _ height: CGFloat, _ split: PaneSplit = .automatic, share: CGFloat = 0.5)
        -> PanePlan
    {
        PanePlan.of(CGSize(width: width, height: height), split: split, share: share)
    }

    @Test("An upright iPhone stacks them; one on its side, and an iPad, have them side by side")
    func automatic() {
        #expect(plan(402, 729).arrangement == .stacked, "iPhone 18 Pro, upright")
        #expect(plan(375, 598).arrangement == .stacked, "the smallest screen, upright")
        #expect(plan(750, 330).arrangement == .side, "iPhone 18 Pro, on its side")
        #expect(plan(834, 1150).arrangement == .side, "iPad, upright, the sidebar closed")
        #expect(plan(514, 1150).arrangement == .stacked, "iPad, upright, the sidebar open")
        #expect(plan(874, 790).arrangement == .side, "iPad, on its side, the sidebar open")
    }

    @Test("What was chosen holds where it fits, and gives way where it does not")
    func chosen() {
        #expect(plan(1194, 790, .stacked).arrangement == .stacked)
        #expect(plan(402, 729, .side).arrangement == .stacked, "too narrow for two beside each other")
        #expect(plan(750, 330, .stacked).arrangement == .side, "too low for two above each other")
    }

    @Test("Where neither fits, one pane has it all; so does the one typed into on an iPhone")
    func neither() {
        #expect(plan(375, 400) == .one)
        #expect(plan(402, 476).arrangement == .one, "iPhone 18 Pro with the keyboard up")
        #expect(plan(834, 750, .stacked).arrangement == .stacked, "an iPad has room beside its keyboard")
        #expect(plan(0, 0) == .one)
    }

    @Test("No pane is ever smaller than it can be used, however far the divider is dragged")
    func least() {
        for width in stride(from: CGFloat(320), through: 1400, by: 7) {
            for height in [CGFloat(330), 571, 572, 640, 850, 1280] {
                for split in PaneSplit.allCases {
                    for share in [CGFloat(0), 0.2, 0.5, 1, .nan] {
                        let plan = plan(width, height, split, share: share)
                        let (whole, least): (CGFloat, CGFloat)
                        switch plan.arrangement {
                        case .one: continue
                        case .side: (whole, least) = (width, PanePlan.narrowest)
                        case .stacked: (whole, least) = (height, PanePlan.lowest)
                        }
                        #expect(plan.first >= least, "\(width) \(height) \(plan)")
                        #expect(whole - PanePlan.divider - plan.first >= least, "\(width) \(height) \(plan)")
                    }
                }
            }
        }
    }

    @Test("A dragged divider comes back where it was left")
    func share() {
        #expect(plan(1194, 790, share: PanePlan.share(first: 500, of: 1194)).first == 500)
        #expect(PanePlan.share(first: -20, of: 1194) == 0)
        #expect(PanePlan.share(first: 5, of: 3) == 0.5)
    }
}

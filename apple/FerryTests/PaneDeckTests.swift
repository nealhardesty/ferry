import CoreGraphics
import Foundation
import Testing
import UIKit

@testable import Ferry

/// What can be done with a window's panes (SPEC §16.1, "Two panes"), apart
/// from any view.
@MainActor
@Suite("The panes of a window")
struct PaneDeckTests {
    private let photos = FolderRef(locationId: 1, path: "Photos", locationName: "On My iPhone")
    private let films = FolderRef(locationId: 2, path: "Films", locationName: "NAS")

    private func deck() throws -> (PaneDeck, UserDefaults) {
        let name = "pane-deck-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defaults.removePersistentDomain(forName: name)
        return (PaneDeck(defaults: defaults), defaults)
    }

    @Test("A second pane begins at the folder of the first, is in use, and leaves the first alone")
    func opening() throws {
        let (deck, _) = try deck()
        deck.main.show(photos)
        #expect(!deck.hasTwo && deck.beside == nil)
        deck.openOther()
        #expect(deck.order == [.main, .second] && deck.active == .second)
        #expect(deck.inUse.current == photos)
        deck.inUse.show(films)
        deck.inUse.showSyncs([.detail(4)])
        #expect(deck.main.current == photos && deck.main.place == .browse && deck.main.syncPath.isEmpty)
    }

    @Test("Something opened in the other pane takes it, and what was asked from stays")
    func openingInTheOther() throws {
        let (deck, _) = try deck()
        deck.main.show(photos)
        deck.openOther { $0.show(films) }
        deck.use(.main)
        deck.enlarge(true)
        deck.openOther(from: deck.main) { $0.show(photos) }
        #expect(deck.second.current == photos && deck.active == .second)
        #expect(!deck.enlarged && deck.order.count == 2, "no third pane, and both are to be seen")
    }

    @Test("Closing either leaves the other as it was, and what the closed one had open is over")
    func closing() throws {
        for closed in PaneID.allCases {
            let (deck, _) = try deck()
            deck.main.show(photos)
            deck.openOther { $0.show(films) }
            deck.use(closed)
            deck.close(closed)
            #expect(deck.order == [closed.other] && deck.active == closed.other)
            #expect(deck.inUse.current == (closed == .main ? films : photos))
            #expect(deck[closed].current == nil)
            deck.close(closed.other)
            #expect(deck.order == [closed.other], "the last one stays")
            // The next second pane is the one that was closed, and stands after.
            deck.openOther()
            #expect(deck.order == [closed.other, closed])
        }
    }

    @Test("Swapping changes where they stand, and not which is in use")
    func swapping() throws {
        let (deck, _) = try deck()
        deck.openOther()
        deck.swap()
        #expect(deck.order == [.second, .main] && deck.active == .second)
    }

    @Test("Bringing back the other shows both, or goes to it where there is no room for both")
    func bringingBack() throws {
        let (deck, _) = try deck()
        deck.enlarge(true)
        #expect(!deck.enlarged, "one pane has all the room already")
        deck.openOther()
        deck.enlarge(true)
        deck.plan = WindowPlan(WindowPlan.Given(size: CGSize(width: 1210, height: 834), hasTwo: true))
        deck.bringBack()
        #expect(!deck.enlarged && deck.active == .second)
        deck.plan = WindowPlan(WindowPlan.Given(size: CGSize(width: 400, height: 500), hasTwo: true))
        deck.bringBack()
        #expect(deck.active == .main)
    }

    @Test("A touch says which pane it is in, whichever way they stand")
    func touching() throws {
        let (deck, _) = try deck()
        deck.openOther()
        deck.swap()
        deck.plan = WindowPlan(WindowPlan.Given(size: CGSize(width: 1000, height: 700), hasTwo: true))
        #expect(deck.pane(at: CGPoint(x: 10, y: 300)) == .second)
        #expect(deck.pane(at: CGPoint(x: 990, y: 300)) == .main)
        #expect(deck.pane(at: CGPoint(x: 500, y: 300)) == nil, "the divider is in neither")
    }

    @Test("How they stand is kept apart for upright and sideways, and the divider for each arrangement")
    func remembering() throws {
        let (deck, defaults) = try deck()
        deck.isTall = true
        deck.choose(.stacked)
        deck.isTall = false
        #expect(deck.split == .automatic)
        deck.choose(.side)
        deck.setShare(0.3, of: .side, done: true)
        deck.setShare(0.7, of: .stacked, done: false)

        let next = PaneDeck(defaults: defaults)
        next.isTall = true
        #expect(next.split == .stacked)
        next.isTall = false
        #expect(next.split == .side)
        #expect(next.share(of: .side) == 0.3)
        #expect(next.share(of: .stacked) == 0.5, "a drag that has not ended is not kept")
    }

    @Test("A window that opens again has its panes in their order, whatever was written")
    func restoring() throws {
        let (deck, _) = try deck()
        deck.restore(order: [.second, .main], active: .main)
        #expect(deck.order == [.second, .main] && deck.active == .main)
        deck.restore(order: [.second, .second], active: .main)
        #expect(deck.order == [.second] && deck.active == .second)
        deck.restore(order: [], active: nil)
        #expect(deck.order == [.second], "nothing written, nothing changed")
    }

    @Test("The divider follows from where the finger came down, however late it is known for a drag")
    func dragging() throws {
        let (deck, _) = try deck()
        for size in [CGSize(width: 1210, height: 834), CGSize(width: 402, height: 874)] {
            for direction in [UISemanticContentAttribute.forceLeftToRight, .forceRightToLeft] {
                let plan = WindowPlan(WindowPlan.Given(size: size, hasTwo: true))
                let side = plan.arrangement == .side
                var place = try #require(plan.divider)
                let window = UIView(frame: CGRect(origin: .zero, size: size))
                if side, direction == .forceRightToLeft { place.origin.x = size.width - place.maxX }
                let view = DividerControl(deck: deck)
                view.semanticContentAttribute = direction
                view.frame = place
                window.addSubview(view)
                view.stand(as: plan)
                func finger(_ gone: CGFloat) -> CGPoint {
                    let way = side && direction == .forceRightToLeft ? -gone : gone
                    return CGPoint(
                        x: place.midX + (side ? 3 + way : 0), y: place.midY + (side ? 0 : 3 + way))
                }
                view.press(at: finger(0))
                view.drag(.began, at: finger(26))
                view.drag(.ended, at: finger(40))
                let middle = side ? plan.divider?.midX : plan.divider?.midY
                let wanted = plan.share(dividerAt: try #require(middle) + 40)
                #expect(abs(deck.share(of: plan.arrangement) - wanted) < 0.001)
            }
        }
    }
}

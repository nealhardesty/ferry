import CoreGraphics
import Testing

@testable import Ferry

/// Where things stand in a window (SPEC §16.1), on the screens Ferry runs on.
@Suite("Where things stand in a window")
struct WindowPlanTests {
    /// iPhone 18 Pro.
    private var phone: WindowPlan.Given {
        WindowPlan.Given(size: CGSize(width: 402, height: 874), top: 62, bottom: 34, bar: 49)
    }
    /// iPad Pro 11-inch, on its side, with the sidebar open.
    private var pad: WindowPlan.Given {
        WindowPlan.Given(size: CGSize(width: 1210, height: 834), top: 24, bottom: 20, sidebar: 320)
    }

    @Test("One pane has all there is, and its rows end above the bar and the strip")
    func one() {
        var given = phone
        given.strip = 60
        let plan = WindowPlan(given)
        #expect(plan.arrangement == .one && plan.fitsTwo)
        #expect(plan.first == CGRect(x: 0, y: 0, width: 402, height: 874))
        #expect(plan.firstFoot == 109)
        #expect(plan.divider == nil && plan.waiting == nil)
        #expect(WindowPlan(pad).first == CGRect(x: 320, y: 0, width: 890, height: 834))
        #expect(WindowPlan(pad).cover.minX == 0, "a file covers the sidebar too")
    }

    @Test("Two on an upright iPhone have the same room under the status bar and above the tab bar")
    func stacked() throws {
        var given = phone
        given.hasTwo = true
        let plan = WindowPlan(given)
        #expect(plan.arrangement == .stacked)
        let divider = try #require(plan.divider)
        #expect(plan.first.maxY == divider.minY && plan.second.minY == divider.maxY)
        #expect(plan.second.maxY == 874, "it goes on under the bar")
        let upper = plan.first.height - 62
        let lower = plan.second.height - 83
        #expect(abs(upper - lower) <= 1)
        #expect(plan.firstFoot == 0 && plan.secondFoot == 49)

        given.strip = 60
        #expect(WindowPlan(given).divider == divider, "a sync that starts moves nothing")
        #expect(WindowPlan(given).secondFoot == 109)
    }

    @Test("Side by side they stand beside the sidebar")
    func side() throws {
        var given = pad
        given.hasTwo = true
        let plan = WindowPlan(given)
        #expect(plan.arrangement == .side)
        #expect(plan.first.minX == 320 && plan.second.maxX == 1210)
        #expect(try #require(plan.divider).height == 834)
        #expect(abs(plan.first.width - plan.second.width) <= 1)
    }

    @Test("An iPhone on its side leaves the camera's edge out of what the two share")
    func sideways() {
        let plan = WindowPlan(
            WindowPlan.Given(
                size: CGSize(width: 874, height: 402), leading: 62, bottom: 21, trailing: 62, bar: 49, hasTwo: true))
        #expect(plan.arrangement == .side)
        #expect(plan.first.minX == 0)
        #expect(abs(plan.first.width - plan.second.width) <= 1)
    }

    @Test("The keyboard: on an iPhone the pane in use has all the room, on an iPad both stay above it")
    func keyboard() throws {
        var given = phone
        given.hasTwo = true
        given.keyboard = 336
        let small = WindowPlan(given)
        #expect(small.arrangement == .one && small.fitsTwo)
        let row = try #require(small.waiting)
        #expect(row.minY == 874 - 336 - WindowPlan.waitingRow, "just above the keyboard")
        #expect(small.first.maxY == row.minY)

        var upright = WindowPlan.Given(size: CGSize(width: 834, height: 1210), top: 24, bottom: 20, sidebar: 320)
        upright.hasTwo = true
        upright.keyboard = 400
        let large = WindowPlan(upright)
        #expect(large.arrangement == .stacked)
        #expect(large.second.maxY == CGFloat(810))
        #expect(large.secondFoot == 0)
    }

    @Test("Enlarged, or in too small a window, one waits, and a row at the foot names it")
    func waiting() throws {
        var given = phone
        given.hasTwo = true
        given.enlarged = true
        let plan = WindowPlan(given)
        #expect(plan.arrangement == .one && plan.fitsTwo && plan.divider == nil)
        #expect(try #require(plan.waiting).minY == 874 - 83 - WindowPlan.waitingRow)
        #expect(plan.first == plan.second)

        given = WindowPlan.Given(size: CGSize(width: 400, height: 500), hasTwo: true)
        #expect(!WindowPlan(given).fitsTwo && WindowPlan(given).waiting != nil)
    }

    @Test("The divider comes back to where the finger left it")
    func dragging() throws {
        var given = pad
        given.hasTwo = true
        given.sideShare = WindowPlan(given).share(dividerAt: 700)
        #expect(try #require(WindowPlan(given).divider).midX == 700)

        given = phone
        given.hasTwo = true
        given.stackedShare = WindowPlan(given).share(dividerAt: 400)
        #expect(try #require(WindowPlan(given).divider).midY == 400)
        given.stackedShare = WindowPlan(given).share(dividerAt: 0)
        #expect(WindowPlan(given).first.height == 62 + PanePlan.lowest, "never smaller than it can be used")
    }
}

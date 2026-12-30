import Foundation
import Testing

@testable import Ferry

/// Which presses open a row that also has a menu (`RowPress`).
@Suite("A press on a row with a menu")
struct RowPressTests {
    private func press(_ seconds: TimeInterval, taken: Bool = false) -> RowPress {
        var press = RowPress()
        press.begin(at: 100)
        press.end(at: 100 + seconds, taken: taken)
        return press
    }

    @Test("A tap opens the row, a slow one too")
    func taps() {
        #expect(press(0.05).opensRow())
        #expect(press(0.45).opensRow())
    }

    @Test("A press as long as a menu takes does not")
    func longPress() {
        #expect(!press(0.5).opensRow())
        #expect(!press(1).opensRow())
    }

    @Test("A touch the menu took opens nothing, however short")
    func taken() {
        #expect(!press(0.3, taken: true).opensRow())
    }

    @Test("A key, a pointer or VoiceOver opens the row, once a long press is over")
    func otherCauses() {
        #expect(RowPress().opensRow())
        var long = press(1)
        long.pass()
        #expect(long.opensRow())
        var down = RowPress()
        down.begin(at: 100)
        #expect(down.opensRow(), "a finger resting elsewhere stops the keyboard")
    }

    @Test("VoiceOver or Switch Control is never refused, whatever a finger did")
    func assisted() {
        var after = press(1)
        #expect(after.opensRow(assisted: true))
        after.begin(at: 101.2)
        #expect(after.opensRow(assisted: true))
        #expect(press(0.2, taken: true).opensRow(assisted: true))
    }

    @Test("A key or a click since the finger opens the row at once, and the next finger starts anew")
    func keys() {
        for taken in [false, true] {
            var after = press(1, taken: taken)
            after.pass()
            #expect(after.opensRow())
            after.begin(at: 102)
            after.end(at: 103, taken: false)
            #expect(!after.opensRow(), "the key let a later long press through")
        }
    }

    @Test("A key while the finger is down is let through, and excuses no long press")
    func keyMeanwhile() {
        var press = press(1)
        press.begin(at: 101.2)
        press.pass()
        #expect(press.opensRow())
        press.end(at: 102.2, taken: false)
        #expect(!press.opensRow())
    }

    @Test("After a scroll nothing is refused for longer than a row takes to act")
    func scroll() {
        for (taken, seconds) in [(false, 1.0), (true, 1.0), (true, 0.2)] {
            var scroll = RowPress()
            scroll.begin(at: 100)
            scroll.end(at: 100 + seconds, taken: taken, scrolled: true, heard: 105)
            #expect(!scroll.opensRow(now: 105.1))
            #expect(scroll.opensRow(now: 105.36))
        }
        var next = RowPress()
        next.begin(at: 100)
        next.end(at: 101, taken: false, scrolled: true)
        next.begin(at: 101.1)
        #expect(next.opensRow(), "a finger after a scroll still refuses")
    }

    @Test("A long press on a row is not let through as the scroll is")
    func pressIsNoScroll() {
        var long = RowPress()
        long.begin(at: 100)
        long.end(at: 101, taken: false, heard: 101)
        #expect(!long.opensRow(now: 160))
    }

    @Test("The next touch does not let a long press's action through, and is judged by itself")
    func next() {
        var press = press(1)
        press.begin(at: 101.2)
        #expect(!press.opensRow(), "the first press opened its row late")
        press.end(at: 101.25, taken: false)
        #expect(press.opensRow(), "the tap after it opened nothing")
    }

    @Test("A finger that rests after a long press stops the keyboard only until that press is over")
    func rests() {
        var press = press(1)
        press.begin(at: 101.2)
        press.passed(100)
        #expect(press.opensRow())
        press.end(at: 102.2, taken: false)
        press.passed(100)
        #expect(!press.opensRow(), "the first press's end let the second one through")
    }
}

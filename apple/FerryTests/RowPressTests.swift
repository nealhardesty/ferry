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

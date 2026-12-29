import Foundation
import Testing

@testable import Ferry

/// Which presses open a row that also has a menu (`RowPress`).
@Suite("A press on a row with a menu")
struct RowPressTests {
    private func press(_ seconds: TimeInterval, taken: Bool = false, heardLate: TimeInterval = 0) -> RowPress {
        var press = RowPress()
        press.begin(at: 100)
        press.end(at: 100 + seconds, taken: taken, heard: 100 + seconds + heardLate)
        return press
    }

    @Test("A tap opens the row, a slow one too")
    func taps() {
        #expect(press(0.05).opensRow(now: 100.05))
        #expect(press(0.45).opensRow(now: 100.46))
    }

    @Test("A press as long as a menu takes does not")
    func longPress() {
        #expect(!press(0.5).opensRow(now: 100.5))
        #expect(!press(1).opensRow(now: 101.01))
    }

    @Test("What counts is how long the finger was down, not when a busy app heard of it")
    func busy() {
        #expect(press(0.05, heardLate: 3).opensRow(now: 103.06))
        #expect(!press(1, heardLate: 3).opensRow(now: 104.01))
    }

    @Test("A touch the menu took opens nothing, however short")
    func taken() {
        #expect(!press(0.3, taken: true).opensRow(now: 100.3))
    }

    @Test("A key, a pointer or VoiceOver after a long press opens the row")
    func otherCauses() {
        #expect(RowPress().opensRow(now: 5))
        #expect(press(1).opensRow(now: 102))
        var down = RowPress()
        down.begin(at: 100)
        #expect(down.opensRow(now: 103), "a finger resting elsewhere stops the keyboard")
    }
}

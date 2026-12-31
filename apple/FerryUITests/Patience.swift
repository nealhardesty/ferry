import XCTest

/// How long the interface tests wait, and what counts as waiting. **Every
/// wait goes through here.**
///
/// A hosted Mac now and then stands still for half a minute and more. A
/// wait that goes by the clock then gives up having looked at the app once
/// or not at all: a key was "not to be tapped" while the film shows it
/// plainly there, because one question took 31 of the 40 seconds
/// (AppLockFlowTests, 2026-12-29). So patience is not spent by the clock
/// but by **looks that were answered**: each costs what it took, and never
/// more than `dearest`, however long the machine stood still in it. A wait
/// of 40 seconds is therefore 40 seconds on a machine that answers, and at
/// least twenty answered looks on one that does not.
///
/// Nothing is tried again and nothing is let pass: what is missing, covered
/// or switched off is found so at every look, and fails when the patience
/// is spent (`PatienceTests`).
@MainActor
enum Patience {
    /// Whether this is a hosted runner: `scripts/ios` hands `CI` on.
    static let isHosted = !(ProcessInfo.processInfo.environment["CI"] ?? "").isEmpty

    /// How long anything may take to appear. Generous: a hosted runner is
    /// several times slower than a laptop, and a first launch slower again.
    nonisolated static let usual: TimeInterval =
        (ProcessInfo.processInfo.environment["CI"] ?? "").isEmpty ? 40 : 90

    /// The most one look may cost.
    static let dearest: TimeInterval = 2
    /// The pause between two looks. It costs this, whatever it took.
    static let pause: TimeInterval = 0.25

    /// How many looks in a row the system may give up on. It asks for half
    /// a minute, three times over, and then fails the test by itself, from
    /// inside a wait that had its patience left. The spindumps of both such
    /// failures show Ferry idle and XCTest's own reading of the screen held
    /// up in writing to the simulator's log (2026-12-30).
    static let unansweredInARow = 2
    private static var isLooking = false
    private static var gaveUp = false
    private static var unanswered = 0

    /// Whether this failure is only a look that got no answer: the wait
    /// goes on and looks again. Outside a wait, and at the third in a row,
    /// it is the failure it says.
    ///
    /// Nor is a button on its way a failure while it is waited for: a bar
    /// that comes in after the device was turned has buttons without a
    /// place, and there `isHittable` fails the test instead of saying no.
    /// The wait takes it for a no, and if it stays one, fails by itself.
    static func isUnansweredLook(_ failure: String) -> Bool {
        if isLooking, failure.contains("Activation point invalid") {
            print("PATIENCE: IT HAS NO PLACE YET. Looking again.")
            return true
        }
        guard isLooking, failure.contains("Timed out while evaluating UI query"),
            unanswered < unansweredInARow
        else { return false }
        gaveUp = true
        return true
    }

    /// One look. What it says counts only if every question was answered:
    /// one that was not says "it is not there", which is no answer.
    private static func look(_ condition: () -> Bool) -> Bool {
        let (before, was) = (isLooking, gaveUp)
        isLooking = true
        gaveUp = false
        defer { (isLooking, gaveUp) = (before, was) }
        let met = condition()
        guard gaveUp else {
            unanswered = 0
            return met
        }
        unanswered += 1
        print("PATIENCE: A LOOK WAS NOT ANSWERED AT ALL, \(unanswered) in a row. Looking again.")
        return false
    }

    /// Looks until `condition` holds; `false` when `seconds` are spent. It
    /// looks once more at the very end, so the last thing it did before
    /// giving up is look.
    static func until(_ seconds: TimeInterval = usual, _ condition: () -> Bool) -> Bool {
        let clock = ContinuousClock()
        let began = clock.now
        var spent: TimeInterval = 0
        var looks = 0
        var slowest: TimeInterval = 0
        defer {
            // A wait that a standstill would have ended is worth a line in
            // the log: it tells slowness from a fault.
            if slowest > 5 {
                let took = (clock.now - began).seconds
                print(
                    "PATIENCE: \(looks) looks in \(Int(took)) s, the slowest \(Int(slowest)) s; "
                        + "\(Int(spent)) of \(Int(seconds)) s of patience spent.")
            }
        }
        while true {
            let asked = clock.now
            let met = look(condition)
            let took = (clock.now - asked).seconds
            looks += 1
            slowest = max(slowest, took)
            if met { return true }
            if spent >= seconds { return false }
            spent += min(took, dearest) + pause
            rest(pause)
        }
    }

    /// Lets the run loop turn for a moment.
    static func rest(_ seconds: TimeInterval) {
        _ = XCTWaiter().wait(for: [XCTestExpectation(description: "a moment")], timeout: seconds)
    }
}

extension Duration {
    fileprivate var seconds: TimeInterval {
        TimeInterval(components.seconds) + TimeInterval(components.attoseconds) / 1e18
    }
}

/// What one look at an element shows, held still. Asking an element that
/// has just gone for a property fails the test outright (SPEC §27); this
/// never does.
@MainActor
struct Look {
    let exists: Bool
    let frame: CGRect
    private var values: [String: Any]

    /// - Parameter hittable: also ask whether it can be tapped. That is a
    ///   question of its own, asked last and only of what is there.
    init(_ element: XCUIElement, hittable: Bool) {
        guard element.exists, let seen = try? element.snapshot() else {
            exists = false
            frame = .zero
            values = ["exists": false, "isHittable": false, "hittable": false]
            return
        }
        exists = true
        frame = seen.frame
        // Both spellings of each, as `XCUIElement` itself takes them: one
        // that is not here is never true, and the wait blames the app.
        values = [
            "exists": true, "label": seen.label, "identifier": seen.identifier,
            "isEnabled": seen.isEnabled, "enabled": seen.isEnabled,
            "isSelected": seen.isSelected, "selected": seen.isSelected,
        ]
        if let value = seen.value { values["value"] = "\(value)" }
        if hittable {
            let can = !seen.frame.isEmpty && element.exists && element.isHittable
            values["isHittable"] = can
            values["hittable"] = can
        }
    }

    var isHittable: Bool { values["isHittable"] as? Bool ?? false }
    var identifier: String { values["identifier"] as? String ?? "" }

    /// Whether the element is there and all this is true of it; or, when it
    /// is asked about its being there, whether that is so.
    func meets(_ format: String) -> Bool {
        guard exists || format.contains("exists") else { return false }
        return NSPredicate(format: format).evaluate(with: values as NSDictionary)
    }
}

extension XCUIElement {
    /// Whether it is there before the patience is spent.
    func appears(within seconds: TimeInterval = Patience.usual) -> Bool {
        Patience.until(seconds) { exists }
    }

    /// Whether it is gone before the patience is spent.
    func goes(within seconds: TimeInterval = Patience.usual) -> Bool {
        Patience.until(seconds) { !exists }
    }

    /// Whether `format` becomes true of it: `value == '1'`,
    /// `isEnabled == true`.
    func becomes(_ format: String, within seconds: TimeInterval = Patience.usual) -> Bool {
        Patience.until(seconds) { Look(self, hittable: format.lowercased().contains("hittable")).meets(format) }
    }

    /// Whether it can be tapped, and will take the tap: it is on the
    /// screen, the system says it can be, and it has stopped moving.
    ///
    /// A sheet's controls say they can be tapped while the sheet is still
    /// on its way, and the tap is then sent to where they no longer or not
    /// yet are, (-1, -1) included (testASettingSurvivesARelaunch,
    /// 2026-12-29). Two looks must give the same frame. Something that
    /// never stands still (a row in a list being filled) is taken as it is
    /// after ten seconds, and the log says so.
    func isReady(in app: XCUIApplication, within seconds: TimeInterval = Patience.usual) -> Bool {
        var last: CGRect?
        var moving = 0
        return Patience.until(seconds) {
            let look = Look(self, hittable: true)
            guard look.isHittable, isOnScreen(look.frame, app) else {
                last = nil
                return false
            }
            defer { last = look.frame }
            guard let last else { return false }
            if abs(last.minX - look.frame.minX) <= 1, abs(last.minY - look.frame.minY) <= 1 { return true }
            moving += 1
            guard moving >= 30 else { return false }
            print("PATIENCE: \(look.frame) never stood still, and is tapped as it is.")
            return true
        }
    }

    private func isOnScreen(_ frame: CGRect, _ app: XCUIApplication) -> Bool {
        guard frame.maxX > 0, frame.maxY > 0 else { return false }
        let window = Look(app.windows.firstMatch, hittable: false)
        // A look that finds no window says nothing against the element.
        return !window.exists || window.frame.isEmpty || window.frame.intersects(frame)
    }
}

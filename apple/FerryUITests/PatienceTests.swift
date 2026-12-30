import XCTest

/// The tests' own waiting (`Patience`), proven on the app: a machine that
/// stands still does not fail a test, and what is really missing, covered
/// or switched off still does.
final class PatienceTests: FlowTestCase {
    private func preview(_ arguments: [String] = []) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip"] + arguments)
    }

    /// The app stops answering for 25 seconds as the finger comes down, and
    /// a patience of 10 is enough: the standstill is one look.
    func testAStandstillIsNotAFault() {
        let app = preview(["-FerryBrowse", "1:", "-FerryPressStall", "0,25"])
        let row = wait(app, "item.Projects", "a folder")
        waitHittable(row, "a folder")
        let clock = ContinuousClock()
        let began = clock.now
        // Not `tap()`, which would itself wait until the app answers.
        row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        // By what is in it: an iPad gives a folder no bar of its name.
        XCTAssertTrue(element(app, "item.ferry").appears(within: 10), "a standstill was taken for a fault")
        XCTAssertGreaterThan(clock.now - began, .seconds(15), "the app never stood still, so nothing was proven")
    }

    /// The machine stands still while the test itself is looking.
    func testAStandstillOfTheTestIsOneLook() {
        var looks = 0
        XCTAssertTrue(
            Patience.until(5) {
                looks += 1
                if looks == 1 { Thread.sleep(forTimeInterval: 12) }
                return looks == 3
            })
        looks = 0
        XCTAssertFalse(
            Patience.until(5) {
                looks += 1
                Thread.sleep(forTimeInterval: 2.5)
                return false
            })
        XCTAssertGreaterThanOrEqual(looks, 3, "it gave up without having looked")
    }

    /// The system gives up on a question by itself: that is one look with
    /// no answer, whichever way the answer would have gone. The third in a
    /// row is a fault, and so is one that nobody waited for.
    func testALookTheSystemGaveUpOnIsNoAnswer() {
        let words = "Failed to get matching snapshots: Timed out while evaluating UI query."
        let giveUp = { self.record(XCTIssue(type: .system, compactDescription: words)) }
        var looks = 0
        XCTAssertTrue(
            Patience.until(5) {
                looks += 1
                if looks <= 2 { giveUp() }
                return true
            })
        XCTAssertEqual(looks, 3, "a look without an answer was taken for one")

        XCTExpectFailure("three in a row are a fault") {
            _ = Patience.until(5) {
                giveUp()
                return false
            }
        }
        XCTExpectFailure("nobody was waiting") { giveUp() }
        XCTExpectFailure("another fault inside a wait") {
            _ = Patience.until(1) {
                self.record(XCTIssue(type: .system, compactDescription: "Failed to tap: no such element"))
                return true
            }
        }
    }

    func testWhatIsMissingCoveredOrSwitchedOffStillFails() {
        let app = preview(["-FerryBrowse", "1:"])
        let row = wait(app, "item.Projects", "a folder")
        XCTAssertTrue(row.isReady(in: app, within: 20))

        // Missing.
        XCTAssertFalse(element(app, "no.such.thing").appears(within: 4))
        XCTAssertFalse(element(app, "no.such.thing").isReady(in: app, within: 4))
        XCTAssertFalse(element(app, "no.such.thing").becomes("isEnabled == false", within: 4))
        XCTAssertFalse(row.goes(within: 4), "what is there was called gone")
        // Either spelling of a property.
        for spelling in ["isEnabled == true", "enabled == true", "isSelected == false", "selected == false"] {
            XCTAssertTrue(row.becomes(spelling, within: 4), spelling)
        }
        // Not true of it.
        XCTAssertFalse(row.becomes("label CONTAINS 'no such words'", within: 4))

        // Covered: a folder's row with Settings over it.
        openSettings(app)
        wait(app, "settings.places", "Settings")
        settle()
        XCTAssertFalse(row.isReady(in: app, within: 4), "a covered row was called ready")

        // And the step a test takes fails by name.
        let options = XCTExpectedFailure.Options()
        options.issueMatcher = { $0.compactDescription.contains("the covered row cannot be tapped") }
        XCTExpectFailure("a covered button fails the test", options: options) {
            waitHittable(row, "the covered row", timeout: 4)
        }
    }

    /// A launch that loses its arguments is noticed and made once more.
    func testAppStartedWithoutItsArgumentsIsStartedAgain() {
        losesArguments = 1
        let app = preview(["-FerryBrowse", "1:"])
        XCTAssertEqual(relaunches, 1, "nobody noticed")
        wait(app, "item.Projects", "the stand-in core's folder")
    }

    /// Twice in a row is a fault, and says what it is.
    func testAppStartedTwiceWithoutItsArgumentsFails() {
        losesArguments = 2
        let options = XCTExpectedFailure.Options()
        options.issueMatcher = { $0.compactDescription.contains("was given 0, twice") }
        XCTExpectFailure("the arguments are lost for good", options: options) { _ = preview() }
    }
}

import XCTest

/// The smoke test: the app launches, the core starts, and the version the
/// Rust core reports is on the About screen. If this passes, the whole stack
/// is joined up: Rust, the bindings, the package, the project, the app.
@MainActor
final class SmokeTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testAboutShowsTheVersionFromTheCore() throws {
        let app = XCUIApplication()
        // A fresh install opens on Welcome (SPEC §22.3); this test is about
        // what is behind it.
        app.launchArguments = ["-FerryWelcome", "skip"]
        app.launch()

        // The three places of SPEC §16.1 are there: a tab bar on iPhone, a
        // sidebar on iPad, where Browse is its locations.
        let browse = UIDevice.current.userInterfaceIdiom == .pad ? "Locations" : "Browse"
        for place in [browse, "Syncs", "Recents"] {
            XCTAssertTrue(
                app.descendants(matching: .any)[place].firstMatch.waitForExistence(timeout: 60),
                "\(place) is missing")
        }

        // Settings: the gear in the tab bar, or at the top of the iPad's sidebar.
        let inBar = app.tabBars.buttons["Settings"].firstMatch
        if inBar.waitForExistence(timeout: 10) {
            inBar.tap()
        } else {
            app.buttons["root.settings"].firstMatch.tap()
        }
        let about = app.descendants(matching: .any)["settings.about"].firstMatch
        // About is the last row: below the fold, where a list has no row yet.
        var swipes = 0
        while !about.waitForExistence(timeout: swipes == 0 ? 20 : 3), swipes < 6 {
            app.swipeUp()
            swipes += 1
        }
        XCTAssertTrue(about.exists, "Settings did not open")
        about.tap()

        // The row reads as one element to VoiceOver: "Version, 0.2.0 (412) a1b2c3d".
        let version = app.descendants(matching: .any)["about.version"].firstMatch
        XCTAssertTrue(version.waitForExistence(timeout: 60), "the version is not shown")
        let text = version.label
        let pattern = /\d+\.\d+\.\d+(-(alpha|beta|rc)\.\d+)? \((\d+(\.\d+)?|dev)\) ([0-9a-f]{7}|unknown)$/
        XCTAssertNotNil(try pattern.firstMatch(in: text), "not in the format of SPEC §24.1: \(text)")

        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "About"
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testTheSelfTestPassesInTheApp() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-FerryOpen", "diagnostics", "-FerryWelcome", "skip"]
        app.launch()

        let run = app.buttons["diagnostics.run"]
        XCTAssertTrue(run.waitForExistence(timeout: 60), "Diagnostics did not open: \(app.debugDescription)")
        run.tap()

        // Every check ends as Passed, and the button comes back.
        for check in ["runtime", "folders", "secrets", "platform-stores"] {
            let row = app.descendants(matching: .any)["diagnostics.check.\(check)"].firstMatch
            let passed = NSPredicate(format: "label CONTAINS[c] %@", "Passed")
            expectation(for: passed, evaluatedWith: row)
        }
        waitForExpectations(timeout: 120)
        XCTAssertTrue(run.waitForExistence(timeout: 60), "the run did not end")

        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "Diagnostics"
        shot.lifetime = .keepAlways
        add(shot)
    }
}

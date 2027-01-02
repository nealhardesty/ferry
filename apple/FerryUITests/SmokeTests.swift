import XCTest

/// The smoke test: the app launches, the core starts, and the version the
/// Rust core reports is on the About screen. If this passes, the whole stack
/// is joined up: Rust, the bindings, the package, the project, the app.
final class SmokeTests: FlowTestCase {
    func testAboutShowsTheVersionFromTheCore() throws {
        // A fresh install opens on Welcome (SPEC §22.3); this test is about
        // what is behind it.
        let app = launch(["-FerryWelcome", "skip"])

        // The three places of SPEC §16.1 are there: a tab bar on iPhone, a
        // sidebar on iPad, where Browse is its locations.
        let browse = UIDevice.current.userInterfaceIdiom == .pad ? "Locations" : "Browse"
        for place in [browse, "Syncs", "Recents"] {
            XCTAssertTrue(
                app.descendants(matching: .any)[place].firstMatch.appears(within: 60),
                "\(place) is missing")
        }

        // Settings: the gear in the tab bar, or at the top of the iPad's sidebar.
        let inBar = app.tabBars.buttons["Settings"].firstMatch
        if inBar.appears(within: 10) {
            tapStill(inBar)
        } else {
            tapStill(app.buttons["root.settings"].firstMatch)
        }
        let about = app.descendants(matching: .any)["settings.about"].firstMatch
        // About is the last row: below the fold, where a list has no row yet.
        var swipes = 0
        while !about.appears(within: swipes == 0 ? 20 : 3), swipes < 6 {
            app.swipeUp()
            swipes += 1
        }
        XCTAssertTrue(about.exists, "Settings did not open")
        tapStill(about)

        // The row reads as one element to VoiceOver: "Version, 0.2.0 (412) a1b2c3d".
        let version = app.descendants(matching: .any)["about.version"].firstMatch
        XCTAssertTrue(version.appears(within: 60), "the version is not shown")
        let text = version.label
        let pattern = /\d+\.\d+\.\d+(-(alpha|beta|rc)\.\d+)? \((\d+(\.\d+)?|dev)\) ([0-9a-f]{7}|unknown)$/
        XCTAssertNotNil(try pattern.firstMatch(in: text), "not in the format of SPEC §24.1: \(text)")

        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "About"
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testTheSelfTestPassesInTheApp() throws {
        let app = launch(["-FerryOpen", "diagnostics", "-FerryWelcome", "skip"])

        let run = app.buttons["diagnostics.run"]
        XCTAssertTrue(run.appears(within: 60), "Diagnostics did not open: \(app.debugDescription)")
        tapStill(run)

        // Every check ends as Passed, and the button comes back.
        for check in ["runtime", "folders", "secrets", "platform-stores"] {
            let row = app.descendants(matching: .any)["diagnostics.check.\(check)"].firstMatch
            waitFor(row, "label CONTAINS[c] 'Passed'", "\(check) did not pass", timeout: 120)
        }
        XCTAssertTrue(run.appears(within: 60), "the run did not end")

        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "Diagnostics"
        shot.lifetime = .keepAlways
        add(shot)
    }
}

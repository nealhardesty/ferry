import XCTest

/// Whole places, and what Ferry's own folder is called (SPEC §8.1, §22.3),
/// over the stand-in core: its folder picker chooses the top of the place
/// at once, because the system's own cannot be driven here.
final class PlacesFlowTests: FlowTestCase {
    func testWelcomeTakesBothWholePlacesWithOneTapEach() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerryPreviewScenario", "fresh"])
        tap(app, "welcome.start", "Get Started")
        tap(app, "welcome.name.continue", "Continue")
        wait(app, "welcome.location.skip", "Skip for Now")
        attach(app, "places-welcome")
        tap(app, "welcome.wholeplace.iCloudDrive", "Use All of iCloud Drive")
        wait(app, "welcome.location.continue", "Continue, once something was added")
        tap(app, "welcome.wholeplace.onDevice", "Use All of On My iPhone")
        waitFor(
            element(app, "welcome.wholeplace.onDevice"), "label CONTAINS 'In Locations'", "the place was not added")
        attach(app, "places-welcome-both")
        tap(app, "welcome.location.continue", "Continue")
        tap(app, "welcome.finish", "the end of Welcome")
        waitGone(element(app, "welcome.finish"), "Welcome")
    }

    func testTheCardAddsAWholePlaceAndIsClosedForGood() {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "first-location", "-FerryWelcome", "card",
        ])
        let own = wait(app, "home.location.\(Self.deviceFolder)", "Ferry's own folder")
        waitFor(own, "label CONTAINS \"Only Ferry's folder\"", "the row does not say what it is")
        attach(app, "places-card")
        tap(app, "wholeplace.iCloudDrive", "Use All of iCloud Drive")
        let all = reach(app, "home.location.iCloud Drive", "all of iCloud Drive")
        waitFor(all, "label CONTAINS 'All of iCloud Drive'", "the row does not say it is all of it")
        attach(app, "places-card-added")
        app.swipeDown()
        tap(app, "wholeplaces.close", "Close, on the card")
        waitGone(element(app, "wholeplace.onDevice"), "the card")
    }

    /// The real core and the system's own folder picker, at the top of On
    /// My iPhone: all of it becomes a location with the bare name.
    func testAllOfOnMyIPhoneIsTakenThroughTheSystemsPicker() throws {
        let app = launch(["-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerrySheet", "add-connection"])
        reach(app, "wholeplace.onDevice", "Use All of On My iPhone").tap()
        try openAtTheTop(app)
        waitGone(element(app, "wholeplace.onDevice"), "Add Location")
        goToBrowseHome(app)
        reach(app, "home.location.\(Self.wholeDevice)", "all of On My iPhone, as a location").tap()
        attach(app, "places-real-whole-device")
    }

    /// The same folder by way of A Folder from Files. Its path does not say
    /// whether it is the Files app's or another app's, so Ferry asks once
    /// what to call it, over the sheet that is up.
    func testAFolderNothingNamesIsAskedAboutOnce() throws {
        let app = launch(["-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerrySheet", "add-connection"])
        reach(app, "connection.kind.folder", "A Folder from Files").tap()
        try openAtTheTop(app)
        let field = wait(app, "foldername.field", "the question what the folder is called")
        XCTAssertEqual(field.value as? String, Self.wholeDevice, "a name is suggested")
        attach(app, "places-real-question")
        tapStill(field)
        field.typeText(" Files")
        app.alerts.buttons["Save"].tap()
        goToBrowseHome(app)
        _ = reach(app, "home.location.\(Self.wholeDevice) Files", "the location, by the name that was given")
        attach(app, "places-real-named")
    }

    /// Taps Open in the system's picker at the top of On My iPhone, going
    /// there first when the picker was not pointed at it.
    private func openAtTheTop(_ app: XCUIApplication) throws {
        let open = app.buttons["DOCPicker.actionButton"].firstMatch
        XCTAssertTrue(open.appears(), "the system's folder picker did not come")
        // Ferry's folder is listed at the top and nowhere else. The picker
        // opens where it was last when it is not pointed anywhere.
        let ferry = app.cells.matching(NSPredicate(format: "identifier == 'Ferry, Container'")).firstMatch
        let row = app.cells.containing(.staticText, identifier: Self.wholeDevice).firstMatch
        // Inside Ferry's own folder: its title lists the folders above it.
        let title = app.buttons["Ferry, Actions Menu"].firstMatch
        for _ in 0..<4 where !ferry.appears(within: 5) {
            if row.exists && row.isHittable {
                tapStill(row)
            } else if title.exists && title.isHittable {
                tapStill(title)
                let above = app.buttons[Self.wholeDevice].firstMatch
                if above.isReady(in: app, within: 5) { above.tap() }
            } else {
                app.buttons.matching(identifier: "Browse").allElementsBoundByIndex.last { $0.isHittable }?.tap()
            }
        }
        guard ferry.exists, open.isEnabled else {
            print(app.debugDescription)
            attach(app, "places-real-picker-elsewhere")
            throw XCTSkip("SKIPPED: the top of On My iPhone could not be reached in the system's picker.")
        }
        attach(app, "places-real-picker")
        // The picker is another process's: it shows the folder, and moves
        // on to another, before it takes a tap.
        waitHittable(open, "the picker's Open")
        tapStill(open)
    }
}

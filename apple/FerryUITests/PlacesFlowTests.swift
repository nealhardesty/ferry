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
}

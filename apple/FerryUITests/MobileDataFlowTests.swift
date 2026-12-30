import XCTest

/// A large transfer on mobile data asks before anything moves (SPEC §9.7),
/// over the stand-in core with the device on mobile data.
final class MobileDataFlowTests: FlowTestCase {
    /// Copies one picture to the NAS, by the menu.
    private func copyToTheNAS(_ app: XCUIApplication) {
        tap(app, "folder.menu", "the folder's menu")
        button(app, "Select").tap()
        wait(app, "folder.selection.count", "the selection bar")
        reach(app, "item.Fog.png", "a picture").tap()
        waitFor(element(app, "folder.selection.count"), "label CONTAINS '1'", "the picture is not chosen")
        tap(app, "folder.selection.copy", "Copy in the selection bar")
        wait(app, "destination.picker", "the destination picker")
        tap(app, "destination.locations", "Locations, in the picker")
        reach(app, "destination.location.NAS", "the NAS in the picker").tap()
        tap(app, "destination.folder.Shared", "the Shared folder")
        tap(app, "destination.choose", "the button that copies here")
        waitGone(element(app, "destination.picker"), "the picker")
    }

    func testALargeCopyAsksFirstAndGoesOnOrNot() {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "1:Photos", "-FerryMobileData",
            "1000",
        ])
        let question = app.alerts.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'You are on mobile data'"))
            .firstMatch

        // Cancel: the job ends, and nothing was copied.
        copyToTheNAS(app)
        XCTAssertTrue(question.appears(), "nothing was asked")
        XCTAssertTrue(app.alerts.staticTexts["Copying “Fog.png”"].exists, "the question does not say what it is about")
        attach(app, "mobile-data-question")
        button(app, "Cancel").tap()
        waitGone(question, "the question")
        XCTAssertFalse(app.alerts.firstMatch.appears(within: 2), "something else was asked")

        // Continue: it is copied, and not asked about again.
        copyToTheNAS(app)
        XCTAssertTrue(question.appears(), "the second copy was not asked about")
        button(app, "Continue").tap()
        waitGone(question, "the question")
        tap(app, "browse.transfers", "the transfers indicator")
        wait(app, "transfers.finished.102", "the copy that went on, finished")
        XCTAssertTrue(element(app, "transfers.finished.101").exists, "the canceled copy is not listed")
        attach(app, "mobile-data-transfers")
    }
}

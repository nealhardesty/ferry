import XCTest

/// The sync screens' main flows, end to end.
///
/// The first runs over the **real core** with real files: a debug build
/// makes two folders in the app's own documents for it (`-FerrySyncSeed`,
/// SyncTestSeed.swift). The others run over the stand-in core and its sample
/// syncs (`-FerryPreviewCore YES`), which holds a sync in every state.
@MainActor
final class SyncsFlowTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(_ arguments: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = arguments
        app.launch()
        return app
    }

    private func preview(_ arguments: [String]) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip"] + arguments)
    }

    private func element(_ app: XCUIApplication, _ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    @discardableResult
    private func wait(
        _ app: XCUIApplication, _ identifier: String, _ what: String, timeout: TimeInterval = 20,
        file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        if !found.waitForExistence(timeout: timeout) {
            print(app.debugDescription)
            XCTFail("\(what) (\(identifier)) is missing", file: file, line: line)
        }
        return found
    }

    /// Scrolls until an element is there: a list makes its rows as they
    /// come into view.
    @discardableResult
    private func scrollTo(
        _ app: XCUIApplication, _ identifier: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        for _ in 0..<8 where !(found.waitForExistence(timeout: 2) && found.isHittable) { app.swipeUp() }
        if !found.exists { print(app.debugDescription) }
        XCTAssertTrue(found.exists, "\(what) (\(identifier)) is missing", file: file, line: line)
        return found
    }

    /// Scrolls a list until an element can be tapped, then taps it.
    private func reach(_ app: XCUIApplication, _ identifier: String, _ what: String) {
        scrollTo(app, identifier, what).tap()
    }

    private func attach(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    /// The Browse place: a tab on iPhone, a sidebar row on iPad.
    private func goToBrowse(_ app: XCUIApplication) {
        let tab = app.tabBars.buttons["Browse"].firstMatch
        if tab.waitForExistence(timeout: 5) {
            tab.tap()
        } else {
            app.buttons["Browse"].firstMatch.tap()
        }
    }

    // MARK: Over the real core

    func testASyncIsCreatedPreviewedApprovedAndItsFilesArriveThenTheDeleteGuardStopsARun() throws {
        // Two real folders in the app's documents, fifteen files in the first.
        var app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerrySyncs", "new"])

        // What to sync.
        wait(app, "newsync.hub", "the first question").tap()
        wait(app, "syncpicker.location.UI Test From", "the seeded folder").tap()
        wait(app, "syncpicker.choose", "the button that chooses this folder").tap()
        // Where to.
        wait(app, "newsync.target", "the second question").tap()
        wait(app, "syncpicker.location.UI Test To", "the other seeded folder").tap()
        wait(app, "syncpicker.choose", "the button that chooses this folder").tap()
        // How: two-way is the answer already given. Nothing overlaps.
        XCTAssertTrue(wait(app, "newsync.mode.twoWay", "the two-way choice").exists)
        XCTAssertFalse(element(app, "newsync.overlap").exists)
        attach(app, "new-sync")
        wait(app, "newsync.save", "Continue").tap()

        // The plan: a first run, which deletes nothing; nothing has happened yet.
        wait(app, "plan.firstrun", "the first-run note")
        attach(app, "plan-first-run")
        reach(app, "plan.approve", "Approve")
        wait(app, "plan.result", "the run's result", timeout: 60)
        attach(app, "plan-ran")

        // The files arrived: Browse shows them in the other folder.
        goToBrowse(app)
        wait(app, "home.location.UI Test To", "the target location in Browse").tap()
        wait(app, "item.Readme.txt", "the file the sync copied")
        wait(app, "item.Letters", "the folder the sync copied").tap()
        wait(app, "item.Letter 3.txt", "a file inside the copied folder")
        app.terminate()

        // Most of one side goes. The sync runs when the app opens, stops
        // before changing anything, and asks.
        app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "thin", "-FerrySyncs", "list"])
        wait(app, "syncs.review.UI Test From", "the row's Review button", timeout: 60).tap()
        wait(app, "plan.guard.too_many_deletes", "the guard, in words")
        attach(app, "plan-delete-guard")
        reach(app, "plan.approve", "Approve")
        wait(app, "plan.result", "the approved run's result", timeout: 60)

        // The files are gone from the other side too, and are in the sync's trash.
        goToBrowse(app)
        wait(app, "home.location.UI Test To", "the target location in Browse").tap()
        wait(app, "item.Readme.txt", "the file that was not deleted")
        wait(app, "item.Letters", "the folder").tap()
        XCTAssertTrue(
            element(app, "item.Letter 3.txt").waitForNonExistence(timeout: 15), "the deleted file is still there")
    }

    // MARK: Over the stand-in core

    func testTheListShowsEverySyncInItsState() throws {
        let app = preview(["-FerrySyncs", "list"])
        wait(app, "syncs.list", "the list of syncs")
        wait(app, "syncs.conflicts", "the conflicts row")
        wait(app, "syncs.run.Notes", "Run on a healthy sync")
        wait(app, "syncs.unlock.Papers backup", "Unlock on a sync waiting for its vault")
        attach(app, "syncs-list")
        scrollTo(app, "syncs.review.Documents", "Review on a sync stopped by a guard")
        for name in ["Travel plans", "Scans inbox", "Old archive"] {
            scrollTo(app, "syncs.row.\(name)", "the row for \(name)")
        }
    }

    func testAStoppedRunIsReviewedAndApproved() throws {
        let app = preview(["-FerrySyncs", "list"])
        wait(app, "syncs.review.Documents", "Review on the stopped sync").tap()
        let stop = wait(app, "plan.guard.too_many_deletes", "the guard, in words")
        XCTAssertTrue(stop.label.contains("38"), "the guard does not say how many: \(stop.label)")
        XCTAssertTrue(stop.label.contains("NAS"), "the guard does not name the side: \(stop.label)")
        reach(app, "plan.approve", "Approve")
        wait(app, "plan.result", "the run's result", timeout: 30)
        // Back in the list, the sync no longer asks.
        app.navigationBars.buttons.firstMatch.tap()
        wait(app, "syncs.run.Documents", "Run, now that nothing waits for approval")
    }

    func testAConflictIsResolvedFromTheInbox() throws {
        let app = preview(["-FerrySyncs", "conflicts"])
        wait(app, "conflicts", "the inbox")
        let card = wait(app, "conflicts.card.Tickets/Boarding pass.pdf", "the conflict over a stray file in a mirror")
        XCTAssertTrue(card.exists)
        attach(app, "conflicts")
        // Keep the one in the target: the first enabled choice for a stray file in a mirror.
        let keep = app.buttons.matching(identifier: "conflicts.keeptarget").firstMatch
        XCTAssertTrue(keep.waitForExistence(timeout: 10))
        keep.tap()
        XCTAssertTrue(card.waitForNonExistence(timeout: 15), "the conflict is still open")
        scrollTo(app, "conflicts.settled", "the settled list")
    }

    func testANewSyncRefusesAFolderInsideTheOther() throws {
        let app = preview(["-FerrySyncs", "new"])
        wait(app, "newsync.hub", "the first question").tap()
        wait(app, "syncpicker.location.On My iPhone", "the device's location").tap()
        wait(app, "syncpicker.choose", "the button that chooses this folder").tap()
        wait(app, "newsync.target", "the second question").tap()
        wait(app, "syncpicker.location.On My iPhone", "the device's location, again").tap()
        wait(app, "syncpicker.folder.Notes", "a folder inside it").tap()
        wait(app, "syncpicker.choose", "the button that chooses this folder").tap()
        wait(app, "newsync.overlap", "the overlap refusal")
        XCTAssertFalse(wait(app, "newsync.save", "Continue").isEnabled, "a sync of a folder into itself can be saved")
        attach(app, "new-sync-overlap")
    }

    func testTrashIsEmptiedOnlyAfterSayingHowMuch() throws {
        let app = preview(["-FerrySyncs", "trash:5"])
        wait(app, "trash.summary", "the trash's size")
        wait(app, "trash.emptyall", "Empty").tap()
        let confirm = wait(app, "trash.emptyall.confirm", "the confirmation")
        XCTAssertTrue(confirm.label.contains("3"), "the confirmation does not say how many: \(confirm.label)")
        confirm.tap()
        // What was done is said once; then the trash is empty.
        let done = app.alerts.buttons["OK"].firstMatch
        XCTAssertTrue(done.waitForExistence(timeout: 10), "nothing said how much was removed")
        done.tap()
        wait(app, "trash.empty", "the empty state")
    }
}

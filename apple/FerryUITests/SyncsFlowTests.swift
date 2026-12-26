import XCTest

/// The sync screens' main flows, end to end.
///
/// The first runs over the **real core** with real files: a debug build
/// makes two folders in the app's own documents for it (`-FerrySyncSeed`,
/// SyncTestSeed.swift). The others run over the stand-in core and its sample
/// syncs (`-FerryPreviewCore YES`), which holds a sync in every state.
final class SyncsFlowTests: FlowTestCase {
    private func preview(_ arguments: [String]) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip"] + arguments)
    }

    /// Scrolls until an element is there: a list makes its rows as they
    /// come into view.
    @discardableResult
    private func scrollTo(
        _ app: XCUIApplication, _ identifier: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) -> XCUIElement {
        reach(app, identifier, what, file: file, line: line)
    }

    /// Scrolls a list until an element can be tapped, then taps it.
    private func scrollAndTap(_ app: XCUIApplication, _ identifier: String, _ what: String) {
        scrollTo(app, identifier, what).tap()
    }

    private func goToBrowse(_ app: XCUIApplication) {
        go(app, to: "Browse")
    }

    // MARK: Over the real core

    func testASyncIsCreatedPreviewedApprovedAndItsFilesArriveThenTheDeleteGuardStopsARun() throws {
        // Two real folders in the app's documents, fifteen files in the first.
        var app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerrySyncs", "new"])

        // What to sync.
        tap(app, "newsync.hub", "the first question")
        tap(app, "syncpicker.location.UI Test From", "the seeded folder")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        // Where to.
        tap(app, "newsync.target", "the second question")
        tap(app, "syncpicker.location.UI Test To", "the other seeded folder")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        // How: two-way is the answer already given. Nothing overlaps.
        XCTAssertTrue(wait(app, "newsync.mode.twoWay", "the two-way choice").exists)
        XCTAssertFalse(element(app, "newsync.overlap").exists)
        attach(app, "new-sync")
        tap(app, "newsync.save", "Continue")

        // The plan: a first run, which deletes nothing; nothing has happened yet.
        wait(app, "plan.firstrun", "the first-run note")
        attach(app, "plan-first-run")
        scrollAndTap(app, "plan.approve", "Approve")
        wait(app, "plan.result", "the run's result", timeout: 120)
        attach(app, "plan-ran")

        // The files arrived: Browse shows them in the other folder.
        goToBrowse(app)
        tap(app, "home.location.UI Test To", "the target location in Browse")
        wait(app, "item.Readme.txt", "the file the sync copied")
        tap(app, "item.Letters", "the folder the sync copied")
        wait(app, "item.Letter 3.txt", "a file inside the copied folder")
        app.terminate()

        // Most of one side goes. The sync runs when the app opens, stops
        // before changing anything, and asks.
        app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "thin", "-FerrySyncs", "list"])
        tap(app, "syncs.review.UI Test From", "the row's Review button", timeout: 120)
        wait(app, "plan.guard.too_many_deletes", "the guard, in words")
        attach(app, "plan-delete-guard")
        scrollAndTap(app, "plan.approve", "Approve")
        wait(app, "plan.result", "the approved run's result", timeout: 120)

        // The files are gone from the other side too, and are in the sync's trash.
        goToBrowse(app)
        tap(app, "home.location.UI Test To", "the target location in Browse")
        wait(app, "item.Readme.txt", "the file that was not deleted")
        tap(app, "item.Letters", "the folder")
        XCTAssertTrue(
            element(app, "item.Letter 3.txt").waitForNonExistence(timeout: FlowTestCase.patience),
            "the deleted file is still there")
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
        // Below the lines for conflicts and issues: brought into view first.
        scrollAndTap(app, "syncs.review.Documents", "Review on the stopped sync")
        let stop = wait(app, "plan.guard.too_many_deletes", "the guard, in words")
        XCTAssertTrue(stop.label.contains("38"), "the guard does not say how many: \(stop.label)")
        XCTAssertTrue(stop.label.contains("NAS"), "the guard does not name the side: \(stop.label)")
        scrollAndTap(app, "plan.approve", "Approve")
        wait(app, "plan.result", "the run's result", timeout: 120)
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
        XCTAssertTrue(keep.waitForExistence(timeout: FlowTestCase.patience))
        // The card is taller by a line now (Compare the Two Versions), and
        // this choice can sit at the edge of the tab bar: brought clear of it.
        reach(app, keep, "Keep the One in the target").tap()
        XCTAssertTrue(card.waitForNonExistence(timeout: FlowTestCase.patience), "the conflict is still open")
        scrollTo(app, "conflicts.settled", "the settled list")
    }

    func testANewSyncRefusesAFolderInsideTheOther() throws {
        let app = preview(["-FerrySyncs", "new"])
        tap(app, "newsync.hub", "the first question")
        tap(app, "syncpicker.location.\(Self.deviceFolder)", "the device's location")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        tap(app, "newsync.target", "the second question")
        tap(app, "syncpicker.location.\(Self.deviceFolder)", "the device's location, again")
        tap(app, "syncpicker.folder.Notes", "a folder inside it")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        wait(app, "newsync.overlap", "the overlap refusal")
        XCTAssertFalse(wait(app, "newsync.save", "Continue").isEnabled, "a sync of a folder into itself can be saved")
        attach(app, "new-sync-overlap")
    }

    func testAFolderInsideAPlaceIsASideNamedByItsPlace() throws {
        let app = preview(["-FerrySyncs", "new"])
        tap(app, "newsync.hub", "the first question")
        tap(app, "syncpicker.location.\(Self.deviceFolder)", "the device's location")
        tap(app, "syncpicker.folder.Notes", "a folder inside it")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        // The side is the place and the path to the folder, and the sync
        // is offered the folder's name.
        let hub = wait(app, "newsync.hub", "what to sync, chosen")
        waitFor(hub, "label CONTAINS '\(Self.deviceFolder) › Notes'", "the side is not named by its place and folder")
        tap(app, "newsync.target", "the second question")
        // The folder is no place of its own: the picker does not offer it.
        wait(app, "syncpicker.location.Archive", "another place")
        XCTAssertFalse(element(app, "syncpicker.location.\(Self.deviceFolder)/Notes").exists)
        tap(app, "syncpicker.location.Archive", "another place")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        XCTAssertFalse(element(app, "newsync.overlap").exists)
        attach(app, "new-sync-folder-side")
        scrollAndTap(app, "newsync.save", "Continue")
        wait(app, "plan.firstrun", "the first-run note")
        attach(app, "plan-folder-side")
    }

    func testARunOfSeveralPlacesSaysHowItWentInEach() throws {
        let app = preview(["-FerrySyncs", "run:201"])
        wait(app, "run.result", "how the run ended")
        let took = scrollTo(app, "run.pair.NAS", "the place that took everything")
        XCTAssertTrue(took.label.contains("47"), "the place does not say what was done there: \(took.label)")
        let waited = scrollTo(app, "run.pair.Archive", "the place that waited")
        XCTAssertTrue(waited.label.contains("Waiting"), "waiting is not said as waiting: \(waited.label)")
        attach(app, "run-place-by-place")
    }

    func testTrashIsEmptiedOnlyAfterSayingHowMuch() throws {
        let app = preview(["-FerrySyncs", "trash:5"])
        wait(app, "trash.summary", "the trash's size")
        tap(app, "trash.emptyall", "Empty")
        let confirm = wait(app, "trash.emptyall.confirm", "the confirmation")
        XCTAssertTrue(confirm.label.contains("3"), "the confirmation does not say how many: \(confirm.label)")
        confirm.tap()
        // What was done is said once; then the trash is empty.
        let done = app.alerts.buttons["OK"].firstMatch
        XCTAssertTrue(done.waitForExistence(timeout: FlowTestCase.patience), "nothing said how much was removed")
        done.tap()
        wait(app, "trash.empty", "the empty state")
    }
}

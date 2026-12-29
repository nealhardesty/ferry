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

    /// Three taps from "these two folders" to "it is syncing" (SPEC
    /// §16.2): a place, a place, Start. Nothing is approved: a first run
    /// that is not risky goes ahead (D-19).
    func testASyncIsMadeInThreeTapsAndRunsAtOnceThenTheDeleteGuardStopsARun() throws {
        // Two real folders in the app's documents, fifteen files in the first.
        var app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerrySyncs", "new"])

        let start = wait(app, "newsync.start", "Start Syncing")
        XCTAssertFalse(start.isEnabled, "a sync with no folders can be started")
        attach(app, "new-sync-empty")
        // One: what to sync.
        tap(app, "newsync.hub.place.UI Test From", "the seeded folder, under Sync this")
        // Two: with what.
        reach(app, "newsync.target.place.UI Test To", "the other seeded folder, under With this").tap()
        // What will happen is said, with every answer already given.
        let summary = wait(app, "newsync.summary", "what will happen")
        waitFor(summary, "label CONTAINS 'Two-way'", "two-way is not the answer already given: \(summary.label)")
        waitFor(summary, "label CONTAINS 'UI Test From and UI Test To'", "the name is not made from the folders")
        XCTAssertFalse(element(app, "newsync.overlap").exists)
        attach(app, "new-sync")
        // Three: start.
        waitFor(start, "isEnabled == true", "two folders are chosen and the sync cannot be started")
        start.tap()

        // The sync's own screen, with the run on it; then how it ended.
        // No plan was shown and nothing was approved.
        wait(app, "syncdetail", "the sync's own screen")
        attach(app, "new-sync-running")
        wait(app, "syncdetail.lastrun", "the run's result", timeout: 120)
        XCTAssertFalse(element(app, "plan.approve").exists, "a first run with nothing risky in it asked for approval")
        attach(app, "new-sync-ran")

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
        tap(app, "syncs.review.UI Test From and UI Test To", "the row's Review button", timeout: 120)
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

    /// One tap (SPEC §16.2): with somewhere to sync to already known, a
    /// folder's menu makes the sync and starts it. No form, no approval;
    /// the files arrive, and the folder is then offered Sync Now.
    func testOneTapOnAFoldersMenuMakesASyncAndItSyncs() throws {
        // Two real folders in the app's documents; the second is where
        // this person syncs to.
        let app = launch([
            "-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerryQuickDestination", "name:UI Test To",
        ])
        goToBrowse(app)
        tap(app, "home.location.UI Test From", "the first folder, in Browse")
        // The one tap.
        wait(app, "item.Letters", "a folder that no sync carries").press(forDuration: 1.0)
        // By its words: a long menu's rows are not all found by identifier.
        let offer = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Sync to UI Test To'")).firstMatch
        XCTAssertTrue(offer.waitForExistence(timeout: FlowTestCase.patience), "the menu has no Sync to ‹destination›")
        XCTAssertTrue(offer.label.contains("UI Test To"), "the row does not say where to: \(offer.label)")
        attach(app, "one-tap-menu")
        offer.tap()

        // Said at the foot of the screen, with Options and Cancel; no
        // sheet, no plan.
        let notice = wait(app, "quicksync.notice", "what one tap did")
        XCTAssertTrue(
            notice.label.contains("Syncing Letters to UI Test To › Letters"),
            "the notice does not say where it is going: \(notice.label)")
        XCTAssertTrue(element(app, "quicksync.options").exists, "the notice has no Options")
        XCTAssertTrue(element(app, "quicksync.cancel").exists, "the notice has no Cancel")
        XCTAssertFalse(element(app, "newsync").exists, "one tap opened the form")
        attach(app, "one-tap-notice")

        // It reaches "in sync" by itself.
        go(app, to: "Syncs")
        let status = wait(app, "syncs.status.Letters", "the new sync, named after the folder")
        waitFor(
            status, "label BEGINSWITH 'Up to date'", "the one-tap sync did not finish: \(status.label)", timeout: 120)
        XCTAssertFalse(element(app, "plan.approve").exists, "a one-tap sync with nothing risky in it asked")
        attach(app, "one-tap-synced")

        // The files are in a folder of the same name at the destination.
        goToBrowse(app)
        goToBrowseHome(app)
        tap(app, "home.location.UI Test To", "the destination, in Browse")
        tap(app, "item.Letters", "the folder one tap made there")
        wait(app, "item.Letter 3.txt", "a file the sync copied")
        // And that folder is now offered Sync Now, with how it stands.
        goBack(app)
        wait(app, "item.Letters", "the synced folder").press(forDuration: 1.0)
        let now = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Sync Now'")).firstMatch
        XCTAssertTrue(now.waitForExistence(timeout: FlowTestCase.patience), "the folder is not offered Sync Now")
        XCTAssertTrue(now.label.contains("Up to date"), "Sync Now does not say how the sync stands: \(now.label)")
        attach(app, "one-tap-sync-now")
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
        goBack(app)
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
        reach(app, keep, "Keep the Version in the target").tap()
        XCTAssertTrue(card.waitForNonExistence(timeout: FlowTestCase.patience), "the conflict is still open")
        scrollTo(app, "conflicts.settled", "the settled list")
    }

    /// A swipe, or on an iPad a tap beside the sheet, closes New Sync only
    /// while nothing was chosen.
    func testNewSyncKeepsWhatWasChosen() {
        func tryToClose(_ app: XCUIApplication) {
            if Self.deviceFolder.contains("iPad") {
                app.coordinate(withNormalizedOffset: CGVector(dx: 0.03, dy: 0.5)).tap()
            } else {
                let bar = app.navigationBars["New Sync"].firstMatch
                    .coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
                bar.press(
                    forDuration: 0.05, thenDragTo: bar.withOffset(CGVector(dx: 0, dy: 700)), withVelocity: .fast,
                    thenHoldForDuration: 0)
            }
        }
        var app = preview(["-FerrySyncs", "new"])
        tap(app, "newsync.hub.place.\(Self.deviceFolder)", "the device's location")
        wait(app, "newsync.hub.chosen", "the chosen folder")
        tryToClose(app)
        XCTAssertFalse(
            element(app, "newsync.start").waitForNonExistence(timeout: 5), "New Sync closed and lost the choice")
        XCTAssertTrue(element(app, "newsync.hub.chosen").exists, "the choice is gone")
        app.terminate()

        app = preview(["-FerrySyncs", "new"])
        wait(app, "newsync.hub.place.\(Self.deviceFolder)", "the list of places")
        tryToClose(app)
        waitGone(element(app, "newsync.start"), "New Sync, in which nothing was chosen")
    }

    func testANewSyncRefusesAFolderInsideTheOther() throws {
        let app = preview(["-FerrySyncs", "new"])
        tap(app, "newsync.hub.place.\(Self.deviceFolder)", "the device's location")
        // The same place again goes inside it: all of it is taken.
        reach(app, "newsync.target.place.\(Self.deviceFolder)", "the device's location, again").tap()
        tap(app, "syncpicker.folder.Notes", "a folder inside it")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        reach(app, "newsync.overlap", "the overlap refusal")
        XCTAssertFalse(
            wait(app, "newsync.start", "Start Syncing").isEnabled, "a sync of a folder into itself can be started")
        attach(app, "new-sync-overlap")
    }

    func testAFolderInsideAPlaceIsASideNamedByItsPlace() throws {
        let app = preview(["-FerrySyncs", "new"])
        // The second button on a place's row goes inside it.
        tap(app, "newsync.hub.inside.\(Self.deviceFolder)", "the way into the device's location")
        tap(app, "syncpicker.folder.Notes", "a folder inside it")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        // The side is the place and the path to the folder.
        chosen(app, "\(Self.deviceFolder) › Notes")
        // The folder is no place of its own: it is not offered as one.
        reach(app, "newsync.target.place.Archive", "another place")
        XCTAssertFalse(element(app, "newsync.target.place.\(Self.deviceFolder)/Notes").exists)
        reach(app, "newsync.target.place.Archive", "another place").tap()
        XCTAssertFalse(element(app, "newsync.overlap").exists)
        // The sync is named after both folders.
        let summary = reach(app, "newsync.summary", "what will happen")
        waitFor(
            summary, "label CONTAINS 'Notes and Archive'", "the name is not made from the folders: \(summary.label)")
        attach(app, "new-sync-folder-side")
        tap(app, "newsync.start", "Start Syncing")
        // It runs at once. These two sample folders share no file, so the
        // run stops to ask (SPEC §6.10): either the sync's screen or its
        // question is where this ends.
        let landed = app.descendants(matching: .any).matching(
            NSPredicate(format: "identifier == 'syncdetail' OR identifier == 'plan.headline'")
        ).firstMatch
        XCTAssertTrue(
            landed.waitForExistence(timeout: FlowTestCase.patience),
            "starting the sync showed neither its screen nor its question")
        attach(app, "sync-folder-side")
    }

    /// Everything a new sync is not asked about is behind More Options,
    /// the first-run switch among it; with the switch on the first run
    /// shows its plan and waits, and says that this is why.
    func testMoreOptionsHoldsTheRestAndAReviewedFirstRunWaits() throws {
        let app = preview(["-FerrySyncs", "new"])
        tap(app, "newsync.hub.place.\(Self.deviceFolder)", "the device's location")
        reach(app, "newsync.target.place.Archive", "another place").tap()
        reach(app, "newsync.more", "Options").tap()
        wait(app, "newsync.options", "Options")
        wait(app, "newsync.name", "the name, made from the folders")
        wait(app, "newsync.mode.twoWay", "the two-way choice")
        let review = reach(app, "syncoptions.review-first-run", "Review the First Run Before It Applies")
        XCTAssertEqual(review.value as? String, "0", "a new sync reviews its first run without being asked to")
        set(review, on: true, "the first-run switch did not go on")
        attach(app, "new-sync-options")
        goBack(app)
        tap(app, "newsync.start", "Start Syncing")
        // It stops, and the plan says why: the sync's own setting.
        wait(app, "plan.guard.first_run", "why it is asking", timeout: 60)
        attach(app, "plan-reviewed-first-run")
        scrollAndTap(app, "plan.approve", "Approve")
        wait(app, "plan.result", "the run's result", timeout: 120)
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
        // What was done is said quietly, with nothing to dismiss; then
        // the trash is empty.
        let said = wait(app, "quicksync.notice", "the notice of how much was removed")
        XCTAssertTrue(said.label.contains("3"), "the notice does not say how many: \(said.label)")
        XCTAssertFalse(app.alerts.firstMatch.exists, "success asked to be dismissed")
        wait(app, "trash.empty", "the empty state")
    }

    /// The owner's complaint (2026-12-27): removing a location a sync
    /// uses was a long way round that ended in a refusal. Now it is on
    /// the location's own row, and the one question takes the sync too.
    func testALocationASyncUsesIsRemovedFromItsRowWithItsSync() throws {
        let app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerrySyncs", "new"])
        tap(app, "newsync.hub.place.UI Test From", "the seeded folder")
        reach(app, "newsync.target.place.UI Test To", "the other seeded folder").tap()
        tap(app, "newsync.start", "Start Syncing")
        wait(app, "syncdetail.lastrun", "the run's result", timeout: 120)

        go(app, to: "Browse")
        goToBrowseHome(app)
        let row = reach(app, "home.location.UI Test To", "the location's row")
        row.press(forDuration: 1.0)
        // Two taps: Remove, and the one question's answer.
        tap(app, "location.menu.remove", "Remove Location in the row's menu")
        let confirm = app.buttons["Remove Location and 1 Sync"].firstMatch
        XCTAssertTrue(
            confirm.waitForExistence(timeout: FlowTestCase.patience),
            "the question does not offer to remove the location with its sync")
        attach(app, "remove-location-with-sync")
        confirm.tap()
        waitGone(element(app, "home.location.UI Test To"), "the removed location's row")
        XCTAssertTrue(element(app, "home.location.UI Test From").exists, "the other location went too")
        go(app, to: "Syncs")
        // Syncs was left on the sync's own screen: back to the list.
        if !element(app, "syncs.new").waitForExistence(timeout: 5) { backButton(app)?.tap() }
        // Other tests' syncs may be in this simulator: this one's is gone.
        _ = element(app, "syncs.new").waitForExistence(timeout: FlowTestCase.patience)
        XCTAssertFalse(
            app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'UI Test To'")).firstMatch
                .waitForExistence(timeout: 3),
            "the sync that used the removed location is still listed")
    }
}

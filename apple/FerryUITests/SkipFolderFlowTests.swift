import XCTest

/// Folders that are not synced (SPEC §6.15), over the real core and the
/// two seeded folders of `-FerrySyncSeed`.
final class SkipFolderFlowTests: FlowTestCase {
    private func twoFolders() -> XCUIApplication {
        let app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerrySyncs", "new"])
        tap(app, "newsync.hub.place.UI Test From", "the seeded folder")
        reach(app, "newsync.target.place.UI Test To", "the other seeded folder").tap()
        return app
    }

    private func start(_ app: XCUIApplication) {
        tap(app, "newsync.start", "Start Syncing")
        wait(app, "syncdetail", "the sync's own screen")
        wait(app, "syncdetail.lastrun", "the run's result", timeout: 120)
    }

    /// One tap on a folder: no question, said at the foot of the screen,
    /// and taken back by Undo. Skipped again, it is on the sync's Not
    /// Synced list, and Sync This Again takes it off.
    func testOneTapSkipsAFolderAndUndoSyncsItAgain() throws {
        let app = twoFolders()
        start(app)
        go(app, to: "Browse")
        goToBrowseHome(app)
        tap(app, "home.location.UI Test To", "the second folder, in Browse")

        func skip() {
            wait(app, "item.Letters", "the synced folder").press(forDuration: 1.0)
            button(app, "Don't Sync This").tap()
            let notice = wait(app, "skip.notice", "what one tap did")
            XCTAssertTrue(notice.label.contains("The copies stay"), "the notice does not say so: \(notice.label)")
        }
        skip()
        XCTAssertFalse(element(app, "skip.sheet").exists, "one tap asked something")
        XCTAssertFalse(element(app, "dontsync").exists, "one tap asked about the copies")
        XCTAssertTrue(element(app, "skip.remove-copies").exists, "the notice has no Remove Copies")
        attach(app, "skip-notice")
        // At once: the notice goes by itself after a few seconds.
        tap(app, "skip.undo", "Undo")
        waitGone(element(app, "skip.undo"), "the notice")
        let row = element(app, "item.Letters")
        waitFor(row, "NOT (label CONTAINS 'not syncing')", "the row still says it is not synced")

        skip()
        waitFor(row, "label CONTAINS 'not syncing'", "the row does not say it is not synced: \(row.label)")
        go(app, to: "Syncs")
        // An iPhone is still on the sync's own screen; an iPad lists them.
        if !element(app, "syncdetail").waitForExistence(timeout: 5) {
            tap(app, "syncs.row.UI Test From and UI Test To", "the sync's row")
        }
        reach(app, "syncdetail.exclusions", "Not Synced").tap()
        let listed = wait(app, "exclusions.row.Letters", "the folder on the list")
        XCTAssertTrue(listed.label.contains("UI Test To"), "the list does not say whose file it is: \(listed.label)")
        attach(app, "skip-not-synced")
        tap(app, "exclusions.include", "Sync This Again")
        waitGone(listed, "the folder on the list")
    }

    /// A folder switched off while the sync is made never arrives.
    func testANewSyncSkipsAFolderFromTheStart() throws {
        let app = twoFolders()
        reach(app, "newsync.skip", "Skip Folders").tap()
        let letters = wait(app, "skipfolders.sync.Letters", "the folder's switch")
        XCTAssertEqual(isOn(letters), true, "a folder is not on to begin with")
        set(letters, on: false, "the folder's switch")
        attach(app, "skip-new-sync")
        goBack(app)
        start(app)
        go(app, to: "Browse")
        goToBrowseHome(app)
        tap(app, "home.location.UI Test To", "the second folder, in Browse")
        wait(app, "item.Readme.txt", "the file that is synced")
        let row = wait(app, "item.Letters", "the folder's place")
        waitFor(row, "label CONTAINS 'Not on this device'", "the folder came over: \(row.label)")
        attach(app, "skip-new-sync-ran")
    }
}

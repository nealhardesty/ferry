import XCTest

/// Where the three halves of the app meet: Browse's menus start a sync, a
/// conflict's version opens in Browse's viewer, and a synced folder's rows
/// carry the sync's marks.
final class IntegrationFlowTests: FlowTestCase {
    // MARK: Over the real core

    /// A mirror whose second folder holds a file the first does not: the
    /// first run leaves it as a conflict (a first run deletes nothing). The
    /// file opens in the viewer from the inbox, is marked in Browse, and is
    /// settled.
    func testAConflictsVersionOpensInTheViewerAndIsMarkedInBrowse() throws {
        var app = launch([
            "-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerrySyncSeed", "stray", "-FerrySyncs", "new",
        ])
        tap(app, "newsync.hub.place.UI Test From", "the seeded folder")
        reach(app, "newsync.target.place.UI Test To", "the other seeded folder").tap()
        reach(app, "newsync.more", "Options").tap()
        reach(app, "newsync.mode.mirror", "the mirror choice").tap()
        app.navigationBars.buttons.firstMatch.tap()
        tap(app, "newsync.start", "Start Syncing")
        // A first run that would raise a conflict is one of the few that
        // asks (D-19), and it says why, with the number.
        let why = wait(app, "plan.guard.first_run_conflicts", "why the first run is asking", timeout: 120)
        XCTAssertTrue(why.label.contains("1 file"), "the reason does not say how many: \(why.label)")
        attach(app, "mirror-first-run-asks")
        reach(app, "plan.approve", "Approve").tap()
        wait(app, "plan.result", "the run's result", timeout: 120)
        app.terminate()

        // The inbox holds the stray file, with the version in the second folder.
        app = launch(["-FerryWelcome", "skip", "-FerrySyncs", "conflicts"])
        wait(app, "conflicts", "the inbox")
        let card = wait(app, "conflicts.card.Stray note.txt", "the conflict over the stray file")
        attach(app, "conflict")
        tap(app, "conflicts.open", "Open, on the version that exists")
        wait(app, "viewer.screen", "the viewer")
        wait(app, "viewer.text", "the text viewer")
        let page = element(app, "editor.text")
        XCTAssertTrue(page.waitForExistence(timeout: FlowTestCase.patience), "the text is missing")
        waitFor(page, "value CONTAINS 'Left behind in the second folder.'", "the version's own text is not shown")
        attach(app, "conflict-version")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")

        // In Browse the file carries the conflict's mark, said in words.
        goToBrowseHome(app)
        tap(app, "home.location.UI Test To", "the second folder")
        let row = wait(app, "item.Stray note.txt", "the stray file")
        waitFor(row, "label CONTAINS 'Conflict'", "the row does not say it is in conflict: \(row.label)")
        attach(app, "conflict-mark")
        // And, being inside a sync, it can be left out of it.
        row.press(forDuration: 1.0)
        let leaveOut = button(app, "Don't Sync This")
        attach(app, "sync-menu")
        dismissMenu(app, showing: leaveOut)

        // Settled from the inbox: keep the stray file where it is.
        go(app, to: "Syncs")
        wait(app, "conflicts", "the inbox, where it was left")
        let keep = app.buttons.matching(identifier: "conflicts.keeptarget").firstMatch
        waitHittable(keep, "Keep the one in the second folder")
        keep.tap()
        waitGone(card, "the settled conflict")
    }

    // MARK: Over the stand-in core

    /// A folder on a server, long-pressed: Mirror to On My iPhone… opens New
    /// Sync with the folder filled in and the mode chosen.
    func testKeepOnThisDeviceStartsASyncFromBrowse() throws {
        let app = launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "2:"])
        wait(app, "item.Documents", "a folder on the server").press(forDuration: 1.0)
        button(app, "Mirror to On My iPhone…").tap()
        wait(app, "newsync", "New Sync")
        let hub = wait(app, "newsync.hub.chosen", "what to sync")
        waitFor(hub, "label CONTAINS 'Documents'", "the folder is not filled in: \(hub.label)")
        attach(app, "keep-on-this-device")
        // One question is left: where to put it.
        XCTAssertFalse(
            wait(app, "newsync.start", "Start Syncing").isEnabled, "a sync with one side can be started")
    }

    /// Any folder, on the device too: Sync This Folder… opens New Sync
    /// with it as the first side, so that the other side and Start are
    /// all that is left.
    func testSyncThisFolderStartsASyncFromAnyFolderWithItsSideFilledIn() throws {
        // Over the real core and two seeded folders no sync carries: a
        // folder inside a sync is offered Sync Now and nothing else.
        let app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh"])
        go(app, to: "Browse")
        goToBrowseHome(app)
        tap(app, "home.location.UI Test From", "the first folder, in Browse")
        wait(app, "item.Letters", "a folder that no sync carries").press(forDuration: 1.0)
        // "Sync This Folder…", or "Sync to Another Place…" beneath a
        // one-tap row: the same way into New Sync. By its words: a long
        // menu's rows are not all found by identifier.
        let choose = app.buttons.matching(
            NSPredicate(format: "label BEGINSWITH 'Sync This Folder' OR label BEGINSWITH 'Sync to Another Place'")
        ).firstMatch
        XCTAssertTrue(choose.waitForExistence(timeout: FlowTestCase.patience), "the menu has no way into New Sync")
        choose.tap()
        wait(app, "newsync", "New Sync")
        let hub = wait(app, "newsync.hub.chosen", "what to sync")
        waitFor(hub, "label CONTAINS 'Letters'", "the folder is not filled in: \(hub.label)")
        let summary = reach(app, "newsync.target.place.UI Test To", "a place for the other side")
        summary.tap()
        attach(app, "sync-this-folder")
        let start = wait(app, "newsync.start", "Start Syncing")
        waitFor(start, "isEnabled == true", "one tap after the folder's menu, the sync cannot be started")
    }

    /// A file inside a synced folder: Don't Sync This asks whether to keep
    /// or remove the copies before leaving it out.
    func testDontSyncThisAsksAboutTheCopies() throws {
        let app = launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "1:Notes"])
        wait(app, "item.Ideas.txt", "a file in a synced folder").press(forDuration: 1.0)
        button(app, "Don't Sync This").tap()
        wait(app, "dontsync", "the sheet that asks")
        wait(app, "dontsync.remove", "Remove the Copies")
        attach(app, "dont-sync-this")
        tap(app, "dontsync.keep", "Keep the Copies")
        wait(app, "dontsync.done", "what was done")
        tap(app, "dontsync.close", "Done")
        waitGone(element(app, "dontsync"), "the sheet")
    }

    /// A vault's encrypted files and a folder a sync was pointed at are not
    /// places in Browse, until Settings says to list them.
    func testStorageLocationsAreLeftOutUntilAsked() throws {
        let app = launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerrySheet", "create-vault:1"])
        createVault(app, named: "Letters")
        tap(app, "vault.created.done", "Done")
        reach(app, "home.location.Letters", "the new vault in the list of places")
        XCTAssertFalse(element(app, "home.location.Letters (encrypted files)").exists)
        openSettings(app)
        tap(app, "settings.files", "Files and Transfers")
        let toggle = reach(app, "settings.files.storage-locations", "Show Vaults' Encrypted Files")
        XCTAssertEqual(toggle.value as? String, "0")
        turnOn(toggle, "the switch did not go on")
        app.navigationBars.buttons.firstMatch.tap()
        tap(app, "settings.done", "Done")
        reach(app, "home.location.Letters (encrypted files)", "the vault's encrypted files, now listed")
    }
}

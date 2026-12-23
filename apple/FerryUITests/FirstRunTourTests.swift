import XCTest

/// The app as a first-time user meets it, end to end over the **real
/// core**: Welcome, a first file, a sync between two folders on the device,
/// its first run approved, an edit that the next run carries across,
/// Transfers, and Settings down to the app lock. Every main screen it
/// passes is pictured (`make ios-test SHOTS=<folder>`).
final class FirstRunTourTests: FlowTestCase {
    func testAFirstHourWithFerry() throws {
        let app = launch(["-FerryFreshStart", "YES"])
        wait(app, "welcome.start", "Welcome")
        attach(app, "tour-01-welcome")
        walkThroughWelcome(app)

        // The first location, empty, and a first file in it.
        wait(app, "folder.empty", "the first location, empty")
        attach(app, "tour-02-empty-folder")
        newTextFile(app, named: "Journal", saying: "First line.")
        attach(app, "tour-03-folder")

        // A sync, from nothing: this folder, into one private to Ferry.
        go(app, to: "Syncs")
        wait(app, "syncs.empty", "the Syncs place, empty")
        attach(app, "tour-04-syncs-empty")
        button(app, "New Sync").tap()
        tap(app, "newsync.hub", "the first question")
        attach(app, "tour-05-sync-what")
        tap(app, SetupNames.ownFolder(app, prefix: "syncpicker.location."), "Ferry's own folder")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        tap(app, "newsync.target", "the second question")
        wait(app, "syncpicker.private", "Private in Ferry")
        attach(app, "tour-06-sync-where")
        tap(app, "syncpicker.private", "Private in Ferry")
        _ = reach(app, "newsync.mode.twoWay", "the two-way choice")
        attach(app, "tour-07-new-sync")
        // The name is further down the form, suggested from the folder.
        retype(app, "newsync.name", "Everyday", "the sync's name")
        reach(app, "newsync.save", "Continue").tap()

        // The plan first: a first run deletes nothing, and nothing has happened yet.
        wait(app, "plan.firstrun", "the first-run note")
        attach(app, "tour-08-plan")
        reach(app, "plan.approve", "Approve").tap()
        wait(app, "plan.result", "the run's result", timeout: 120)
        attach(app, "tour-09-ran")

        // The file is in the other folder.
        goToBrowseHome(app)
        attach(app, "tour-10-browse-home")
        tap(app, "home.location.Everyday (Private in Ferry)", "the private folder")
        wait(app, "item.Journal.txt", "the file the sync copied")

        // An edit on the first side.
        goToBrowseHome(app)
        tap(app, SetupNames.ownFolder(app), "Ferry's own folder")
        tap(app, "item.Journal.txt", "the file")
        wait(app, "viewer.text", "the text viewer")
        tap(app, "editor.edit", "Edit")
        let page = element(app, "editor.text")
        page.tap()
        waitForKeyboard(app)
        page.typeText("Second line. ")
        attach(app, "tour-11-editor")
        let save = wait(app, "editor.save", "Save")
        waitFor(save, "isEnabled == true", "typing did not make the file saveable")
        save.tap()
        waitFor(save, "isEnabled == false", "the file was not saved")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the editor")

        // The next run carries it across, with no question this time.
        goToSyncsHome(app)
        let run = wait(app, "syncs.run.Everyday", "Run, on the sync's row")
        attach(app, "tour-12-syncs")
        run.tap()
        let status = element(app, "syncs.status.Everyday")
        waitFor(status, "label BEGINSWITH 'Up to date'", "the run did not end up to date", timeout: 120)
        tap(app, "syncs.row.Everyday", "the sync's row")
        wait(app, "syncdetail", "the sync's own screen")
        attach(app, "tour-13-sync-detail")

        goToBrowseHome(app)
        tap(app, "home.location.Everyday (Private in Ferry)", "the private folder")
        tap(app, "item.Journal.txt", "the synced file")
        wait(app, "viewer.text", "the text viewer")
        waitFor(
            element(app, "editor.text"), "value CONTAINS 'Second line.'", "the edit did not reach the other folder")
        attach(app, "tour-14-synced-edit")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")

        // Transfers: nothing was queued by hand, and it says so. With
        // nothing running the toolbar has no ring; the folder's menu
        // leads there.
        tap(app, "folder.menu", "the folder's menu")
        menuItem(app, "Transfers").tap()
        wait(app, "transfers.empty", "Transfers, with nothing in it")
        attach(app, "tour-15-transfers")
        tap(app, "transfers.done", "Done")

        // Recents holds what was opened.
        go(app, to: "Recents")
        wait(app, "recents.list", "Recents")
        attach(app, "tour-16-recents")

        // Settings, screen by screen.
        goToBrowseHome(app)
        tap(app, "root.settings", "Settings")
        wait(app, "settings.places", "Settings")
        attach(app, "tour-17-settings")
        for (row, name) in [
            ("settings.places", "places"), ("settings.vaults", "vaults"), ("settings.appearance", "appearance"),
            ("settings.files", "files"), ("settings.handbook", "handbook"), ("settings.diagnostics", "diagnostics"),
            ("settings.about", "about"),
        ] {
            reach(app, row, "the \(name) row").tap()
            waitGone(element(app, "settings.done"), "Settings' first screen", timeout: 10)
            attach(app, "tour-18-settings-\(name)")
            app.navigationBars.buttons.firstMatch.tap()
            wait(app, "settings.done", "Settings' first screen")
        }

        // The app lock: a simulator has no passcode, and the app says what
        // is missing instead of switching on a lock nothing could open.
        reach(app, "settings.security", "Security").tap()
        let lock = wait(app, "settings.security.app-lock", "the app lock's switch")
        let notice = element(app, "settings.security.notice")
        let answered = NSPredicate { _, _ in notice.exists || (lock.value as? String) == "1" }
        // A tap that lands while the form is still settling is taken by
        // the form: tapped again until the app has answered either way.
        for _ in 0..<4 {
            lock.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
            let heard = XCTNSPredicateExpectation(predicate: answered, object: nil)
            if XCTWaiter().wait(for: [heard], timeout: 5) == .completed { break }
        }
        if notice.exists {
            waitFor(lock, "value == '0'", "the app lock went on with nothing to unlock it")
        } else if (lock.value as? String) == "1" {
            // A device that knew its owner without asking: off again.
            flip(lock)
        } else {
            // The system is asking for the device's passcode, in a sheet
            // of its own that the test cannot answer. Closed unanswered,
            // the lock stays off.
            attach(app, "tour-19-security-asked")
            let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
            let close = system.buttons.matching(NSPredicate(format: "label IN {'Cancel', 'Close'}")).firstMatch
            if close.waitForExistence(timeout: 5) {
                close.tap()
            } else {
                system.coordinate(withNormalizedOffset: CGVector(dx: 0.095, dy: 0.108)).tap()
            }
            waitHittable(lock, "the app lock's switch, after the system's question was closed")
            waitFor(lock, "value == '0'", "the app lock went on though nobody proved who they were")
        }
        attach(app, "tour-19-security")
    }
}

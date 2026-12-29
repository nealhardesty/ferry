import XCTest

/// Phase 3's screens that need no new core call, over the stand-in core:
/// the iPad's one sidebar, a conflict's two versions, the tree and the
/// slideshow, and something shared to Ferry.
final class LocalFlowTests: FlowTestCase {
    private func preview(_ arguments: [String] = []) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES"] + arguments)
    }

    /// Waits for something no one element's properties say.
    private func eventually(
        _ what: String, file: StaticString = #filePath, line: UInt = #line, _ condition: @escaping @MainActor () -> Bool
    ) {
        let met = XCTNSPredicateExpectation(
            predicate: NSPredicate { _, _ in MainActor.assumeIsolated { condition() } }, object: nil)
        if XCTWaiter().wait(for: [met], timeout: FlowTestCase.patience) != .completed {
            XCTFail(what, file: file, line: line)
        }
    }

    /// Control Command S, until what it should bring is there to be
    /// tapped. Pressed a second time if the first brought nothing: once,
    /// in portrait straight after a rotation, the simulator's keyboard
    /// did not deliver the first press.
    private func pressSidebarKeys(
        _ app: XCUIApplication, until wanted: XCUIElement, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let there = NSPredicate(format: "exists == true AND isHittable == true")
        // A press that arrives late and a second press sent meanwhile undo
        // each other: each press is given its time, twice over, before
        // another is sent.
        for _ in 0..<3 {
            app.typeKey("s", modifierFlags: [.control, .command])
            for _ in 0..<2 {
                let seen = XCTNSPredicateExpectation(predicate: there, object: wanted)
                if XCTWaiter().wait(for: [seen], timeout: 10) == .completed { return }
            }
        }
        waitHittable(wanted, what, file: file, line: line)
    }

    /// Every control that opens or closes a sidebar, but the one that only
    /// carries the keyboard shortcut and is not on screen.
    private func sidebarControls(_ app: XCUIApplication) -> Int {
        app.buttons.matching(
            NSPredicate(format: "label CONTAINS[c] 'sidebar' AND label != 'Show or Hide the Sidebar'")
        ).count
    }

    /// SPEC §16.1: on iPad there is one sidebar and no tab bar. It closes
    /// and opens by its button, by the keyboard and by a swipe from the
    /// edge, in both orientations.
    func testOnIPadThereIsOneSidebarAndItClosesAndOpens() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .pad,
            "SKIPPED: the sidebar is an iPad matter. Run with DEVICE=\"iPad Pro 11-inch (M5)\".")
        defer { XCUIDevice.shared.orientation = .portrait }
        for (orientation, name) in [(UIDeviceOrientation.landscapeLeft, "landscape"), (.portrait, "portrait")] {
            XCUIDevice.shared.orientation = orientation
            // A fresh window each time: what the last one remembered is
            // not this test's business.
            let app = preview(["-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerrySidebar", "open"])
            let home = wait(app, "browse.home", "the sidebar, \(name)")
            let hide = wait(app, "browse.sidebar.hide", "the button that closes the sidebar, \(name)")
            wait(app, "item.Photos", "the folder beside the sidebar, \(name)")
            attach(app, "sidebar-open-\(name)")

            // One sidebar, and nothing else to navigate by: no tab bar, at
            // the top or anywhere, and nothing that offers another sidebar.
            XCTAssertEqual(app.tabBars.count, 0, "there is a tab bar on an iPad at full width, \(name)")
            for place in ["Browse", "Recents"] {
                let tab = app.buttons.matching(NSPredicate(format: "label == %@", place)).firstMatch
                if tab.exists, let frame = placed(tab) {
                    XCTAssertGreaterThan(frame.minY, 110, "\(place) is still in a bar along the top, \(name)")
                }
            }
            XCTAssertFalse(element(app, "browse.sidebar.show").exists, "Show Sidebar is offered while it is open")
            XCTAssertEqual(sidebarControls(app), 1, "more than one control opens or closes a sidebar, \(name)")
            let edge = try XCTUnwrap(placed(home)).minX
            XCTAssertLessThan(edge, 8, "something is to the left of the sidebar, \(name)")
            // Settings is reached from the sidebar.
            XCTAssertTrue(wait(app, "root.settings", "Settings, in the sidebar's bar, \(name)").isHittable)

            // Closed by its button: the folder has the whole width.
            hide.tap()
            let show = wait(app, "browse.sidebar.show", "Show Sidebar in the folder's bar, \(name)")
            waitFor(hide, "exists == false OR isHittable == false", "the sidebar did not leave, \(name)")
            let photos = element(app, "item.Photos")
            eventually("the folder did not take the whole width, \(name)") { (self.placed(photos)?.minX ?? 999) < 60 }
            attach(app, "sidebar-closed-\(name)")

            // Opened by the same button, closed and opened by the keyboard.
            show.tap()
            waitHittable(hide, "the sidebar, opened by its button, \(name)")
            pressSidebarKeys(app, until: show, "Show Sidebar after Control Command S, \(name)")
            // A swipe in from the leading edge brings it back too.
            let window = app.windows.firstMatch
            window.coordinate(withNormalizedOffset: CGVector(dx: 0.0, dy: 0.5))
                .withOffset(CGVector(dx: 4, dy: 0))
                .press(
                    forDuration: 0.1, thenDragTo: window.coordinate(withNormalizedOffset: CGVector(dx: 0.45, dy: 0.5)))
            waitHittable(hide, "the sidebar, opened by a swipe from the edge, \(name)")
            pressSidebarKeys(app, until: show, "Show Sidebar after a second Control Command S, \(name)")
            pressSidebarKeys(app, until: hide, "the sidebar, opened by Control Command S, \(name)")
            app.terminate()
        }
    }

    /// SPEC §16.1: Syncs and Recents are reached from the sidebar and take
    /// the width beside it; each sync is in the sidebar with a button of
    /// its own; where the app is, is marked; and with the sidebar closed
    /// every place has the button that brings it back.
    func testOnIPadSyncsAndRecentsAreReachedFromTheSidebar() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .pad,
            "SKIPPED: the sidebar is an iPad matter. Run with DEVICE=\"iPad Pro 11-inch (M5)\".")
        defer { XCUIDevice.shared.orientation = .portrait }
        for (orientation, name) in [(UIDeviceOrientation.landscapeLeft, "landscape"), (.portrait, "portrait")] {
            XCUIDevice.shared.orientation = orientation
            let app = preview(["-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerrySidebar", "open"])
            wait(app, "item.Photos", "a folder, to begin with, \(name)")

            // Syncs: the list, beside the sidebar, which stays.
            let syncs = sidebarRow(app, "sidebar.syncs", "Syncs, in the sidebar, \(name)")
            XCTAssertFalse(syncs.isSelected, "Syncs is marked while a folder shows, \(name)")
            syncs.tap()
            wait(app, "syncs.list", "the list of syncs, \(name)")
            waitFor(syncs, "isSelected == true", "Syncs is not marked as where the app is, \(name)")
            XCTAssertTrue(element(app, "browse.sidebar.hide").isHittable, "the sidebar left when Syncs was chosen")
            let sidebarEdge = try XCUnwrapFrame(placed(element(app, "browse.home"))).maxX
            // What the list holds is beside the sidebar. (The list's own
            // frame is the whole window's in landscape: the system lets a
            // place run under the sidebar's glass and insets what is in it.)
            let first = wait(app, "syncs.status.Notes", "the first sync in the list, \(name)")
            eventually("Syncs is drawn under the sidebar, \(name)") {
                (self.placed(first)?.minX ?? -1) >= sidebarEdge - 2
            }
            XCTAssertEqual(app.tabBars.count, 0, "Syncs brought a tab bar, \(name)")
            XCTAssertEqual(sidebarControls(app), 1, "Syncs offers a second sidebar control, \(name)")
            attach(app, "sidebar-syncs-\(name)")

            // One sync, straight from the sidebar: its own screen, and it
            // is the one marked.
            let row = sidebarRow(app, "sidebar.sync.Notes", "a sync, in the sidebar")
            row.tap()
            wait(app, "syncdetail", "the sync's own screen, \(name)")
            waitFor(row, "isSelected == true", "the sync is not marked as the one shown, \(name)")
            // Its button in the sidebar runs it without leaving.
            wait(app, "sidebar.sync.run.Notes", "Run, on the sync's row in the sidebar")
            attach(app, "sidebar-sync-\(name)")

            // Recents, the same way.
            let recents = sidebarRow(app, "sidebar.recents", "Recents, in the sidebar")
            recents.tap()
            wait(app, "recents.list", "Recents, \(name)")
            waitFor(recents, "isSelected == true", "Recents is not marked as where the app is, \(name)")
            attach(app, "sidebar-recents-\(name)")

            // Closed, the place keeps the whole width and carries the
            // button that brings the sidebar back.
            tap(app, "browse.sidebar.hide", "the button that closes the sidebar")
            let show = wait(app, "browse.sidebar.show", "Show Sidebar, in Recents' bar, \(name)")
            attach(app, "sidebar-closed-recents-\(name)")
            show.tap()
            waitHittable(element(app, "browse.sidebar.hide"), "the sidebar, back, \(name)")

            // And back to a folder, by a location.
            sidebarRow(app, "home.location.\(Self.deviceFolder)", "a location, in the sidebar").tap()
            wait(app, "item.Photos", "the folder again, \(name)")
            waitFor(recents, "isSelected == false", "Recents is still marked, \(name)")
            app.terminate()
        }
    }

    /// SPEC §16.1: where there is a tab bar, Settings is in it, set apart;
    /// tapping it presents Settings over the place that was showing, and
    /// that place is still the one selected afterwards.
    func testSettingsIsInTheTabBarAndSelectsNothing() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .phone,
            "SKIPPED: the tab bar is the iPhone's. Run with the default device.")
        let app = preview(["-FerryWelcome", "skip", "-FerrySyncs", "list"])
        wait(app, "syncs.list", "the list of syncs")
        let syncs = app.tabBars.buttons["Syncs"].firstMatch
        XCTAssertTrue(syncs.waitForExistence(timeout: FlowTestCase.patience), "there is no tab bar")
        XCTAssertTrue(syncs.isSelected, "Syncs is not the selected tab")
        let settings = app.tabBars.buttons["Settings"].firstMatch
        XCTAssertTrue(settings.exists, "Settings is not in the tab bar")
        // It is at the bar's trailing end, after the three places.
        let recents = app.tabBars.buttons["Recents"].firstMatch
        XCTAssertGreaterThan(
            try XCUnwrapFrame(placed(settings)).minX, try XCUnwrapFrame(placed(recents)).maxX - 1,
            "Settings is not after the three places")
        // No screen's top bar carries a gear any more.
        XCTAssertEqual(
            app.navigationBars.buttons.matching(NSPredicate(format: "label == 'Settings'")).count, 0,
            "a top bar still carries Settings")
        attach(app, "tabbar-settings")

        settings.tap()
        _ = reach(app, "settings.about", "Settings")
        attach(app, "tabbar-settings-open")
        tap(app, "settings.done", "Done")
        waitGone(element(app, "settings.done"), "Settings")
        // Still Syncs, and still its list: no empty page was landed on.
        wait(app, "syncs.list", "the list of syncs, after Settings")
        waitFor(syncs, "isSelected == true", "closing Settings left another tab selected")
        XCTAssertFalse(settings.isSelected, "Settings became the selected tab")

        // The same from Browse.
        app.tabBars.buttons["Browse"].firstMatch.tap()
        wait(app, "browse.home", "Browse")
        settings.tap()
        _ = reach(app, "settings.about", "Settings, from Browse")
        tap(app, "settings.done", "Done")
        wait(app, "browse.home", "Browse, after Settings")
    }

    /// SPEC §16.1, the status strip: what is syncing is said in one line
    /// above the tab bar, never over the top of the screen; it opens a
    /// list of what is running, each with its Stop.
    func testTheStatusStripSitsAboveTheTabBarAndCoversNothing() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .phone,
            "SKIPPED: this is the strip above the tab bar. The iPad's is in testOnIPadTheStatusStripIsInTheSidebar.")
        // The sample syncs: one of them is running, slowly enough to
        // outlast this test. At its usual pace it ends some twenty seconds
        // after launch, and every step below then raced it (the failure
        // on CI, 2026-12-28).
        let app = preview(["-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerryPreviewPace", "20000"])
        wait(app, "item.Photos", "a folder")
        let strip = wait(app, "strip.running", "the status strip")
        XCTAssertTrue(strip.label.contains("Syncing"), "the strip does not say what is syncing: \(strip.label)")
        let frame = try XCUnwrapFrame(placed(strip))
        let screen = app.windows.firstMatch.frame
        XCTAssertGreaterThan(frame.minY, screen.height * 0.7, "the strip is not at the foot of the screen")
        let bar = try XCUnwrapFrame(placed(app.tabBars.firstMatch))
        XCTAssertLessThanOrEqual(frame.maxY, bar.maxY, "the strip is below the tab bar")
        // It covers no control: the folder's bar and every tab still take a tap.
        XCTAssertTrue(element(app, "folder.menu").isHittable, "the folder's menu is covered")
        for tab in ["Browse", "Syncs", "Recents", "Settings"] {
            XCTAssertTrue(app.tabBars.buttons[tab].firstMatch.isHittable, "the \(tab) tab is covered by the strip")
        }
        // The same strip in every place.
        go(app, to: "Recents")
        wait(app, "recents.list", "Recents")
        XCTAssertTrue(strip.waitForExistence(timeout: 10), "the strip is not shown in Recents")
        attach(app, "strip-iphone")

        strip.tap()
        wait(app, "strip.sheet", "what is syncing now")
        wait(app, "strip.sheet.stop.Photos to NAS", "Stop, for the sync that is running")
        attach(app, "strip-sheet")
        tap(app, "strip.sheet.syncs", "Show All Syncs")
        wait(app, "syncs.list", "the list of syncs")
        XCTAssertTrue(app.tabBars.buttons["Syncs"].firstMatch.isSelected, "Show All Syncs did not go to Syncs")
    }

    /// The list of what is syncing stays up when the last run ends: it
    /// used to be presented by the strip, and went with it, from under
    /// the person's hand.
    func testTheListOfWhatIsSyncingStaysWhenTheLastRunEnds() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .phone,
            "SKIPPED: this opens the list from the strip above the tab bar, which an iPad does not have.")
        // Slow until the list is open, so that opening it races nothing.
        let app = preview(["-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerryPreviewPace", "3000"])
        tap(app, "strip.running", "the status strip")
        wait(app, "strip.sheet", "what is syncing now")
        // Stop ends the run now: no waiting for the sample to play out.
        tap(app, "strip.sheet.stop.Photos to NAS", "Stop")
        wait(app, "strip.sheet.idle", "that nothing is syncing, in the list that is still up")
        XCTAssertTrue(element(app, "strip.sheet.done").exists, "the list lost its Done")
        tap(app, "strip.sheet.syncs", "Show All Syncs")
        wait(app, "syncs.list", "the list of syncs")
    }

    /// SPEC §16.1: on iPad the strip is the foot of the sidebar, and with
    /// the sidebar closed a pill in the corner that covers no row.
    func testOnIPadTheStatusStripIsInTheSidebar() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .pad,
            "SKIPPED: the sidebar is an iPad matter. Run with DEVICE=\"iPad Pro 11-inch (M5)\".")
        let app = preview(["-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerrySidebar", "open"])
        wait(app, "item.Photos", "a folder")
        let strip = wait(app, "strip.running", "the status strip")
        let sidebar = try XCUnwrapFrame(placed(element(app, "browse.home")))
        var frame = try XCUnwrapFrame(placed(strip))
        XCTAssertLessThanOrEqual(frame.maxX, sidebar.maxX + 2, "the strip is not inside the sidebar")
        XCTAssertGreaterThan(frame.minY, app.windows.firstMatch.frame.height * 0.7, "the strip is not at the foot")
        attach(app, "strip-ipad-sidebar")

        tap(app, "browse.sidebar.hide", "the button that closes the sidebar")
        wait(app, "browse.sidebar.show", "Show Sidebar")
        waitHittable(strip, "the strip, as a pill, with the sidebar closed")
        frame = try XCUnwrapFrame(placed(strip))
        XCTAssertGreaterThan(frame.minY, app.windows.firstMatch.frame.height * 0.7, "the pill is not at the foot")
        XCTAssertLessThan(frame.minX, 80, "the pill is not at the leading corner")
        attach(app, "strip-ipad-pill")
        strip.tap()
        wait(app, "strip.sheet", "what is syncing now")
        tap(app, "strip.sheet.done", "Done")
    }

    private func XCUnwrapFrame(_ frame: CGRect?, file: StaticString = #filePath, line: UInt = #line) throws -> CGRect {
        try XCTUnwrap(frame, "the element has no place on screen", file: file, line: line)
    }

    /// SPEC §16.2, Conflicts: the two versions side by side, the line
    /// comparison for text, and a choice that settles it.
    func testAConflictShowsBothVersionsAComparisonAndSettles() throws {
        let app = preview(["-FerrySyncs", "conflict:2"])
        wait(app, "conflict.detail", "the conflict's screen")
        wait(app, "conflict.version.hub", "the first version")
        wait(app, "conflict.version.target", "the second version")
        let summary = wait(app, "compare.summary", "the comparison's summary")
        XCTAssertTrue(summary.label.contains("line"), "the summary does not count lines: \(summary.label)")
        reach(app, "compare.line.target", "a line only the second version has")
        attach(app, "conflict-detail")
        reach(app, "conflict.keeptarget", "Keep the second version").tap()
        // Settled, the screen gives way to where it was opened from.
        waitGone(element(app, "conflict.version.hub"), "the conflict's screen, once settled")
    }

    /// SPEC §17.4, Tree: a folder opens in place and closes again.
    func testATreeOpensAFolderInPlace() throws {
        let app = preview(["-FerryBrowse", "1:", "-FerryShow", "tree"])
        wait(app, "folder.tree", "the tree")
        let expand = button(app, "Expand Photos")
        XCTAssertEqual(expand.value as? String, "Collapsed")
        expand.tap()
        let inside = wait(app, "item.Harbour at dawn.png", "a picture inside Photos, in the tree")
        XCTAssertTrue(element(app, "item.Notes").exists, "the folders beside Photos left the tree")
        attach(app, "tree-open")
        button(app, "Collapse Photos").tap()
        waitGone(inside, "the picture inside Photos, after closing it")
    }

    /// SPEC §17.4, Slideshow: next moves on, and play moves on by itself.
    func testASlideshowMovesOnAndPlays() throws {
        let app = preview(["-FerryBrowse", "1:Photos", "-FerryShow", "slideshow"])
        wait(app, "folder.slideshow", "the slideshow")
        let position = wait(app, "slideshow.position", "where the slideshow is")
        let first = position.label
        XCTAssertTrue(first.hasPrefix("1 of"), "the slideshow does not start at the first picture: \(first)")
        tap(app, "slideshow.next", "Next")
        waitFor(position, "label BEGINSWITH '2 of'", "Next did not show the second picture")
        attach(app, "slideshow")
        // Playing leaves only the picture; the pictures say where they are.
        tap(app, "slideshow.play", "Play")
        let pictures = element(app, "folder.slideshow")
        // Any picture but the second: each stays five seconds, and on a busy
        // machine the looks are further apart than that, so the third can
        // come and go unseen (iPad, 2026-12-29).
        waitFor(
            pictures, "value CONTAINS ' of ' AND NOT value BEGINSWITH '2 of'",
            "the slideshow did not move on by itself")
        waitGone(position, "the controls, while it plays")
        // A tap brings the controls back.
        pictures.tap()
        wait(app, "slideshow.play", "the controls, after a tap")
    }

    /// SPEC §21.6: something shared with no place chosen is asked about,
    /// and goes where it is told.
    func testSomethingSharedToFerryIsAskedAboutAndFiled() throws {
        let app = preview(["-FerryBrowse", "1:", "-FerryShareInbox", "sample"])
        wait(app, "share-inbox", "the question about what was shared")
        attach(app, "share-inbox")
        tap(app, "share-inbox.choose", "Choose Where")
        // Below the fold on an iPad, where the picker is a short sheet.
        reach(app, "destination.location.\(Self.deviceFolder)", "the device's location, in the picker").tap()
        tap(app, "destination.choose", "Save Here")
        waitGone(element(app, "share-inbox"), "the question, once answered")
        wait(app, "item.Shared note.txt", "the shared note, in the folder it was sent to")
    }
}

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
        app.typeKey("s", modifierFlags: [.control, .command])
        if XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: there, object: wanted)], timeout: 10)
            == .completed
        {
            return
        }
        app.typeKey("s", modifierFlags: [.control, .command])
        waitHittable(wanted, what, file: file, line: line)
    }

    /// SPEC §16.1: on iPad the three places are a tab bar and Browse has
    /// the one sidebar, which closes and opens by its button, by the
    /// keyboard and by a swipe from the edge, in both orientations.
    func testOnIPadThereIsOneSidebarAndItClosesAndOpens() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .pad,
            "SKIPPED: the sidebar is an iPad matter. Run with DEVICE=\"iPad Pro 11-inch (M5)\".")
        defer { XCUIDevice.shared.orientation = .portrait }
        for (orientation, name) in [(UIDeviceOrientation.landscapeLeft, "landscape"), (.portrait, "portrait")] {
            XCUIDevice.shared.orientation = orientation
            // A fresh window each time: what the last one remembered is
            // not this test's business.
            let app = preview(["-FerryBrowse", "1:", "-FerrySidebar", "open"])
            let home = wait(app, "browse.home", "Browse's sidebar, \(name)")
            let hide = wait(app, "browse.sidebar.hide", "the button that closes the sidebar, \(name)")
            wait(app, "item.Photos", "the folder beside the sidebar, \(name)")
            attach(app, "sidebar-open-\(name)")

            // One sidebar: the places are a tab bar, and nothing offers
            // another sidebar. (The button left out below is the one
            // that carries the keyboard shortcut; it is not on screen.)
            // (On iPad the bar along the top is not a `tabBar` to the
            // test runner; its three buttons are found by name.)
            for place in ["Browse", "Syncs", "Recents"] {
                let tab = app.buttons[place].firstMatch
                XCTAssertTrue(tab.exists, "\(place) is not offered, \(name)")
                let top = try XCTUnwrap(placed(tab)).minY
                XCTAssertLessThan(top, 110, "\(place) is not in the bar along the top, \(name)")
            }
            XCTAssertFalse(element(app, "browse.sidebar.show").exists, "Show Sidebar is offered while it is open")
            XCTAssertEqual(
                app.buttons.matching(
                    NSPredicate(format: "label CONTAINS[c] 'sidebar' AND label != 'Show or Hide the Sidebar'")
                ).count, 1,
                "more than one control opens or closes a sidebar, \(name)")
            let edge = try XCTUnwrap(placed(home)).minX
            XCTAssertLessThan(edge, 8, "something is to the left of the sidebar, \(name)")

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

            // The other places have no sidebar and no button for one.
            go(app, to: "Syncs")
            wait(app, "syncs.list", "the list of syncs, \(name)")
            XCTAssertFalse(element(app, "browse.sidebar.hide").isHittable, "Syncs shows Browse's sidebar")
            XCTAssertEqual(
                app.buttons.matching(
                    NSPredicate(format: "label CONTAINS[c] 'sidebar' AND label != 'Show or Hide the Sidebar'")
                ).count, 0,
                "Syncs offers a sidebar, \(name)")
            attach(app, "syncs-\(name)")
            app.terminate()
        }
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
        waitFor(pictures, "value BEGINSWITH '3 of'", "the slideshow did not move on by itself")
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
        tap(app, "destination.location.\(Self.deviceFolder)", "the device's location, in the picker")
        tap(app, "destination.choose", "Save Here")
        waitGone(element(app, "share-inbox"), "the question, once answered")
        wait(app, "item.Shared note.txt", "the shared note, in the folder it was sent to")
    }
}

import XCTest

/// Two panes (SPEC §16.1), on an iPhone and an iPad: each a whole Ferry
/// with its own way back, and one bar or sidebar that works on the one in
/// use.
final class PaneFlowTests: FlowTestCase {
    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// Every test says which way up it is: one that fails while turned
    /// never gets to turn the device back.
    private func start(
        _ folder: String = "1:Photos", _ more: [String] = [], turned: UIDeviceOrientation = .portrait
    ) -> XCUIApplication {
        XCUIDevice.shared.orientation = turned
        return launch(
            ["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", folder, "-FerrySidebar", "open"]
                + more)
    }

    private func first(_ app: XCUIApplication) -> XCUIElement { element(app, "pane.main") }
    private func second(_ app: XCUIApplication) -> XCUIElement { element(app, "pane.second") }

    private func item(_ name: String, in pane: XCUIElement) -> XCUIElement {
        pane.descendants(matching: .any)["item.\(name)"].firstMatch
    }

    /// Where what floats at the window's foot begins: the strip while a sync
    /// runs, or the tab bar.
    private func floor(_ app: XCUIApplication) -> CGFloat {
        var floor = app.frame.maxY
        let strip = element(app, "strip")
        for floating in [strip, app.tabBars.firstMatch] {
            // Where it is, in one look: the strip goes when its sync ends,
            // and that may be between two questions.
            guard floating.exists, let frame = placed(floating) else { continue }
            // A strip at the foot of a sidebar is over no pane.
            if frame.width > app.frame.width * 0.6 { floor = min(floor, frame.minY) }
        }
        return floor
    }

    /// The rows of a pane whose middle is in the open: under its bar and
    /// above the divider, the strip and the tab bar.
    private func openRows(_ app: XCUIApplication, in pane: XCUIElement) -> [XCUIElement] {
        let divider = element(app, "pane.divider")
        var foot = floor(app)
        if divider.exists, divider.frame.width > divider.frame.height, pane.identifier == "pane.main" {
            foot = min(foot, divider.frame.minY)
        }
        // Under the pane's bar and path, where a list goes on unseen.
        let path = pane.descendants(matching: .any)["folder.path"].firstMatch
        let bar = pane.navigationBars.firstMatch
        let head = path.exists ? path.frame.maxY : bar.exists ? bar.frame.maxY : pane.frame.minY
        return pane.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'item.'"))
            .allElementsBoundByIndex.filter { $0.exists && $0.frame.midY < foot - 6 && $0.frame.midY > head + 14 }
            .sorted { $0.frame.midY < $1.frame.midY }
    }

    /// Scrolls one pane a little, from a place that nothing floats over:
    /// towards its end, or back.
    private func scroll(_ pane: XCUIElement, _ app: XCUIApplication, back: Bool = false, by step: CGFloat = 160) {
        let rows = openRows(app, in: pane)
        guard let low = rows.last, let high = rows.first else { return }
        let window = app.windows.firstMatch.coordinate(withNormalizedOffset: .zero)
        let x = pane.frame.midX
        // A drag from the screen's very edge is the system's: it leaves
        // for the Home Screen.
        let foot = min(low.frame.midY, app.frame.maxY - 70)
        var head = max(high.frame.midY, foot - 160)
        // With one row in the open, at the largest text, no way to go is a
        // tap, and opens it.
        if foot - head < 60 { head = foot - 100 }
        head = max(head, foot - step)
        window.withOffset(CGVector(dx: x, dy: back ? head : foot)).press(
            forDuration: 0.05,
            thenDragTo: window.withOffset(CGVector(dx: x, dy: back ? foot : head)),
            withVelocity: .default, thenHoldForDuration: 0.2)
    }

    /// Scrolls a pane until a row is in the open. On a slow Mac a drag goes
    /// further than it was sent, and past the row: then back again, by half.
    private func bringUp(_ name: String, _ app: XCUIApplication, in pane: XCUIElement) {
        var back = false
        var step: CGFloat = 160
        var before: [String] = []
        for _ in 0..<16 {
            let rows = openRows(app, in: pane)
            let names = rows.map(\.identifier)
            if names.contains("item.\(name)") { return }
            let was = back
            if let row = placed(item(name, in: pane)), let first = rows.first {
                back = row.midY < first.frame.midY
            } else if names == before {
                back.toggle()
            }
            if back != was { step = max(step / 2, 40) }
            before = names
            scroll(pane, app, back: back, by: step)
        }
    }

    /// Goes into a folder in one pane, scrolled to first where it must be.
    private func enter(_ name: String, _ app: XCUIApplication, in pane: XCUIElement) {
        bringUp(name, app, in: pane)
        tapStill(item(name, in: pane))
    }

    private func menu(_ app: XCUIApplication, _ label: String, file: StaticString = #filePath, line: UInt = #line) {
        let divider = element(app, "pane.divider")
        XCTAssertTrue(divider.appears(), "no divider", file: file, line: line)
        divider.tap()
        // The iPad's sidebar has a button of the same name.
        let entry = app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != 'panes.toggle'", label))
            .firstMatch
        XCTAssertTrue(entry.appears(), "the divider's menu has no \(label)", file: file, line: line)
        tapStill(entry)
    }

    /// The tabs and the row right above them take a tap where they are
    /// seen: the bar lies over the panes and holds nothing but its tabs.
    func testTheBarAndTheRowsNearItTakeTaps() throws {
        try XCTSkipIf(isPad, "SKIPPED: an iPad at full width has no tab bar. Run with an iPhone.")
        let app = start("1:")
        XCTAssertTrue(item("Photos", in: first(app)).appears(), "the folder is not shown")
        let bar = app.tabBars.firstMatch
        XCTAssertTrue(bar.appears(), "no tab bar")
        // The lowest row that is in the open.
        let lowest = try XCTUnwrap(openRows(app, in: first(app)).last, "no row above the bar")
        // A file: it opens over the whole window, and Done brings back
        // the folder.
        lowest.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        let done = element(app, "viewer.done")
        XCTAssertTrue(done.appears(), "the row right above the bar takes no tap: \(lowest.identifier)")
        XCTAssertFalse(bar.isHittable, "the tab bar is over an open file")
        attach(app, "file-over-the-window")
        tapStill(done)
        waitGone(element(app, "viewer.done"), "the file, after Done")
        XCTAssertTrue(lowest.isHittable, "a row in the open is not what a tap finds")
        tapStill(app.tabBars.buttons["Syncs"].firstMatch)
        wait(app, "syncs.new", "the list of syncs, after a tap on its tab")
        tapStill(app.tabBars.buttons["Browse"].firstMatch)
        XCTAssertTrue(item("Photos", in: first(app)).appears(), "Browse was not kept as it was left")
        // Again: to the top of the place.
        tapStill(app.tabBars.buttons["Browse"].firstMatch)
        wait(app, "browse.home", "the top of Browse, after a second tap on its tab")
    }

    /// Each pane goes its own way, and the other keeps its place.
    func testEachPaneKeepsItsPlaceWhenTheOtherMoves() throws {
        defer { XCUIDevice.shared.orientation = .portrait }
        for (orientation, name) in [(UIDeviceOrientation.portrait, "portrait"), (.landscapeLeft, "landscape")] {
            let app = start("1:", ["-FerryPanes", "YES"], turned: orientation)
            let one = first(app)
            let two = second(app)
            XCTAssertTrue(item("Photos", in: one).appears(), "the first pane shows no folder, \(name)")
            XCTAssertTrue(item("Photos", in: two).appears(), "the second pane shows no folder, \(name)")
            attach(app, "panes-begin-\(name)")

            // Notes: in the open also in the little height of a phone on its side.
            enter("Notes", app, in: two)
            XCTAssertTrue(two.navigationBars["Notes"].firstMatch.appears(), "the second did not go in, \(name)")
            XCTAssertTrue(item("Photos", in: one).appears(), "the first went along, \(name)")

            // Turned, both are where they were.
            XCUIDevice.shared.orientation = orientation == .portrait ? .landscapeLeft : .portrait
            XCTAssertTrue(item("Photos", in: one).appears(), "turning lost the first pane's place, \(name)")
            XCTAssertFalse(item("Photos", in: two).exists, "turning lost the second pane's place, \(name)")
            attach(app, "panes-turned-\(name)")
            XCUIDevice.shared.orientation = orientation

            menu(app, "Swap Panes")
            XCTAssertTrue(item("Photos", in: one).appears(), "swapping lost the first pane's place, \(name)")
            attach(app, "panes-swapped-\(name)")
            app.terminate()
        }
    }

    /// The bar or the sidebar works on the pane last touched.
    func testTheBarWorksOnThePaneInUse() {
        let app = start("1:", ["-FerryPanes", "YES"])
        XCTAssertTrue(item("Photos", in: first(app)).appears(), "the first pane shows no folder")
        // A touch on the first pane's title makes it the one in use.
        // (Its middle is the search field on an iPad.)
        first(app).navigationBars.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15)).tap()
        go(app, to: "Syncs")
        XCTAssertTrue(
            first(app).descendants(matching: .any)["syncs.new"].firstMatch.appears(), "Syncs is not in the first pane")
        XCTAssertTrue(item("Photos", in: second(app)).appears(), "the second pane changed with the first")
        attach(app, "panes-syncs-beside-folder")
    }

    /// Enlarged, one waits at the foot by its name, and is back as it was.
    func testOneIsEnlargedAndTheOtherComesBack() {
        let app = start("1:", ["-FerryPanes", "YES"])
        XCTAssertTrue(item("Photos", in: second(app)).appears(), "the second pane shows no folder")
        menu(app, "Enlarge This Pane")
        let waiting = element(app, "pane.waiting")
        XCTAssertTrue(waiting.appears(), "nothing names the pane that waits")
        XCTAssertFalse(element(app, "pane.divider").exists, "a divider with one pane shown")
        attach(app, "panes-enlarged")
        tapStill(waiting)
        XCTAssertTrue(element(app, "pane.divider").appears(), "both panes did not come back")
        menu(app, "Show One Pane")
        XCTAssertTrue(waitGoneQuietly(element(app, "pane.divider")), "the second pane was not closed")
        XCTAssertFalse(element(app, "pane.waiting").exists, "a closed pane still waits")
    }

    private func waitGoneQuietly(_ element: XCUIElement) -> Bool { Patience.until { !element.exists } }

    /// The person's own choice holds, and the divider can be dragged.
    func testTheArrangementIsChosenAndTheDividerDragged() {
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = start("1:", ["-FerryPanes", "YES"])
        let divider = element(app, "pane.divider")
        XCTAssertTrue(divider.appears(), "no divider")
        if isPad {
            XCUIDevice.shared.orientation = .landscapeLeft
            menu(app, "One Above the Other")
            XCTAssertTrue(
                Patience.until { divider.frame.width > divider.frame.height }, "the panes are not one above the other")
            attach(app, "panes-chosen-stacked")
            menu(app, "Side by Side")
        }
        let wide = { divider.frame.width > divider.frame.height }
        _ = Patience.until { self.isPad ? !wide() : wide() }
        // Even to begin with: its place is remembered, and another test may
        // have moved it. Then at rest: it slides to where it was sent.
        divider.doubleTap()
        var before = divider.frame
        _ = Patience.until {
            let last = before
            usleep(300_000)
            before = divider.frame
            return before == last
        }
        let middle = divider.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        let by = isPad ? CGVector(dx: 60, dy: 0) : CGVector(dx: 0, dy: 40)
        // Quickly: it goes as far as the finger, however late the drag is known for one.
        middle.press(forDuration: 0.1, thenDragTo: middle.withOffset(by))
        XCTAssertTrue(
            Patience.until {
                abs(divider.frame.midX - before.midX - by.dx) < 6 && abs(divider.frame.midY - before.midY - by.dy) < 6
            }, "the divider did not go as far as the finger: \(before) and \(divider.frame)")
        attach(app, "panes-dragged")
        divider.doubleTap()
        XCTAssertTrue(
            Patience.until {
                abs(divider.frame.midX - before.midX) < 2 && abs(divider.frame.midY - before.midY) < 2
            }, "two taps did not make them even")
        // Leave the choice as it was found: it is remembered.
        if isPad { menu(app, "Arrange Automatically") }
    }

    /// The upper pane's last row can be brought up as far as the lower's.
    func testTheLastRowOfEachPaneIsReached() {
        let app = start("1:Photos", ["-FerryPanes", "YES"])
        for (pane, name) in [(first(app), "first"), (second(app), "second")] {
            XCTAssertTrue(pane.appears(), "no \(name) pane")
            for _ in 0..<8 { scroll(pane, app) }
            // The folder's last by name, in the open and ready for a tap.
            let last = openRows(app, in: pane).last
            XCTAssertEqual(last?.identifier, "item.Old pier.png", "the \(name) pane's last row stays under something")
            last?.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
            XCTAssertTrue(element(app, "viewer.done").appears(), "the \(name) pane's last row takes no tap")
            attach(app, "file-in-the-\(name)-pane")
            XCTAssertTrue(element(app, "pane.divider").exists, "a file in a pane covers the window")
            tapStill(element(app, "viewer.done"))
            waitGone(element(app, "viewer.done"), "the file in the \(name) pane, after Done")
        }
        attach(app, "panes-last-rows")
    }

    /// An item's menu names the folder beside it, and what is copied there
    /// is there; dragged, a file comes across too.
    func testThingsGoAcross() {
        let app = start("1:", ["-FerryPanes", "YES"])
        let one = first(app)
        let two = second(app)
        XCTAssertTrue(item("Notes", in: two).appears(), "the second pane shows no folder")
        enter("Notes", app, in: two)
        XCTAssertTrue(two.navigationBars["Notes"].firstMatch.appears(), "the second did not go into Notes")
        _ = Patience.until { !self.item("Notes", in: two).exists }

        bringUp("Charts.zip", app, in: one)
        item("Charts.zip", in: one).press(forDuration: 1.2)
        let copy = app.buttons["Copy to “Notes”"].firstMatch
        XCTAssertTrue(copy.appears(), "the menu does not name the other pane's folder")
        attach(app, "panes-item-menu")
        tapStill(copy)
        XCTAssertTrue(
            Patience.until {
                self.scroll(two, app)
                return self.item("Charts.zip", in: two).exists
            }, "what was copied is not in the other pane")

    }

    /// Dragged from one pane into the other's list, a file moves there.
    func testAFileIsDraggedAcross() {
        let app = start("1:", ["-FerryPanes", "YES"])
        let one = first(app)
        let two = second(app)
        XCTAssertTrue(item("Notes", in: two).appears(), "the second pane shows no folder")
        enter("Notes", app, in: two)
        XCTAssertTrue(item("Ideas.txt", in: two).appears(), "the second did not go into Notes")
        // Onto a file's row: a folder's would take it in. Held until the
        // list has said that it takes it: let go before, it flies back.
        drag("Crossing log.md", from: one, onto: item("Ideas.txt", in: two), app, holding: 2) {
            item("Crossing log.md", in: two).exists
        }
        attach(app, "panes-after-dragging")
        XCTAssertTrue(
            item("Crossing log.md", in: two).appears(), "what was dragged is not in the other pane")
        XCTAssertFalse(item("Crossing log.md", in: one).exists, "within a location it moves, and it is still there")
    }

    /// Held over a folder in the other pane, what is dragged goes in.
    func testAFolderOpensUnderWhatIsDragged() {
        let app = start("1:", ["-FerryPanes", "YES"])
        let one = first(app)
        let two = second(app)
        XCTAssertTrue(item("Notes", in: two).appears(), "the second pane shows no folder")
        drag("Crossing log.md", from: one, onto: item("Notes", in: two), app, holding: 2) {
            two.navigationBars["Notes"].firstMatch.exists
        }
        XCTAssertTrue(two.navigationBars["Notes"].firstMatch.appears(), "the folder did not open")
        XCTAssertTrue(item("Crossing log.md", in: two).appears(), "what was dropped is not in it")
    }

    /// The sidebar's rows take a file: a favorite, and a location.
    func testAFileIsDroppedOnTheSidebar() throws {
        try XCTSkipUnless(isPad, "SKIPPED: the sidebar is an iPad matter.")
        let app = start("1:", ["-FerryPanes", "YES"])
        let one = first(app)
        XCTAssertTrue(item("Notes", in: one).appears(), "the first pane shows no folder")
        let photos = element(app, "home.favourite.Photos")
        XCTAssertTrue(photos.appears(), "no favorite in the sidebar")
        drag("Crossing log.md", from: one, onto: photos, app, holding: 0.6) { !item("Crossing log.md", in: one).exists }
        XCTAssertTrue(waitGoneQuietly(item("Crossing log.md", in: one)), "the favorite did not take it")
        enter("Photos", app, in: one)
        bringUp("Crossing log.md", app, in: one)
        XCTAssertTrue(item("Crossing log.md", in: one).appears(), "it did not arrive in the favorite")
        attach(app, "panes-dropped-on-favorite")
        drag(
            "Crossing log.md", from: one, onto: element(app, "home.location.Ferry on My iPad"), app, holding: 0.6
        ) { !item("Crossing log.md", in: one).exists }
        XCTAssertTrue(waitGoneQuietly(item("Crossing log.md", in: one)), "the location did not take it")
        bringUp("Crossing log.md", app, in: second(app))
        XCTAssertTrue(item("Crossing log.md", in: second(app)).appears(), "it did not arrive at the location's top")
    }

    /// Searching in one pane: the keyboard comes and stays, what is typed
    /// is found, and afterwards the other pane is where it was.
    func testSearchingInAPane() {
        let app = start("1:", ["-FerryPanes", "YES"])
        let one = first(app)
        XCTAssertTrue(item("Notes", in: second(app)).appears(), "the second pane shows no folder")
        let field = one.searchFields.firstMatch
        if !field.exists { tapStill(one.buttons["Search"].firstMatch) }
        XCTAssertTrue(field.appears(), "no search field")
        tapStill(field)
        XCTAssertTrue(app.keyboards.firstMatch.appears(), "no keyboard")
        Patience.rest(1)
        app.typeText("cross")
        XCTAssertTrue(
            Patience.until { (field.value as? String)?.lowercased() == "cross" }, "what was typed is not in the field")
        XCTAssertTrue(one.staticTexts["1 result"].firstMatch.appears(), "nothing was found")
        attach(app, "panes-searching")
        app.typeText("\n")
        XCTAssertTrue(item("Notes", in: second(app)).appears(), "the second pane lost its place")
    }

    /// Two windows of Ferry: what one opens leaves the other where it was.
    func testTwoWindowsEachKeepTheirPlace() throws {
        try XCTSkipUnless(isPad, "SKIPPED: only an iPad has two windows of an app.")
        let app = start("1:", ["-FerryWindows", "2"])
        XCTAssertTrue(Patience.until { app.windows.matching(NSPredicate(format: "isEnabled == true")).count >= 1 })
        Patience.rest(6)
        note(app.debugDescription, as: "windows-tree")
        attach(app, "two-windows")
        let shown = app.descendants(matching: .any).matching(identifier: "pane.main")
        XCTAssertEqual(shown.count, 2, "there are not two windows to test with")
        let (a, b) = (shown.element(boundBy: 0), shown.element(boundBy: 1))
        let front = a.descendants(matching: .any)["item.Photos"].firstMatch.isHittable ? a : b
        let back = front == a ? b : a
        enter("Photos", app, in: front)
        XCTAssertTrue(app.descendants(matching: .any)["item.Fog.png"].firstMatch.appears())
        Patience.rest(2)
        XCTAssertTrue(back.descendants(matching: .any)["item.Notes"].firstMatch.exists, "the other window went along")
        attach(app, "two-windows-one-moved")
        // Closed again while both are there: once hidden, a window can no
        // longer be closed, and the system names it over the next tests.
        // Pressed again if it was not delivered, as the simulator's keys can be.
        for _ in 0..<3 where shown.count > 1 {
            app.typeKey("w", modifierFlags: .command)
            _ = Patience.until { shown.count == 1 }
        }
        XCTAssertEqual(shown.count, 1, "the second window did not close")
    }

    /// What stands at a screen's foot stands above the bar and the strip, in
    /// either pane: the slideshow's controls, and the button of a form.
    func testControlsAtTheFootAreAboveTheBar() {
        var app = start("1:Photos", ["-FerryPanes", "YES", "-FerryShow", "slideshow"])
        for pane in [first(app), second(app)] {
            let next = pane.descendants(matching: .any)["slideshow.next"].firstMatch
            let position = pane.descendants(matching: .any)["slideshow.position"].firstMatch
            XCTAssertTrue(next.appears(), "no slideshow in \(pane.label)")
            XCTAssertLessThanOrEqual(next.frame.maxY, floor(app), "Next is under the bar in \(pane.label)")
            tapStill(next)
            XCTAssertTrue(
                Patience.until { position.label.hasPrefix("2 of") }, "Next does nothing in \(pane.label)")
        }
        attach(app, "panes-slideshows")
        app.terminate()

        app = start("1:", ["-FerryPanes", "YES"])
        let two = second(app)
        XCTAssertTrue(item("Notes", in: two).appears())
        enter("Notes", app, in: two)
        XCTAssertTrue(item("Ideas.txt", in: two).appears())
        go(app, to: "Syncs")
        let new = two.descendants(matching: .any)["syncs.new"].firstMatch
        XCTAssertTrue(new.appears(), "Syncs is not in the second pane")
        tapStill(new)
        let begin = app.buttons["Start Syncing"].firstMatch
        XCTAssertTrue(begin.appears(), "the form did not open")
        XCTAssertGreaterThan(begin.frame.minY, two.frame.minY, "the form is not in the second pane")
        XCTAssertTrue(
            Patience.until { begin.frame.maxY <= self.floor(app) }, "the form's button is under the bar")
        attach(app, "panes-form-below")
    }

    /// What is covered is met by nobody who asks the system what is there,
    /// VoiceOver among them, and all of it is met again afterwards.
    ///
    /// Asked by `isHittable`: a look at the tree lists what is hidden too.
    private func check(_ covered: [(String, XCUIElement)], areMet met: Bool, _ when: String) {
        for (what, element) in covered {
            XCTAssertTrue(
                Patience.until { element.exists && element.isHittable == met },
                "\(what) can \(met ? "not be met" : "be met") \(when)")
        }
    }

    /// A file over the window covers the folder and the sidebar.
    func testWhatAFileCoversIsNotMet() {
        let app = start("1:Projects/site", ["-FerryPanes", "NO"])
        var under = [
            ("a row", element(app, "item.index.html")), ("the row that was tapped", element(app, "item.wake.gif")),
            ("the folder's menu", element(app, "folder.menu")),
        ]
        if isPad {
            under.append(("the sidebar's button", element(app, "browse.sidebar.hide")))
            under.append(("a place in the sidebar", element(app, "home.location.Archive")))
        }
        check(under, areMet: true, "before the file is opened")
        for _ in 0..<2 {
            tap(app, "item.wake.gif", "the animation")
            waitHittable(element(app, "viewer.gif.play"), "Pause, over the folder")
            check(under, areMet: false, "under the file")
            tap(app, "viewer.done", "Done")
            waitGone(element(app, "viewer.screen"), "the viewer")
            check(under, areMet: true, "after Done")
        }
    }

    /// With two panes a file covers its own pane alone, and a pane that
    /// waits while the other has all the room is covered whole.
    func testWhatWaitsIsNotMetAndTheOtherPaneIs() {
        let app = start("1:Projects/site", ["-FerryPanes", "YES"])
        let one = first(app)
        let two = second(app)
        XCTAssertTrue(item("Photos", in: two).appears() || item("index.html", in: two).appears(), "no second folder")
        let theirs = openRows(app, in: two)[0]
        let beside = [("a row of the other pane", two.descendants(matching: .any)[theirs.identifier].firstMatch)]
        let mine = [("a row of the pane", item("index.html", in: one))]
        check(mine + beside, areMet: true, "before anything is opened")
        tapStill(item("wake.gif", in: one))
        waitHittable(element(app, "viewer.gif.play"), "Pause, over its pane")
        check(mine, areMet: false, "under the file")
        check(beside, areMet: true, "beside the file")
        if isPad {
            check([("a place in the sidebar", element(app, "home.location.Archive"))], areMet: true, "beside it")
        }
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        check(mine + beside, areMet: true, "after Done")

        menu(app, "Enlarge This Pane")
        let waiting = element(app, "pane.waiting")
        XCTAssertTrue(waiting.appears(), "nothing names the pane that waits")
        // Which has the room is the pane in use: the first, last tapped.
        check(beside, areMet: false, "while it waits")
        check(mine, areMet: true, "with all the room")
        tapStill(waiting)
        XCTAssertTrue(element(app, "pane.divider").appears(), "both panes did not come back")
        check(mine + beside, areMet: true, "when both are back")
    }

    /// Drags a row until it is where it should be. It lifts after half a
    /// second and its menu opens a little later. On a slow Mac either can
    /// go wrong: the finger moves before the row has lifted, and scrolls the
    /// list, or the menu wins. Then it goes again, and rests longer first.
    private func drag(
        _ name: String, from pane: XCUIElement, onto: XCUIElement, _ app: XCUIApplication, holding: TimeInterval,
        until landed: () -> Bool
    ) {
        for rest in [0.55, 0.55, 0.9, 1.4] {
            bringUp(name, app, in: pane)
            item(name, in: pane).coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5)).press(
                forDuration: rest, thenDragTo: onto.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)),
                withVelocity: .default, thenHoldForDuration: holding)
            if app.buttons["Open in Other Pane"].exists {
                app.windows.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.1)).tap()
                _ = Patience.until { !app.buttons["Open in Other Pane"].exists }
            } else if Patience.until(6, landed) {
                return
            }
        }
    }

    /// Two sounds at once: each pane has its player and a way to silence it,
    /// and both stay through swapping, turning and enlarging.
    func testTwoPlayersAndTheirSound() {
        let app = start("1:Music", ["-FerryPanes", "YES"])
        for (pane, name) in [(first(app), "Engine room.wav"), (second(app), "Harbour bell.wav")] {
            XCTAssertTrue(item(name, in: pane).appears(), "no \(name)")
            tapStill(item(name, in: pane))
            XCTAssertTrue(app.navigationBars[name].firstMatch.appears(), "\(name) did not open")
        }
        let sounds = app.buttons.matching(identifier: "viewer.sound")
        XCTAssertEqual(sounds.count, 2, "each player has its own button")
        tapStill(app.navigationBars["Harbour bell.wav"].buttons["viewer.sound"].firstMatch)
        func asLeft(_ when: String) {
            XCTAssertTrue(
                app.navigationBars["Harbour bell.wav"].buttons["Sound On"].firstMatch.appears(),
                "the silenced one is not silent \(when)")
            XCTAssertTrue(
                app.navigationBars["Engine room.wav"].buttons["Sound Off"].firstMatch.exists,
                "the other changed too \(when)")
        }
        asLeft("at first")
        attach(app, "panes-two-players")
        menu(app, "Swap Panes")
        asLeft("after swapping")
        XCUIDevice.shared.orientation = .landscapeLeft
        asLeft("turned")
        attach(app, "panes-two-players-turned")
        XCUIDevice.shared.orientation = .portrait
        asLeft("turned back")
    }

    /// A form is not thrown away because the bar was touched.
    func testAFormIsLeftOnlyWhenThePersonSaysSo() {
        let app = start("1:", ["-FerryPanes", "YES", "-FerrySyncs", "new"])
        let form = app.navigationBars["New Sync"].firstMatch
        XCTAssertTrue(form.appears(), "the form did not open")
        XCTAssertTrue(element(app, "pane.divider").exists, "the form covers both panes")
        attach(app, "panes-form")
        let recents = isPad ? element(app, "sidebar.recents") : app.tabBars.buttons["Recents"].firstMatch
        tapStill(recents)
        let keep = app.buttons["Keep It Open"].firstMatch
        XCTAssertTrue(app.buttons["Close It"].firstMatch.appears(), "nobody asked")
        attach(app, "panes-form-asked")
        // A dialog beside what asked has no cancel button: a tap elsewhere.
        if keep.exists {
            tapStill(keep)
        } else {
            app.windows.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.25)).tap()
        }
        XCTAssertTrue(waitGoneQuietly(app.buttons["Close It"].firstMatch), "the question stayed")
        XCTAssertTrue(form.appears(), "the form is gone though it was to stay")
        tapStill(recents)
        XCTAssertTrue(app.buttons["Close It"].firstMatch.appears(), "nobody asked the second time")
        tapStill(app.buttons["Close It"].firstMatch)
        XCTAssertTrue(waitGoneQuietly(form), "the form stayed")
        XCTAssertTrue(app.navigationBars["Recents"].firstMatch.appears(), "the pane did not go to Recents")
    }

    /// Both panes are back, each in its own place, after the app has gone.
    func testBothPanesAreBackAfterARelaunch() {
        let restore = ["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryRestore", "YES"]
        let remembering = ["-FerryPanes", "YES", "-FerryRestore", "YES"]
        // From nothing: a run that was cut off here left its two panes, and
        // they come back before the folder this test asks for is opened.
        var app = start("1:", ["-FerryFreshStart", "YES"] + remembering)
        XCTAssertTrue(item("Photos", in: second(app)).appears(), "the second pane shows no folder")
        XCTAssertTrue(item("Photos", in: first(app)).appears(), "the first pane is not at the top folder")
        enter("Photos", app, in: first(app))
        XCTAssertTrue(item("Fog.png", in: first(app)).appears())
        enter("Notes", app, in: second(app))
        XCTAssertTrue(item("Ideas.txt", in: second(app)).appears())
        // Remembering is a write to the defaults; the system takes a moment.
        Patience.rest(1.5)
        app.terminate()
        app = launch(restore)
        XCTAssertTrue(item("Fog.png", in: first(app)).appears(), "the first pane is not where it was")
        XCTAssertTrue(item("Ideas.txt", in: second(app)).appears(), "the second pane is not where it was")
        attach(app, "panes-relaunched")
        // Left tidy for the next test that remembers.
        menu(app, "Show One Pane")
        Patience.rest(1.5)
        app.terminate()
    }

    /// Two panes that a test left behind are gone after a fresh start, from
    /// the defaults and from the system's memory of the window.
    func testAFreshStartForgetsThePanes() {
        let restore = ["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryRestore", "YES"]
        var app = start("1:", ["-FerryPanes", "YES", "-FerryRestore", "YES"])
        XCTAssertTrue(element(app, "pane.divider").appears(), "there are not two panes")
        // Remembered also when the test ends here: as after a cut.
        enter("Notes", app, in: second(app))
        Patience.rest(1.5)
        app.terminate()
        app = launch(restore)
        XCTAssertTrue(element(app, "pane.divider").appears(), "two panes are not remembered: this proves nothing")
        app.terminate()

        app = launch(restore + ["-FerryFreshStart", "YES"])
        wait(app, "browse.home", "Browse, as at first")
        XCTAssertFalse(element(app, "pane.divider").exists, "the second pane is back")
        Patience.rest(1.5)
        app.terminate()
        app = launch(restore)
        wait(app, "browse.home", "Browse, once more")
        XCTAssertFalse(element(app, "pane.divider").exists, "the second pane is back a launch later")
        app.terminate()
    }

    /// Control Command P and E.
    ///
    /// Not on an iPhone: a simulator that was sent a key keeps its keyboard
    /// below the screen from then on, and the tests that type find no keys.
    func testTheKeys() throws {
        try XCTSkipUnless(isPad, "SKIPPED: the keys are tried on an iPad.")
        let app = start("1:")
        XCTAssertTrue(item("Photos", in: first(app)).appears())
        func press(_ key: String, until done: () -> Bool) -> Bool {
            for _ in 0..<3 {
                app.typeKey(key, modifierFlags: [.control, .command])
                if Patience.until(Patience.usual, done) { return true }
            }
            return false
        }
        XCTAssertTrue(press("p") { second(app).exists }, "Control Command P brought no second pane")
        XCTAssertTrue(item("Photos", in: second(app)).appears())
        XCTAssertTrue(press("e") { element(app, "pane.waiting").exists }, "Control Command E enlarged nothing")
        XCTAssertTrue(press("e") { !element(app, "pane.waiting").exists }, "it did not bring both back")
        XCTAssertTrue(press("p") { !element(app, "pane.divider").exists }, "Control Command P left two")
    }

    /// A larger screen stays in the pane it was opened from, and closes by
    /// its own button.
    func testALargerScreenStaysInItsPane() {
        let app = start("1:", ["-FerryPanes", "YES", "-FerryTransfers", "YES"])
        let done = app.buttons["Done"].firstMatch
        XCTAssertTrue(done.appears(), "Transfers did not open")
        XCTAssertTrue(element(app, "pane.divider").exists, "Transfers covers both panes")
        XCTAssertTrue(item("Photos", in: second(app)).exists, "the other pane is gone behind Transfers")
        attach(app, "panes-transfers")
        tapStill(done)
        XCTAssertTrue(item("Photos", in: first(app)).appears(), "Done did not bring back the folder")
    }

    // MARK: Folders, Git and Drive, in the second pane

    private func isIn(_ pane: XCUIElement, _ element: XCUIElement) -> Bool {
        guard let around = placed(pane), let frame = placed(element) else { return false }
        // Its head: at the largest text it goes on below the edge.
        return around.contains(CGPoint(x: frame.midX, y: frame.minY + min(frame.height / 2, 20)))
    }

    /// Swipes a row of the second pane and asks to delete it. The words of
    /// the question.
    private func askToDelete(_ name: String, _ app: XCUIApplication) -> XCUIElement {
        let two = second(app)
        XCTAssertTrue(
            two.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'item.'"))
                .firstMatch.appears(), "no files in the second pane")
        bring(item(name, in: two), app)
        XCTAssertTrue(item(name, in: two).exists, "no \(name) in the second pane")
        item(name, in: two).swipeLeft()
        let swiped = two.collectionViews.buttons["Delete"].firstMatch
        waitHittable(swiped, "the swipe's Delete")
        tapStill(swiped)
        XCTAssertTrue(app.staticTexts["Delete “\(name)”?"].firstMatch.appears(), "nothing asked before deleting")
        return app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'This cannot' OR label CONTAINS 'trash'"))
            .firstMatch
    }

    func testDeletingInTheSecondPaneSaysWhatTheFolderHolds() {
        let app = start("1:", ["-FerryPanes", "YES"])
        let words = askToDelete("Notes", app)
        waitFor(
            words, "label MATCHES '[0-9]+ files, .*(B|bytes)\\. This cannot be undone\\.'",
            "it does not say how much is in it")
        attach(app, "second-delete-folder")
    }

    /// The other pane keeps its folder. This sync waits for the person, so
    /// its line is there in a low pane too.
    func testTheLineOfASyncOpensItInItsOwnPane() {
        let app = start("5:", ["-FerryPanes", "YES"])
        let two = second(app)
        let line = two.descendants(matching: .any)["folder.syncmark"].firstMatch
        XCTAssertTrue(line.appears(), "no line about the sync in the second pane")
        waitHittable(line, "the line")
        attach(app, "second-sync-line")
        tapStill(line)
        XCTAssertTrue(
            two.descendants(matching: .any)["syncdetail"].firstMatch.appears(), "the second pane does not show the sync"
        )
        attach(app, "second-sync-opened")
        let one = first(app)
        XCTAssertFalse(one.descendants(matching: .any)["syncdetail"].exists, "the first pane shows the sync")
        XCTAssertTrue(one.descendants(matching: .any)["folder.syncmark"].exists, "the first pane left its folder")
    }

    /// The bar comes after the files, in sight and above them; it opens the
    /// repository in its own pane, with what another app saved.
    func testARepositoryStaysInTheSecondPane() {
        let app = start(
            "21:", ["-FerryPanes", "YES", "-FerryPreviewScenario", "git", "-FerryGitGivenBack", "several"])
        let two = second(app)
        let bar = two.descendants(matching: .any)["git.bar"].firstMatch
        let top = item("Sources", in: two)
        XCTAssertTrue(bar.appears(), "no bar in the second pane")
        XCTAssertTrue(top.appears(), "no files in the second pane")
        Patience.rest(1)
        attach(app, "second-git-bar")
        waitHittable(bar, "the bar")
        XCTAssertGreaterThanOrEqual(top.frame.minY, bar.frame.maxY - 1, "the bar covers the first row")
        XCTAssertGreaterThan(bar.frame.minY, two.frame.minY, "the bar is out of sight")

        tapStill(bar)
        let message = wait(app, "git.given-back", "the message")
        XCTAssertTrue(isIn(two, message), "the repository is not in the second pane")
        XCTAssertTrue(item("Sources", in: first(app)).exists, "the first pane left its folder")
        attach(app, "second-git-message")
        tapInPane("git.given-back.files", "Show Files", app)
        let beside = element(app, "git.given-back.file.Notes/notes.md")
        XCTAssertTrue(beside.appears(), "the files are not listed")
        attach(app, "second-git-message-files")
        tapInPane("git.given-back.ok", "OK", app)
        waitGone(element(app, "git.given-back"), "the message")
    }

    /// Brings something into the open part of the second pane, steering by
    /// where it is: at the largest text that part is hardly a row high.
    private func bring(_ found: XCUIElement, _ app: XCUIApplication) {
        let two = second(app)
        let window = app.windows.firstMatch.coordinate(withNormalizedOffset: .zero)
        for _ in 0..<24 {
            guard let pane = placed(two) else { return }
            let (head, foot) = (pane.minY + 60, min(pane.maxY, floor(app), app.frame.maxY - 46) - 24)
            let frame = placed(found)
            if let frame, frame.midY > head, frame.midY < foot, found.isHittable { return }
            // Not built yet is further down.
            let way = frame.map { $0.midY - (head + foot) / 2 } ?? .greatestFiniteMagnitude
            let step = min(max(abs(way), 30), foot - head - 10)
            let (from, to) = way > 0 ? (foot, foot - step) : (head + 10, head + 10 + step)
            window.withOffset(CGVector(dx: pane.minX + 24, dy: from)).press(
                forDuration: 0.05, thenDragTo: window.withOffset(CGVector(dx: pane.minX + 24, dy: to)),
                withVelocity: .slow, thenHoldForDuration: 0.3)
        }
    }

    /// Taps what may be further down in a screen over the second pane.
    private func tapInPane(_ identifier: String, _ what: String, _ app: XCUIApplication) {
        let found = element(app, identifier)
        bring(found, app)
        waitHittable(found, what)
        tapStill(found)
    }

    /// A repository inside another place, from Browse's list to its screen.
    /// (`GitFlowTests` clones one there.)
    func testAHiddenRepositoryOpensInTheSecondPane() {
        let app = start(
            "21:",
            [
                "-FerryPanes", "YES", "-FerryPreviewScenario", "git", "-FerryPreviewExtras", "YES", "-FerryGitInside",
                "YES",
            ])
        // The second pane becomes the one in use, and its list the way in.
        let two = second(app)
        two.navigationBars.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15)).tap()
        let row: XCUIElement
        if isPad {
            row = sidebarRow(app, "home.location.moorings", "the repository in the sidebar")
        } else {
            go(app, to: "Browse")
            if !two.descendants(matching: .any)["browse.home"].firstMatch.appears(within: 5) { go(app, to: "Browse") }
            row = two.descendants(matching: .any)["home.location.moorings"].firstMatch
            // The list builds the rows of a short pane as it scrolls.
            bring(row, app)
            XCTAssertTrue(row.exists, "the repository is not listed in the second pane")
        }
        attach(app, "second-hidden-repository")
        row.press(forDuration: 1.2)
        let open = app.buttons["Open Repository"].firstMatch
        waitHittable(open, "Open Repository")
        tapStill(open)
        let standing = wait(app, "git.standing", "the repository's screen")
        XCTAssertTrue(isIn(two, standing), "the repository is not in the second pane")
        attach(app, "second-hidden-repository-opened")
    }

    func testDrivesWordsInTheSecondPane() {
        let app = start("10:", ["-FerryPanes", "YES", "-FerryPreviewScenario", "drive"])
        let two = second(app)
        let words = askToDelete("Berths.pdf", app)
        XCTAssertEqual(words.label, "It goes to Google Drive's trash, which Google empties after 30 days.")
        attach(app, "second-drive-delete")
        let deletes = app.buttons.matching(NSPredicate(format: "label == 'Delete'"))
        tapStill(deletes.element(boundBy: deletes.count - 1))
        waitGone(item("Berths.pdf", in: two), "the deleted file")

        bring(item("Harbour plan", in: two), app)
        item("Harbour plan", in: two).press(forDuration: 1.2)
        XCTAssertTrue(app.buttons["Open in Browser"].firstMatch.appears(), "no Open in Browser")
        XCTAssertFalse(app.buttons["Duplicate"].firstMatch.exists, "Duplicate is offered")
        XCTAssertFalse(app.buttons["Copy"].firstMatch.exists, "Copy is offered")
        // Nor by the ways between two panes.
        let across = app.buttons.matching(
            NSPredicate(format: "label BEGINSWITH 'Copy to “' OR label BEGINSWITH 'Move to “'"))
        XCTAssertEqual(across.count, 0, "it can be copied or moved to the other pane")
        attach(app, "second-drive-menu")
        button(app, "Select").tap()
        let note = two.descendants(matching: .any)["folder.selection.leftout"].firstMatch
        XCTAssertTrue(note.appears(), "nothing says what is left out")
        attach(app, "second-drive-selection")
    }

    /// Show Two Panes, from a folder's menu; the new pane begins at the
    /// same folder.
    func testASecondPaneIsAskedForFromAFolder() {
        let app = start("1:Photos")
        XCTAssertTrue(item("Fog.png", in: first(app)).appears(), "the folder is not shown")
        tap(app, "folder.menu", "the folder's menu")
        button(app, "Show Two Panes").tap()
        XCTAssertTrue(item("Buoy 7.png", in: second(app)).appears(), "the new pane does not show the same folder")
    }

    /// Largest text, dark, and the system's own audit of two panes.
    func testTwoPanesPassTheAudit() throws {
        let app = start("1:", ["-FerryPanes", "YES"])
        XCTAssertTrue(item("Photos", in: second(app)).appears(), "the second pane shows no folder")
        XCTAssertEqual(element(app, "pane.main").label, "First Pane")
        var found: [String] = []
        try app.performAccessibilityAudit(for: [.sufficientElementDescription, .hitRegion, .elementDetection]) {
            issue in
            // What names no element nobody can act on.
            if let element = issue.element.flatMap({ try? $0.snapshot() }) {
                found.append(
                    "\(issue.compactDescription): \(element.elementType.rawValue) “\(element.label)” "
                        + "[\(element.identifier)] \(element.frame)")
            }
            return true
        }
        note(found.joined(separator: "\n"), as: "panes-audit")
        XCTAssertEqual(found, [], "the audit of two panes")
    }

    private func note(_ text: String, as name: String) {
        guard let home = ProcessInfo.processInfo.environment["FERRY_SHOTS"] else { return }
        try? text.write(toFile: "\(home)/\(name).txt", atomically: true, encoding: .utf8)
    }
}

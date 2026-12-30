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
        for floating in [strip, app.tabBars.firstMatch] where floating.exists {
            // A strip at the foot of a sidebar is over no pane.
            if floating.frame.width > app.frame.width * 0.6 { floor = min(floor, floating.frame.minY) }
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
        let head = path.exists ? path.frame.maxY : pane.frame.minY
        return pane.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'item.'"))
            .allElementsBoundByIndex.filter { $0.exists && $0.frame.midY < foot - 6 && $0.frame.midY > head + 14 }
            .sorted { $0.frame.midY < $1.frame.midY }
    }

    /// Scrolls one pane a little, from a place that nothing floats over.
    private func scroll(_ pane: XCUIElement, _ app: XCUIApplication) {
        let rows = openRows(app, in: pane)
        guard let low = rows.last, let high = rows.first else { return }
        let window = app.windows.firstMatch.coordinate(withNormalizedOffset: .zero)
        let x = pane.frame.midX
        window.withOffset(CGVector(dx: x, dy: low.frame.midY)).press(
            forDuration: 0.05,
            thenDragTo: window.withOffset(CGVector(dx: x, dy: max(high.frame.midY, low.frame.midY - 160))),
            withVelocity: .default, thenHoldForDuration: 0.2)
    }

    /// Goes into a folder in one pane, scrolled to first where it must be.
    private func enter(_ name: String, _ app: XCUIApplication, in pane: XCUIElement) {
        for _ in 0..<5 where !openRows(app, in: pane).contains(where: { $0.identifier == "item.\(name)" }) {
            scroll(pane, app)
        }
        tapStill(item(name, in: pane))
    }

    private func menu(_ app: XCUIApplication, _ label: String, file: StaticString = #filePath, line: UInt = #line) {
        let divider = element(app, "pane.divider")
        XCTAssertTrue(divider.appears(), "no divider", file: file, line: line)
        divider.tap()
        let entry = app.buttons[label].firstMatch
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
            XCTAssertTrue(two.staticTexts["Notes"].firstMatch.appears(), "the second did not go in, \(name)")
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
        first(app).navigationBars.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        go(app, to: "Syncs")
        _ = element(app, "syncs.new").appears(within: 5)
        note(app.debugDescription, as: "syncs-tree")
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
        let before = divider.frame
        let middle = divider.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        let by = isPad ? CGVector(dx: 60, dy: 0) : CGVector(dx: 0, dy: 40)
        middle.press(forDuration: 0.1, thenDragTo: middle.withOffset(by))
        XCTAssertTrue(
            Patience.until {
                abs(divider.frame.midX - before.midX) > 20 || abs(divider.frame.midY - before.midY) > 20
            }, "the divider did not move: \(before) and \(divider.frame)")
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
        XCTAssertTrue(two.staticTexts["Notes"].firstMatch.appears(), "the second did not go into Notes")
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

        bringUp("Crossing log.md", app, in: one)
        let from = item("Crossing log.md", in: one).coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
        let onto = two.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45))
        // Held until it lifts and no longer: a little later its menu opens.
        from.press(forDuration: 0.6, thenDragTo: onto, withVelocity: .default, thenHoldForDuration: 0.6)
        XCTAssertTrue(
            Patience.until {
                self.scroll(two, app)
                return self.item("Crossing log.md", in: two).exists
            }, "what was dragged is not in the other pane")
        attach(app, "panes-after-dragging")
    }

    /// Scrolls a pane until a row is in the open.
    private func bringUp(_ name: String, _ app: XCUIApplication, in pane: XCUIElement) {
        for _ in 0..<6 where !openRows(app, in: pane).contains(where: { $0.identifier == "item.\(name)" }) {
            scroll(pane, app)
        }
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

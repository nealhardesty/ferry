import XCTest

/// What the tests of the PDF reader share.
class PDFFlowTestCase: FlowTestCase {
    var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// Opens a PDF of the preview, on its own or among the files of its
    /// folder. Every test says which way up the device is.
    func open(
        _ path: String = "1:Books/Long book.pdf", _ more: [String] = [], turned: UIDeviceOrientation = .portrait
    ) -> XCUIApplication {
        XCUIDevice.shared.orientation = turned
        let app = launch(
            [
                "-FerryPreviewCore", "YES", "-FerryPreviewExtras", "YES", "-FerryWelcome", "skip", "-FerrySidebar",
                "closed", "-FerryView", path, "-FerryPageNumberStays", "YES",
            ] + more)
        return app
    }

    /// Answers the question for a page.
    func type(_ app: XCUIApplication, _ number: String) {
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.appears(), "no field for the number")
        field.typeText(number)
        let go = app.alerts.buttons["Go"].firstMatch
        tapStill(go)
    }

    /// Chooses from the viewer's menu, which may be longer than the screen.
    func choose(_ app: XCUIApplication, _ label: String) {
        tap(app, "viewer.more", "More")
        let row = button(app, label)
        for _ in 0..<3 where !row.isHittable { button(app, "Get Info").swipeUp() }
        tapStill(row)
    }

    /// Chooses in Reading Options, by the end of an identifier.
    func look(_ app: XCUIApplication, _ name: String) {
        tap(app, "viewer.pdf.looks", "Reading Options")
        let choice = element(app, "pdf.\(name)")
        for _ in 0..<4 where !choice.isHittable { element(app, "pdf.looks").swipeUp() }
        tapStill(choice.switches.firstMatch.exists ? choice.switches.firstMatch : choice)
        tap(app, "pdf.looks.done", "Done")
        eventually("Reading Options go") { !element(app, "pdf.looks.done").exists }
    }

    func layout(_ app: XCUIApplication, _ name: String) {
        let names = [
            "Continuous Scroll": "continuous", "One Page": "single", "Two Pages": "double",
            "Two Pages, Title Page Alone": "double-title",
        ]
        look(app, "layout.\(names[name] ?? name)")
    }

    func says(
        _ app: XCUIApplication, _ words: String, _ what: String, file: StaticString = #filePath, line: UInt = #line
    ) {
        let position = element(app, "viewer.pdf.position")
        XCTAssertTrue(position.appears(), "no page number", file: file, line: line)
        waitFor(position, "label == '\(words)'", "\(what): it says \(position.label)", file: file, line: line)
    }

    /// Swipes in the middle of the page.
    func swipe(_ app: XCUIApplication, left: Bool) {
        let page = element(app, "viewer.pdf.pages")
        page.coordinate(withNormalizedOffset: CGVector(dx: left ? 0.8 : 0.2, dy: 0.5)).press(
            forDuration: 0.02,
            thenDragTo: page.coordinate(withNormalizedOffset: CGVector(dx: left ? 0.15 : 0.85, dy: 0.5)),
            withVelocity: .fast, thenHoldForDuration: 0)
    }
}

/// Reading PDFs (SPEC §22.10), on an iPhone and an iPad.
final class PDFFlowTests: PDFFlowTestCase {
    // MARK: Layouts

    func testOnePageIsTurnedByASwipe() {
        let app = open()
        says(app, "Page 1 of 240", "at the start")
        attach(app, "pdf-continuous")
        layout(app, "One Page")
        says(app, "Page 1 of 240", "in one page")
        attach(app, "pdf-one-1")
        swipe(app, left: true)
        says(app, "Page 2 of 240", "after a swipe")
        swipe(app, left: true)
        says(app, "Page 3 of 240", "after a second swipe")
        attach(app, "pdf-one-3")
        swipe(app, left: false)
        says(app, "Page 2 of 240", "after a swipe back")
        // The same page, the other way of standing.
        layout(app, "Continuous Scroll")
        says(app, "Page 2 of 240", "back in the scroll")
        attach(app, "pdf-continuous-2")
    }

    func testTwoPagesStandSideBySideWhereThereIsRoom() {
        let app = open(turned: .landscapeLeft)
        defer { XCUIDevice.shared.orientation = .portrait }
        layout(app, "Two Pages")
        says(app, "Pages 1 and 2 of 240", "two pages")
        swipe(app, left: true)
        says(app, "Pages 3 and 4 of 240", "after a swipe")
        attach(app, "pdf-two-3")
        layout(app, "Two Pages, Title Page Alone")
        says(app, "Pages 2 and 3 of 240", "with the title page alone")
        attach(app, "pdf-title-2")
        swipe(app, left: false)
        says(app, "Page 1 of 240", "the title page")
        attach(app, "pdf-title-1")
        swipe(app, left: true)
        // Upright a phone shows one, and both again on its side.
        XCUIDevice.shared.orientation = .portrait
        says(app, isPad ? "Pages 2 and 3 of 240" : "Page 2 of 240", "upright")
        attach(app, "pdf-title-upright")
        swipe(app, left: true)
        says(app, isPad ? "Pages 4 and 5 of 240" : "Page 3 of 240", "upright, after a swipe")
        XCUIDevice.shared.orientation = .landscapeRight
        says(app, isPad ? "Pages 4 and 5 of 240" : "Pages 2 and 3 of 240", "on its side again")
        attach(app, "pdf-title-again")
    }

    /// Among the files of a folder nobody is caught in a PDF.
    func testTheOtherFilesAreReached() {
        let app = open()
        let title = { (name: String) in app.navigationBars.staticTexts[name].firstMatch }
        XCTAssertTrue(title("Long book.pdf").appears())
        // The scroll leaves the sideways swipe to the files, as before.
        swipe(app, left: false)
        XCTAssertTrue(title("Damaged.pdf").appears() || title("Locked.pdf").exists, "a swipe did not go to a file")
        attach(app, "pdf-file-before")
        choose(app, "Next File")
        XCTAssertTrue(title("Long book.pdf").appears())
        layout(app, "One Page")
        choose(app, "Next File")
        XCTAssertTrue(title("Scanned.pdf").appears(), "Next File went nowhere")
        choose(app, "Previous File")
        XCTAssertTrue(title("Long book.pdf").appears())
        says(app, "Page 1 of 240", "in the file that was come back to")
        // In the turned layouts a swipe turns pages and stays in the file.
        swipe(app, left: true)
        says(app, "Page 2 of 240", "after a swipe")
        XCTAssertTrue(title("Long book.pdf").exists)
    }

    func testADamagedFileSaysSo() {
        let app = open("1:Books/Damaged.pdf")
        wait(app, "viewer.screen", "the viewer")
        wait(app, "viewer.pdf.unreadable", "what is said of a damaged PDF")
        attach(app, "pdf-damaged")
        XCTAssertFalse(element(app, "viewer.pdf.position").exists)
        tap(app, "viewer.done", "Done")
    }

    /// In the scroll, which has no pages to turn, a swipe goes to the next
    /// file as it does from a picture.
    func testASwipeGoesToTheNextFileInTheScroll() {
        let app = open()
        says(app, "Page 1 of 240", "at the start")
        swipe(app, left: true)
        XCTAssertTrue(app.navigationBars["Scanned.pdf"].appears(), "a swipe does not reach the next file")
        attach(app, "pdf-next-file")
        swipe(app, left: false)
        XCTAssertTrue(app.navigationBars["Long book.pdf"].appears(), "a swipe back does not reach it again")
        // Moved down a little it is still the same file.
        element(app, "viewer.pdf.pages").swipeUp()
        XCTAssertTrue(app.navigationBars["Long book.pdf"].exists, "scrolling went to another file")
    }

    // MARK: Remembered

    /// Over the real core: the layout and the page of a file are there
    /// after the app has gone, and a file opened for the first time takes
    /// the layout chosen last. The seed makes sure nothing is remembered
    /// when the test begins.
    func testAFileOpensWhereItWasLeft() {
        XCUIDevice.shared.orientation = .portrait
        let plain = ["-FerryWelcome", "skip", "-FerrySidebar", "open", "-FerryPlace", "browse"]
        var app = launch(plain + ["-FerrySyncSeed", "books"])
        openBook(app, "One.pdf")
        says(app, "Page 1 of 40", "a file never read")
        layout(app, "One Page")
        for page in 2...4 {
            swipe(app, left: true)
            says(app, "Page \(page) of 40", "after a swipe")
        }
        // Left as a person leaves it. Ended within 0.1 s of the swipe, it
        // had once not written the page yet (2027-01-02, a busy Mac).
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 30), "Ferry did not go to the background")
        app.terminate()

        app = launch(plain)
        openBook(app, "One.pdf")
        says(app, "Page 4 of 40", "after a relaunch")
        swipe(app, left: true)
        says(app, "Page 5 of 40", "a swipe after a relaunch: the layout is not kept")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        openRow(app, "Other.pdf")
        says(app, "Page 1 of 40", "the other file")
        swipe(app, left: true)
        says(app, "Page 2 of 40", "a new file does not take the layout chosen last")
        attach(app, "pdf-new-file")
    }

    private func openBook(_ app: XCUIApplication, _ name: String) {
        reach(app, "home.location.UI Test Books", "the location of the books")
        tap(app, "home.location.UI Test Books", "the location of the books")
        openRow(app, name)
    }

    private func openRow(_ app: XCUIApplication, _ name: String) {
        tap(app, "item.\(name)", name)
        wait(app, "viewer.screen", "the viewer")
    }

    /// The same file in both panes: two readers, each at its own page.
    func testTheSameFileInTwoPanes() {
        let app = open("1:Books/Long book.pdf", ["-FerryBrowse", "1:Books", "-FerryPanes", "YES"])
        let second = element(app, "pane.second")
        let other = second.descendants(matching: .any)["item.Long book.pdf"].firstMatch
        // Not under the window's bar, nor the pane's own above, where a tap
        // would be the bar's. Held at its end, or the list goes on by itself.
        for _ in 0..<8 {
            let isLow = !other.exists || other.frame.midY > app.frame.height * 0.82
            guard isLow || other.frame.midY < second.frame.minY + 120 else { break }
            second.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: isLow ? 0.6 : 0.4))
                .press(
                    forDuration: 0.05,
                    thenDragTo: second.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: isLow ? 0.4 : 0.6)),
                    withVelocity: .slow, thenHoldForDuration: 0.3)
        }
        tapStill(other)
        let positions = app.descendants(matching: .any).matching(identifier: "viewer.pdf.position")
        eventually("there are not two readers") { positions.count == 2 }
        attach(app, "pdf-two-panes")
        // A layout and a page of its own in the lower one, or the right one.
        let last = { (id: String) in
            app.descendants(matching: .any).matching(identifier: id).allElementsBoundByIndex
                .max { $0.frame.minX + $0.frame.minY < $1.frame.minX + $1.frame.minY }
        }
        guard let looks = last("viewer.pdf.looks") else { return XCTFail("no reading options") }
        tapStill(looks)
        tapStill(element(app, "pdf.layout.single"))
        // Or the swipe goes to the next file, as it should in the scroll.
        waitFor(element(app, "pdf.layout.single"), "isSelected == true", "the layout was not taken")
        tap(app, "pdf.looks.done", "Done")
        Patience.rest(1)
        last("viewer.pdf.pages")?.swipeLeft()
        eventually("the second pane did not turn") { last("viewer.pdf.position")?.label == "Page 2 of 240" }
        let labels = positions.allElementsBoundByIndex.map(\.label).sorted()
        XCTAssertEqual(labels, ["Page 1 of 240", "Page 2 of 240"], "the first pane went along")
        attach(app, "pdf-two-panes-turned")
    }

    // MARK: Getting about

    func testWordsAreFound() {
        let app = open()
        layout(app, "One Page")
        choose(app, "Find in Document")
        type(app, "viewer.pdf.find", "NARWHÁL", "the search field")
        waitFor(element(app, "viewer.pdf.find.count"), "label == '1 of 1'", "the search does not find the one place")
        says(app, "Page 57 of 240", "where the word is")
        attach(app, "pdf-found")
        tap(app, "viewer.pdf.find.close", "Close")
        choose(app, "Find in Document")
        type(app, "viewer.pdf.find", "tickets", "the search field")
        waitFor(element(app, "viewer.pdf.find.count"), "label CONTAINS ' of '", "nothing found")
        let first = element(app, "viewer.pdf.position").label
        tap(app, "viewer.pdf.find.next", "Next")
        tap(app, "viewer.pdf.find.next", "Next")
        eventually("the next place is not gone to") { self.element(app, "viewer.pdf.position").label != first }
        attach(app, "pdf-found-many")
    }

    func testThePlacesToGoTo() {
        let app = open()
        layout(app, "One Page")
        // The document's own contents.
        tap(app, "viewer.pdf.contents", "Contents")
        wait(app, "pdf.chapter.0", "the chapters")
        attach(app, "pdf-chapters")
        tap(app, "pdf.chapter.3", "chapter 4")
        says(app, "Page 32 of 240", "chapter 4")
        attach(app, "pdf-back")
        tap(app, "viewer.pdf.back", "the way back")
        says(app, "Page 1 of 240", "back")
        // Its pages, small.
        tap(app, "viewer.pdf.contents", "Contents")
        tapStill(button(app, "Pages"))
        wait(app, "pdf.page.6", "the page pictures")
        Patience.rest(2)
        attach(app, "pdf-pictures")
        tap(app, "pdf.page.6", "page 6")
        says(app, "Page 6 of 240", "from its picture")
        // By number.
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "240")
        says(app, "Page 240 of 240", "by its number")
    }

    /// The last page of a scroll never comes to the top; it is where the
    /// person asked to be all the same.
    func testTheLastPageOfAScroll() {
        let app = open()
        layout(app, "One Page")
        layout(app, "Continuous Scroll")
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "240")
        says(app, "Page 240 of 240", "the last page")
    }

    func testALinkIsFollowedAndTheWayBackOffered() {
        let app = open()
        layout(app, "One Page")
        // On the title page, by its place there: 420 by 595 points.
        let pages = element(app, "viewer.pdf.pages")
        let (width, height) = (pages.frame.width, pages.frame.width / 420 * 595)
        let top = (pages.frame.height - height) / 2
        guard !isPad, top > 0 else { return }
        pages.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: width * 90 / 420, dy: top + height * 274 / 595)).tap()
        says(app, "Page 22 of 240", "where the link leads")
        tap(app, "viewer.pdf.back", "the way back")
        says(app, "Page 1 of 240", "back")
        pages.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: width * 90 / 420, dy: top + height * 314 / 595)).tap()
        let browser = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        XCTAssertTrue(browser.wait(for: .runningForeground, timeout: 40), "a link to a website is not opened")
        browser.terminate()
    }

    /// Words are selected and copied by a long press, and the viewer's menu
    /// opens all the same afterwards.
    func testWordsAreCopied() {
        let app = open()
        says(app, "Page 1 of 240", "at the start")
        element(app, "viewer.pdf.pages").coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.28))
            .press(forDuration: 1.2)
        let copy = app.descendants(matching: .any).matching(
            NSPredicate(format: "label == 'Copy' AND (elementType == 54 OR elementType == 9)")
        ).firstMatch
        XCTAssertTrue(copy.appears(), "nothing offers to copy")
        attach(app, "pdf-selected")
        copy.tap()
        layout(app, "One Page")
        says(app, "Page 1 of 240", "in one page")
    }

    /// A document that asks for a website and a script as it opens.
    func testADocumentsOwnActionsDoNotRun() {
        let app = open("1:Books/Scripted.pdf")
        says(app, "Page 1 of 1", "the document")
        Patience.rest(4)
        XCTAssertEqual(app.state, .runningForeground, "the document opened something")
        XCTAssertFalse(app.alerts.firstMatch.exists, "the document's script ran")
        attach(app, "pdf-scripted")
    }

    // MARK: Comfort

    func testATapHidesTheBars() {
        let app = open()
        says(app, "Page 1 of 240", "at the start")
        let middle = element(app, "viewer.pdf.pages").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        middle.tap()
        waitGone(element(app, "viewer.done"), "the bar")
        attach(app, "pdf-alone")
        middle.tap()
        wait(app, "viewer.done", "the bar again")
    }

    func testDarkPagesAndTrimmedMargins() {
        let app = open("1:Books/Wide margins.pdf")
        layout(app, "One Page")
        swipe(app, left: true)
        says(app, "Page 2 of 12", "a page with margins")
        attach(app, "pdf-margins")
        look(app, "trim")
        Patience.rest(3)
        says(app, "Page 2 of 12", "the same page, cut")
        attach(app, "pdf-trimmed")
        look(app, "paper.black")
        Patience.rest(2)
        says(app, "Page 2 of 12", "the same page, dark")
        attach(app, "pdf-dark")
        XCUIDevice.shared.orientation = .landscapeLeft
        Patience.rest(2)
        attach(app, "pdf-dark-turned")
        XCUIDevice.shared.orientation = .portrait
        // A button still on its way has no place that can be asked for.
        Patience.rest(2)
        look(app, "paper.white")
        look(app, "trim")
        Patience.rest(2)
        attach(app, "pdf-margins-again")
        layout(app, "Continuous Scroll")
        look(app, "trim")
        Patience.rest(3)
        attach(app, "pdf-trimmed-scroll")
    }

    func testAZoomIsKeptFromPageToPage() {
        let app = open()
        layout(app, "One Page")
        element(app, "viewer.pdf.pages").pinch(withScale: isPad ? 3 : 1.7, velocity: isPad ? 3 : 1.5)
        Patience.rest(1)
        attach(app, "pdf-zoomed-1")
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "2")
        says(app, "Page 2 of 240", "the next page")
        Patience.rest(1)
        attach(app, "pdf-zoomed-2")
    }

    func testPagesFromRightToLeft() {
        let app = open()
        layout(app, "One Page")
        look(app, "rtl")
        says(app, "Page 1 of 240", "the same page")
        swipe(app, left: false)
        says(app, "Page 2 of 240", "after a swipe to the right")
        swipe(app, left: true)
        says(app, "Page 1 of 240", "after a swipe to the left")
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        layout(app, "Two Pages")
        says(app, "Pages 1 and 2 of 240", "two pages")
        attach(app, "pdf-right-to-left")
        swipe(app, left: false)
        says(app, "Pages 3 and 4 of 240", "the next two")
    }

    /// The device is turned and the bars go while a page still turns, which
    /// ended the app (SPEC §27, 2026-12-30). A finger's turn cannot be met at
    /// one certain moment from here; that Ferry leaves the page turner alone
    /// until its page has landed, the unit tests see each time.
    func testARestlessHand() {
        let app = open()
        defer { XCUIDevice.shared.orientation = .portrait }
        for name in ["One Page", "Two Pages", "Two Pages, Title Page Alone"] {
            layout(app, name)
            for round in 0..<6 {
                swipe(app, left: round % 3 != 2)
                if round.isMultiple(of: 2) {
                    XCUIDevice.shared.orientation = round % 4 == 0 ? .landscapeLeft : .portrait
                } else {
                    element(app, "viewer.pdf.pages").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
                    swipe(app, left: true)
                    element(app, "viewer.pdf.pages").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
                }
            }
            XCUIDevice.shared.orientation = .portrait
            XCTAssertEqual(app.state, .runningForeground, name)
            XCTAssertTrue(element(app, "viewer.pdf.position").appears(), "the reader is gone: \(name)")
            // Where the bars are away, a tap brings them back.
            let more = element(app, "viewer.more")
            if !more.isReady(in: app, within: 4) {
                element(app, "viewer.pdf.pages").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
            }
            waitHittable(more, "the bars do not come back: \(name)")
        }
    }

    /// The keys of a keyboard, where there is one (SPEC §22.8).
    func testTheKeysTurnPages() throws {
        try XCTSkipUnless(isPad, "a keyboard is for the iPad")
        let app = open()
        layout(app, "One Page")
        for (key, page) in [(XCUIKeyboardKey.rightArrow, 2), (.space, 3), (.leftArrow, 2)] {
            app.typeKey(key, modifierFlags: [])
            says(app, "Page \(page) of 240", "after a key")
        }
        app.typeKey(.downArrow, modifierFlags: .command)
        says(app, "Page 240 of 240", "at the end")
        app.typeKey(.upArrow, modifierFlags: .command)
        says(app, "Page 1 of 240", "at the start")
        app.typeKey("f", modifierFlags: .command)
        wait(app, "viewer.pdf.find", "the search, from Command F")
    }

    /// With the bars the number is a button of theirs. On the page alone it
    /// goes when the page has rested, and comes back.
    func testThePageNumberGoesAndComesBack() {
        let app = open("1:Books/Long book.pdf", ["-FerryPageNumberStays", "NO"], turned: .landscapeLeft)
        defer { XCUIDevice.shared.orientation = .portrait }
        layout(app, "One Page")
        let pages = element(app, "viewer.pdf.pages")
        let hide = {
            pages.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
            self.eventually("a tap does not hide the bar") { !self.element(app, "viewer.done").isHittable }
        }
        hide()
        let number = element(app, "viewer.pdf.position")
        XCTAssertTrue(number.appears())
        Patience.rest(5)
        // Found all the same: a screen reader is not to lose it.
        XCTAssertTrue(number.exists)
        attach(app, "pdf-number-gone")
        // A tap where it was is a tap on the page.
        number.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertFalse(app.alerts.firstMatch.exists, "a number nobody sees was tapped")
        eventually("a tap does not bring the bar back") { self.element(app, "viewer.done").isHittable }
        hide()
        Patience.rest(1)
        attach(app, "pdf-alone-turned")
        swipe(app, left: true)
        says(app, "Page 2 of 240", "after a swipe")
        XCTAssertFalse(element(app, "viewer.done").isHittable, "the bar came back with the page")
        Patience.rest(1)
        attach(app, "pdf-alone-turned-2")
    }

    // MARK: Passwords and bookmarks

    private func password(_ app: XCUIApplication, _ text: String) {
        tap(app, "viewer.pdf.password", "Enter Password")
        let field = app.alerts.secureTextFields.firstMatch
        XCTAssertTrue(field.appears(), "no field for the password")
        field.typeText(text)
        tapStill(app.alerts.buttons["Open"].firstMatch)
    }

    func testAPasswordIsAskedForEachTime() {
        var app = open("1:Books/Locked.pdf")
        wait(app, "viewer.pdf.password", "the question for a password")
        password(app, "wrong")
        wait(app, "viewer.pdf.password.wrong", "what is said of a wrong password")
        attach(app, "pdf-password")
        password(app, "harbour")
        says(app, "Page 1 of 8", "with its password")
        tap(app, "viewer.pdf.contents", "Contents")
        wait(app, "pdf.contents.done", "the contents of a locked document")
        tapStill(button(app, "Pages"))
        wait(app, "pdf.page.2", "a page picture")
        Patience.rest(2)
        attach(app, "pdf-password-pictures")
        app.terminate()
        app = open("1:Books/Locked.pdf")
        wait(app, "viewer.pdf.password", "the question, a second time")
    }

    func testABookmark() {
        let app = open()
        layout(app, "One Page")
        swipe(app, left: true)
        says(app, "Page 2 of 240", "after a swipe")
        choose(app, "Add Bookmark")
        eventually("no bookmark is shown") {
            (self.element(app, "viewer.pdf.position").value as? String) == "Bookmarked"
        }
        attach(app, "pdf-bookmarked")
        swipe(app, left: true)
        says(app, "Page 3 of 240", "after another")
        tap(app, "viewer.pdf.contents", "Contents")
        tapStill(button(app, "Bookmarks"))
        wait(app, "pdf.bookmark.2", "the bookmark")
        attach(app, "pdf-bookmarks")
        tap(app, "pdf.bookmark.2", "the bookmark")
        says(app, "Page 2 of 240", "from the bookmark")
        choose(app, "Remove Bookmark")
        eventually("the bookmark is still shown") {
            (self.element(app, "viewer.pdf.position").value as? String) != "Bookmarked"
        }
    }

    /// Of a document in a vault nothing may be written down.
    func testInAVaultThereAreNoBookmarks() {
        let app = open("7:Long book.pdf")
        says(app, "Page 1 of 240", "the document")
        tap(app, "viewer.pdf.contents", "Contents")
        wait(app, "pdf.chapter.0", "the chapters")
        XCTAssertFalse(app.buttons["Bookmarks"].exists, "bookmarks are offered in a vault")
        tap(app, "pdf.contents.done", "Done")
        tap(app, "viewer.more", "More")
        XCTAssertTrue(app.buttons["Find in Document"].firstMatch.appears(), "the menu")
        XCTAssertFalse(app.buttons["Add Bookmark"].exists, "a bookmark is offered in a vault")
    }

    // MARK: How it looks

    func testTheReaderInLargeLettersAndInTheDark() {
        XCUIDevice.shared.appearance = .dark
        defer { XCUIDevice.shared.appearance = .light }
        let large = ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        let app = open("1:Books/Long book.pdf", large)
        says(app, "Page 1 of 240", "the document")
        attach(app, "pdf-xxxl")
        tap(app, "viewer.pdf.contents", "Contents")
        wait(app, "pdf.chapter.0", "the chapters")
        attach(app, "pdf-xxxl-chapters")
        tap(app, "pdf.chapter.1", "chapter 2")
        says(app, "Page 12 of 240", "chapter 2")
        attach(app, "pdf-xxxl-back")
        choose(app, "Find in Document")
        type(app, "viewer.pdf.find", "tickets", "the search field")
        waitFor(element(app, "viewer.pdf.find.count"), "label CONTAINS ' of '", "nothing found")
        attach(app, "pdf-xxxl-find")
    }
}

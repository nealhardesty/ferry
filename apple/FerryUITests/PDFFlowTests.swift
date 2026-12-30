import XCTest

/// Reading PDFs (SPEC §22.10), on an iPhone and an iPad.
final class PDFFlowTests: FlowTestCase {
    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// Opens a PDF of the preview, on its own or among the files of its
    /// folder. Every test says which way up the device is.
    private func open(
        _ path: String = "1:Books/Long book.pdf", _ more: [String] = [], turned: UIDeviceOrientation = .portrait
    ) -> XCUIApplication {
        XCUIDevice.shared.orientation = turned
        let app = launch(
            [
                "-FerryPreviewCore", "YES", "-FerryPreviewExtras", "YES", "-FerryWelcome", "skip", "-FerrySidebar",
                "closed", "-FerryView", path,
            ] + more)
        return app
    }

    /// Chooses from the viewer's menu; `under` is the item it is inside.
    private func choose(_ app: XCUIApplication, _ label: String, under: String? = nil) {
        tap(app, "viewer.more", "More")
        if let under {
            let parent = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", under)).firstMatch
            XCTAssertTrue(parent.appears(), "the menu has no \(under)")
            tapStill(parent)
        }
        tapStill(button(app, label))
    }

    private func layout(_ app: XCUIApplication, _ name: String) { choose(app, name, under: "Page Layout") }

    private func says(
        _ app: XCUIApplication, _ words: String, _ what: String, file: StaticString = #filePath, line: UInt = #line
    ) {
        let position = element(app, "viewer.pdf.position")
        XCTAssertTrue(position.appears(), "no page number", file: file, line: line)
        waitFor(position, "label == '\(words)'", "\(what): it says \(position.label)", file: file, line: line)
    }

    /// Swipes in the middle of the page.
    private func swipe(_ app: XCUIApplication, left: Bool) {
        let page = element(app, "viewer.pdf.pages")
        page.coordinate(withNormalizedOffset: CGVector(dx: left ? 0.8 : 0.2, dy: 0.5)).press(
            forDuration: 0.02, thenDragTo: page.coordinate(withNormalizedOffset: CGVector(dx: left ? 0.15 : 0.85, dy: 0.5)),
            withVelocity: .fast, thenHoldForDuration: 0)
    }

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
        XCTAssertTrue(title("Scripted.pdf").appears() || title("Locked.pdf").appears(), "Next File went nowhere")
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
        let (first, second) = (element(app, "pane.main"), element(app, "pane.second"))
        let other = second.descendants(matching: .any)["item.Long book.pdf"].firstMatch
        // Not under the window's bar, where a tap would be the bar's.
        for _ in 0..<6 where !other.isHittable || other.frame.midY > app.frame.height * 0.82 {
            second.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.6))
                .press(forDuration: 0.05, thenDragTo: second.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.3)))
        }
        tapStill(other)
        let positions = app.descendants(matching: .any).matching(identifier: "viewer.pdf.position")
        eventually("there are not two readers") { positions.count == 2 }
        attach(app, "pdf-two-panes")
        // A layout and a page of its own in the one last opened.
        layout(app, "One Page")
        let pages = second.descendants(matching: .any)["viewer.pdf.pages"].firstMatch
        XCTAssertTrue(pages.appears(), "the second pane shows no pages")
        pages.swipeLeft()
        let (here, there) = (
            second.descendants(matching: .any)["viewer.pdf.position"].firstMatch,
            first.descendants(matching: .any)["viewer.pdf.position"].firstMatch
        )
        waitFor(here, "label == 'Page 2 of 240'", "the second pane did not turn")
        XCTAssertEqual(there.label, "Page 1 of 240", "the first pane went along")
        attach(app, "pdf-two-panes-turned")
    }
}

import XCTest

/// Reading a whole book (SPEC §22.10): through it, on with it, as text,
/// aloud, and with some of its pages.
final class PDFReadingFlowTests: PDFFlowTestCase {
    private func scrub(_ app: XCUIApplication, to part: CGFloat) {
        let line = wait(app, "viewer.pdf.scrubber", "the line through the book")
        line.coordinate(withNormalizedOffset: CGVector(dx: 0.02, dy: 0.5)).press(
            forDuration: 0.2, thenDragTo: line.coordinate(withNormalizedOffset: CGVector(dx: part, dy: 0.5)),
            withVelocity: .slow, thenHoldForDuration: 0.3)
    }

    private func page(_ app: XCUIApplication) -> Int {
        let words = element(app, "viewer.pdf.position").label.split(separator: " ")
        return words.count > 1 ? Int(words[1]) ?? 0 : 0
    }

    func testTheLineThroughTheBook() {
        let app = open()
        attach(app, "pdf-foot")
        scrub(app, to: 0.5)
        eventually("it does not go to the middle") { (100...140).contains(self.page(app)) }
        attach(app, "pdf-scrubbed")
        tap(app, "viewer.pdf.back", "the way back")
        says(app, "Page 1 of 240", "back")
        // On its side, where the line is beside the number.
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        Patience.rest(2)
        scrub(app, to: 0.98)
        eventually("it does not go to the end") { self.page(app) > 200 }
        attach(app, "pdf-foot-turned")
    }

    func testAThousandPages() {
        let app = open("1:Books/Thousand pages.pdf")
        scrub(app, to: 0.5)
        eventually("it does not go to the middle") { (450...550).contains(self.page(app)) }
        layout(app, "One Page")
        swipe(app, left: true)
        look(app, "as-text")
        wait(app, "viewer.pdf.text", "the text")
        attach(app, "pdf-thousand-text")
        XCTAssertEqual(app.state, .runningForeground)
    }

    func testReadingIsGoneOnWith() {
        let app = open()
        layout(app, "One Page")
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "57")
        says(app, "Page 57 of 240", "a page")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        go(app, to: "Recents")
        let row = wait(app, "reading.item.Long book.pdf", "Continue Reading")
        Patience.rest(2)
        attach(app, "pdf-continue")
        tapStill(row)
        says(app, "Page 57 of 240", "gone on with")
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "80")
        says(app, "Page 80 of 240", "read on")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        // Recents was under the viewer all the time.
        waitFor(row, "label CONTAINS 'Page 80 of 240'", "Continue Reading says \(row.label)")
        tap(app, "recents.clear", "Clear")
        waitGone(element(app, "reading.item.Long book.pdf"), "Continue Reading, cleared")
    }

    func testNothingOfAVaultIsUnderWay() {
        let app = open("7:Long book.pdf")
        layout(app, "One Page")
        swipe(app, left: true)
        says(app, "Page 2 of 240", "after a swipe")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        go(app, to: "Recents")
        Patience.rest(2)
        XCTAssertFalse(element(app, "reading.item.Long book.pdf").exists, "a file of a vault is listed")
    }

    func testTheEdgesTurnThePage() {
        let app = open()
        layout(app, "One Page")
        let pages = element(app, "viewer.pdf.pages")
        let right = pages.coordinate(withNormalizedOffset: CGVector(dx: 0.96, dy: 0.5))
        right.tap()
        says(app, "Page 2 of 240", "a tap at the right edge")
        pages.coordinate(withNormalizedOffset: CGVector(dx: 0.04, dy: 0.5)).tap()
        says(app, "Page 1 of 240", "a tap at the left edge")
        look(app, "edges")
        right.tap()
        eventually("a tap no longer hides the bars") { !self.element(app, "viewer.done").isHittable }
        says(app, "Page 1 of 240", "the edges are switched off")
    }

    func testItScrollsByItself() {
        let app = open()
        tap(app, "viewer.pdf.looks", "Reading Options")
        let row = element(app, "pdf.self-scroll")
        for _ in 0..<4 where !row.isHittable { element(app, "pdf.looks").swipeUp() }
        tapStill(row)
        wait(app, "viewer.pdf.self-scroll", "its buttons")
        for _ in 0..<8 { tap(app, "viewer.pdf.self-scroll.plus", "Faster") }
        eventually("it does not scroll") { self.page(app) >= 3 }
        attach(app, "pdf-self-scroll")
        tap(app, "viewer.pdf.self-scroll.xmark", "Stop")
        waitGone(element(app, "viewer.pdf.self-scroll"), "its buttons")
    }

    func testABookIsShownAsText() {
        let app = open()
        layout(app, "One Page")
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "12")
        look(app, "as-text")
        wait(app, "viewer.pdf.text", "the text")
        says(app, "Page 12 of 240", "the same page")
        attach(app, "pdf-text")
        look(app, "paper.sepia")
        Patience.rest(1)
        attach(app, "pdf-text-sepia")
        element(app, "viewer.pdf.text").swipeUp()
        element(app, "viewer.pdf.text").swipeUp()
        eventually("the page does not follow the text") { self.page(app) > 12 }
        let there = page(app)
        look(app, "as-text")
        eventually("the pages are not shown at the same place") { self.page(app) == there }
    }

    func testPicturesOfPagesAreRead() {
        let app = open("1:Books/Scanned.pdf")
        look(app, "as-text")
        wait(app, "viewer.pdf.text.show-page", "why there are no words")
        wait(app, "viewer.pdf.scans.read", "Recognize Text beside it")
        attach(app, "pdf-scan-no-text")
        tap(app, "viewer.pdf.text.show-page", "Show the Page")
        wait(app, "viewer.pdf.pages", "the pages")
        choose(app, "Find in Document")
        let read = wait(app, "viewer.pdf.scans.read", "Recognize Text")
        attach(app, "pdf-scan-offer")
        tapStill(read)
        waitGone(read, "the offer")
        // The system may load what it needs first, for half a minute.
        XCTAssertTrue(
            element(app, "viewer.pdf.scans.stop").waitForNonExistence(timeout: 180), "the pictures are not read")
        type(app, "viewer.pdf.find", "crossing", "the search field")
        waitFor(element(app, "viewer.pdf.find.count"), "label CONTAINS ' of '", "nothing found in a picture")
        attach(app, "pdf-scan-found")
    }

    func testABookIsReadAloud() {
        let app = open()
        layout(app, "One Page")
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "12")
        choose(app, "Read Aloud")
        wait(app, "viewer.pdf.speech", "its buttons")
        Patience.rest(2)
        attach(app, "pdf-aloud")
        tap(app, "viewer.pdf.speech.pause.fill", "Pause")
        wait(app, "viewer.pdf.speech.play.fill", "Read On")
        tap(app, "viewer.pdf.speech.timer", "Sleep Timer")
        XCTAssertTrue(button(app, "End of Chapter").appears(), "no timer to the end of the chapter")
        attach(app, "pdf-aloud-timer")
        tapStill(button(app, "End of Chapter"))
        tap(app, "viewer.pdf.speech.xmark", "Stop")
        waitGone(element(app, "viewer.pdf.speech"), "its buttons")
    }

    func testSomePagesAreSaved() {
        let app = open("1:Books/Long book.pdf", ["-FerryBrowse", "1:Books"])
        choose(app, "Save or Print Pages…")
        let field = wait(app, "pdf.take.pages", "the pages")
        // What is typed takes the place of the page it had.
        tapStill(field)
        Patience.rest(1)
        field.typeText("3, 8-12")
        XCTAssertEqual(field.value as? String, "3, 8-12")
        attach(app, "pdf-take")
        tap(app, "pdf.take.save", "Save as a New PDF")
        wait(app, "pdf.take.saved", "that it is saved")
        attach(app, "pdf-taken")
        tap(app, "pdf.take.done", "Done")
        tap(app, "viewer.done", "Done")
        XCTAssertTrue(element(app, "item.Long book p3–12.pdf").appears(), "the new file is not there")
    }

    func testALookAtALink() {
        let app = open()
        layout(app, "One Page")
        let pages = element(app, "viewer.pdf.pages")
        let (width, height) = (pages.frame.width, pages.frame.width / 420 * 595)
        let top = (pages.frame.height - height) / 2
        guard !isPad, top > 0 else { return }
        let link = pages.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: width * 90 / 420, dy: top + height * 274 / 595))
        link.press(forDuration: 1)
        wait(app, "viewer.pdf.peek", "the look")
        Patience.rest(1)
        attach(app, "pdf-peek")
        says(app, "Page 1 of 240", "it went there")
        tap(app, "viewer.pdf.peek.pane", "Open in the Other Pane")
        let positions = app.descendants(matching: .any).matching(identifier: "viewer.pdf.position")
        eventually("the other pane is not at the link's page") {
            positions.allElementsBoundByIndex.map(\.label).sorted() == ["Page 1 of 240", "Page 22 of 240"]
        }
        attach(app, "pdf-peek-pane")
    }

    func testNotesBesideTheBook() {
        let app = open("1:Books/Long book.pdf", ["-FerryBrowse", "1:Books"])
        choose(app, "Notes Beside It")
        XCTAssertTrue(app.textViews.firstMatch.appears(), "no editor for the notes")
        attach(app, "pdf-notes")
    }

    func testTwoTapsFillTheWidthWithTheColumn() {
        let app = open()
        layout(app, "One Page")
        swipe(app, left: true)
        says(app, "Page 2 of 240", "a page of text")
        attach(app, "pdf-column-before")
        element(app, "viewer.pdf.pages").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45)).doubleTap()
        Patience.rest(1)
        attach(app, "pdf-column")
        element(app, "viewer.pdf.pages").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45)).doubleTap()
        Patience.rest(1)
        attach(app, "pdf-column-after")
    }

    /// Papers, and the sheet that chooses them, in large letters too.
    func testTheReadingOptionsInLargeLetters() {
        let app = open(
            "1:Books/Long book.pdf",
            ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"])
        tap(app, "viewer.pdf.looks", "Reading Options")
        wait(app, "pdf.looks", "the sheet")
        attach(app, "pdf-looks-xxxl")
        element(app, "pdf.looks").swipeUp()
        attach(app, "pdf-looks-xxxl-2")
        tap(app, "pdf.looks.done", "Done")
        look(app, "as-text")
        wait(app, "viewer.pdf.text", "the text")
        Patience.rest(1)
        attach(app, "pdf-text-xxxl")
    }

    /// The voice's buttons stand under two pages too, and cover none of them.
    func testTwoPagesInTheDark() {
        let app = open(turned: .landscapeLeft)
        defer { XCUIDevice.shared.orientation = .portrait }
        layout(app, "Two Pages")
        attach(app, "pdf-two")
        tap(app, "viewer.pdf.looks", "Reading Options")
        tapStill(element(app, "pdf.paper.black"))
        attach(app, "pdf-two-looks")
        tap(app, "pdf.looks.done", "Done")
        choose(app, "Read Aloud")
        let voice = wait(app, "viewer.pdf.speech", "its buttons")
        Patience.rest(2)
        attach(app, "pdf-two-aloud")
        eventually("the voice's buttons lie over the pages") {
            self.element(app, "viewer.pdf.pages").frame.maxY <= voice.frame.minY + 1
        }
        tap(app, "viewer.pdf.speech.xmark", "Stop")
    }

    func testTheReadingOptions() {
        let app = open()
        tap(app, "viewer.pdf.looks", "Reading Options")
        wait(app, "pdf.looks", "the sheet")
        Patience.rest(1)
        attach(app, "pdf-looks")
        for paper in ["sepia", "gray", "black"] {
            tapStill(element(app, "pdf.paper.\(paper)"))
            Patience.rest(1)
            attach(app, "pdf-looks-\(paper)")
        }
        tap(app, "pdf.looks.done", "Done")
        layout(app, "One Page")
        tap(app, "viewer.pdf.position", "the page number")
        type(app, "240")
        says(app, "Page 240 of 240", "the page with a picture")
        Patience.rest(2)
        attach(app, "pdf-black-photo")
        element(app, "viewer.pdf.pages").tap()
        Patience.rest(1)
        attach(app, "pdf-black-alone")
    }
}

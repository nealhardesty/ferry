import XCTest

/// Going from file to file by a swipe, whatever the files are (SPEC §16.2).
final class ViewerPagerFlowTests: FlowTestCase {
    private func open(_ path: String, _ more: [String] = []) -> XCUIApplication {
        XCUIDevice.shared.orientation = .portrait
        return launch(
            [
                "-FerryPreviewCore", "YES", "-FerryPreviewRoll", "YES", "-FerryWelcome", "skip", "-FerrySidebar",
                "closed", "-FerryView", path,
            ] + more)
    }

    private func title(_ app: XCUIApplication, _ name: String) -> XCUIElement { app.navigationBars[name].firstMatch }

    /// A finger across the middle of the file.
    private func drag(_ app: XCUIApplication, from: CGFloat, to: CGFloat) {
        let screen = element(app, "viewer.screen")
        screen.coordinate(withNormalizedOffset: CGVector(dx: from, dy: 0.5)).press(
            forDuration: 0.02, thenDragTo: screen.coordinate(withNormalizedOffset: CGVector(dx: to, dy: 0.5)),
            withVelocity: .fast, thenHoldForDuration: 0)
    }

    func testManyPhotosOneAfterAnother() {
        let app = open("1:Roll/Photo 001.png")
        XCTAssertTrue(title(app, "Photo 001.png").appears())
        for _ in 0..<25 { drag(app, from: 0.85, to: 0.15) }
        Patience.rest(1)
        let shown = app.navigationBars.firstMatch.identifier
        let number = Int(shown.dropFirst("Photo ".count).prefix(3)) ?? 0
        XCTAssertGreaterThanOrEqual(number, 20, "25 swipes came to \(shown)")
        XCTAssertEqual(element(app, "viewer.position").label, "\(number) of 100")
        attach(app, "pager-photo")
        for _ in 0..<3 { drag(app, from: 0.15, to: 0.85) }
        eventually("back is not back") { self.title(app, String(format: "Photo %03d.png", number - 3)).exists }
    }

    /// A zoomed photo moves under the finger, and at its edge the next file
    /// comes.
    func testAZoomedPhotoAndItsEdge() {
        let app = open("1:Roll/Photo 002.png")
        XCTAssertTrue(title(app, "Photo 002.png").appears())
        Patience.rest(1)
        element(app, "viewer.screen").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).doubleTap()
        Patience.rest(1)
        drag(app, from: 0.6, to: 0.4)
        Patience.rest(1)
        attach(app, "pager-zoomed")
        XCTAssertTrue(title(app, "Photo 002.png").exists, "the photo did not move first")
        for _ in 0..<8 where !title(app, "Photo 003.png").exists {
            drag(app, from: 0.85, to: 0.15)
            Patience.rest(1)
        }
        XCTAssertTrue(title(app, "Photo 003.png").exists, "nobody gets past a zoomed photo")
    }

    func testTurnedInTheMiddleOfASwipe() {
        let app = open("1:Roll/Photo 001.png")
        XCTAssertTrue(title(app, "Photo 001.png").appears())
        defer { XCUIDevice.shared.orientation = .portrait }
        for turn in [UIDeviceOrientation.landscapeLeft, .portrait, .landscapeRight, .portrait] {
            drag(app, from: 0.85, to: 0.15)
            XCUIDevice.shared.orientation = turn
        }
        Patience.rest(2)
        attach(app, "pager-turned")
        let shown = app.navigationBars.firstMatch.identifier
        let number = Int(shown.dropFirst("Photo ".count).prefix(3)) ?? 0
        XCTAssertGreaterThanOrEqual(number, 2)
        // It still turns, one at a time.
        drag(app, from: 0.85, to: 0.15)
        XCTAssertTrue(title(app, String(format: "Photo %03d.png", number + 1)).appears(), "it turns no more")
    }

    func testFromRightToLeft() {
        let app = open(
            "1:Roll/Photo 001.png", ["-AppleTextDirection", "YES", "-NSForceRightToLeftWritingDirection", "YES"])
        XCTAssertTrue(title(app, "Photo 001.png").appears())
        drag(app, from: 0.15, to: 0.85)
        XCTAssertTrue(title(app, "Photo 002.png").appears(), "the next file is not on the left")
        drag(app, from: 0.85, to: 0.15)
        XCTAssertTrue(title(app, "Photo 001.png").appears(), "the last one is not on the right")
    }

    /// A text opens by itself: no swipe leaves it, whatever was typed.
    func testUnsavedTextIsNotLeft() {
        let app = open("1:Mixed/C notes.txt")
        tap(app, "editor.edit", "Edit")
        typeInEditor(app, "tide")
        drag(app, from: 0.85, to: 0.15)
        drag(app, from: 0.15, to: 0.85)
        Patience.rest(1)
        XCTAssertTrue(title(app, "C notes.txt").exists, "a swipe left unsaved text")
        XCTAssertTrue(
            (element(app, "editor.text").value as? String)?.localizedCaseInsensitiveContains("tide") == true,
            "the text is gone")
        attach(app, "pager-unsaved")
        tap(app, "viewer.done", "Done")
        XCTAssertTrue(element(app, "editor.close.discard").appears(), "nobody asked for the unsaved text")
    }

    /// From kind to kind and back.
    func testFromKindToKind() {
        let app = open("1:Mixed/A picture.png")
        for name in ["B tone.wav", "D picture.png"] {
            drag(app, from: 0.85, to: 0.15)
            XCTAssertTrue(title(app, name).appears(), "no \(name)")
            Patience.rest(1)
            attach(app, "pager-" + name.prefix(1))
        }
        for name in ["B tone.wav", "A picture.png"] {
            drag(app, from: 0.15, to: 0.85)
            XCTAssertTrue(title(app, name).appears(), "no \(name) on the way back")
        }
    }
}

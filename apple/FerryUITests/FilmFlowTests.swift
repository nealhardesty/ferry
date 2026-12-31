import XCTest

/// A film as Ferry is left (SPEC §22.1): on an iPad it goes on in the
/// system's small window, and one from a vault never does (SPEC §10.5).
final class FilmFlowTests: FlowTestCase {
    private let home = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    private var small: XCUIElement { home.windows["PIP-SBInteractionPassThroughView"].firstMatch }

    /// Opens a film and plays it.
    private func play(_ file: String) throws -> XCUIApplication {
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .pad, "An iPhone shows no small window by itself.")
        XCUIDevice.shared.orientation = .portrait
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewFilm", "YES", "-FerryWelcome", "skip", "-FerrySidebar", "closed",
            "-FerryView", file,
        ])
        wait(app, "viewer.screen", "the film")
        waitGone(app.activityIndicators.firstMatch, "the wait for the film")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(Patience.until { self.moves(app) }, "the film does not play")
        attach(app, "film-plays")
        return app
    }

    /// The film counts its own tenths of a second: two pictures of its middle
    /// differ, once the player's controls have gone too.
    private func moves(_ app: XCUIApplication) -> Bool {
        func middle() -> Data? {
            guard let all = app.screenshot().image.cgImage else { return nil }
            let part = CGRect(
                x: all.width / 4, y: all.height * 9 / 20, width: all.width / 2, height: all.height / 10)
            return all.cropping(to: part).flatMap { UIImage(cgImage: $0).pngData() }
        }
        let first = middle()
        sleep(1)
        let second = middle()
        sleep(1)
        let third = middle()
        return first != second && second != third
    }

    func testAFilmGoesOnInTheSmallWindow() throws {
        let app = try play("1:Reels/Crossing.mp4")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(small.appears(), "the film did not go on in the small window")
        attach(home, "film-small")
        app.activate()
        tapStill(wait(app, "viewer.done", "Done"))
        waitGone(element(app, "viewer.screen"), "the film")
        waitGone(small, "the small window, after its file was closed")
    }

    func testAFilmOfAVaultDoesNotLeaveFerry() throws {
        let app = try play("7:Crossing.mp4")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: FlowTestCase.patience), "Ferry did not leave")
        XCTAssertFalse(small.appears(within: 5), "a film of a vault is on the Home Screen")
        attach(home, "film-vault-home")
        app.activate()
        wait(app, "viewer.screen", "the film, again")
        sleep(1)
        XCTAssertFalse(moves(app), "it started by itself")
        attach(app, "film-vault-back")
    }
}

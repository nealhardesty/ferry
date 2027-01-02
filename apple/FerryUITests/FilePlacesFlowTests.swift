import XCTest

/// Files opened from Recents, Favorites and a search, with the next one a
/// swipe away, and the way from there to their folder (SPEC §16.2).
final class FilePlacesFlowTests: FlowTestCase {
    private func start(_ arguments: [String]) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryPreviewRoll", "YES", "-FerryWelcome", "skip"] + arguments)
    }

    private func title(_ app: XCUIApplication, _ name: String) -> XCUIElement { app.navigationBars[name].firstMatch }

    private func swipe(_ app: XCUIApplication, forward: Bool = true) {
        let screen = element(app, "viewer.screen")
        let (from, to) = forward ? (0.85, 0.15) : (0.15, 0.85)
        screen.coordinate(withNormalizedOffset: CGVector(dx: from, dy: 0.5)).press(
            forDuration: 0.02, thenDragTo: screen.coordinate(withNormalizedOffset: CGVector(dx: to, dy: 0.5)),
            withVelocity: .fast, thenHoldForDuration: 0)
    }

    /// Opened with the two beside it there, and closed again.
    private func goesOn(
        _ app: XCUIApplication, from number: Int, file: StaticString = #filePath, line: UInt = #line
    ) {
        func name(_ number: Int) -> String { String(format: "Photo %03d.png", number) }
        XCTAssertTrue(title(app, name(number)).appears(), "it did not open", file: file, line: line)
        XCTAssertEqual(
            wait(app, "viewer.position", "which file it is", file: file, line: line).label, "\(number) of 100",
            file: file, line: line)
        swipe(app)
        XCTAssertTrue(title(app, name(number + 1)).appears(), "no next file", file: file, line: line)
        Patience.rest(1)
        swipe(app, forward: false)
        XCTAssertTrue(title(app, name(number)).appears(), "no way back", file: file, line: line)
        Patience.rest(1)
        swipe(app, forward: false)
        XCTAssertTrue(title(app, name(number - 1)).appears(), "no file before it", file: file, line: line)
        tap(app, "viewer.done", "Done", file: file, line: line)
        waitGone(element(app, "viewer.screen"), "the file", file: file, line: line)
    }

    /// The row's menu, and the folder with the file in sight and marked.
    private func showInFolder(
        _ app: XCUIApplication, _ row: XCUIElement, _ name: String, _ shot: String, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let offer = app.buttons["Show in Folder"].firstMatch
        for _ in 0..<3 where !offer.exists {
            tapStill(row, for: 1.0)
            if offer.appears(within: 8) { break }
        }
        XCTAssertFalse(element(app, "viewer.screen").exists, "the press opened the file too", file: file, line: line)
        attach(app, shot + "-menu")
        menuItem(app, "Show in Folder", file: file, line: line).tap()
        isInSight(app, name, file: file, line: line)
        attach(app, shot)
    }

    private func isInSight(_ app: XCUIApplication, _ name: String, file: StaticString = #filePath, line: UInt = #line) {
        let item = wait(app, "item.\(name)", "the file in its folder", file: file, line: line)
        waitHittable(item, "the file", file: file, line: line)
        waitFor(item, "isSelected == true", "the file is not marked", file: file, line: line)
        Patience.rest(1)
        // Whole, and clear of the bars.
        // A short pane has no path, only its title bar.
        let shown = element(app, "folder.path")
        let path = shown.exists ? shown.frame : app.navigationBars.firstMatch.frame
        XCTAssertGreaterThanOrEqual(item.frame.minY, path.maxY - 1, "it is under the bars", file: file, line: line)
        let foot = app.tabBars.firstMatch
        let low = foot.exists ? foot.frame.minY : app.windows.firstMatch.frame.maxY
        XCTAssertLessThanOrEqual(item.frame.maxY, low + 1, "it is under the tab bar", file: file, line: line)
    }

    func testFromRecentsTheNextFileAndTheFolder() {
        let app = start(["-FerryPlace", "recents"])
        let row = wait(app, "recents.item.Photo 080.png", "the file in Recents")
        tap(app, "recents.item.Photo 080.png", "the file in Recents")
        goesOn(app, from: 80)
        showInFolder(app, row, "Photo 080.png", "recents-folder")
        // The mark goes once something is opened.
        tapStill(element(app, "item.Photo 080.png"))
        XCTAssertTrue(title(app, "Photo 080.png").appears())
        tap(app, "viewer.done", "Done")
        waitFor(element(app, "item.Photo 080.png"), "isSelected == false", "it is still marked")
    }

    func testFromFavoritesTheNextFileAndTheFolder() {
        let app = start([])
        let row = reach(app, "home.favourite.Photo 060.png", "the favorite")
        tapStill(row)
        goesOn(app, from: 60)
        showInFolder(
            app, reach(app, "home.favourite.Photo 060.png", "the favorite"), "Photo 060.png", "favorites-folder")
    }

    /// As icons and as a tree, in a folder that is on screen already.
    func testInSightInEveryView() {
        for view in [["-FerryIcons", "YES"], ["-FerryShow", "tree"]] {
            let app = start(["-FerryBrowse", "1:Roll", "-FerryPlace", "recents"] + view)
            showInFolder(
                app, wait(app, "recents.item.Photo 080.png", "the file in Recents"), "Photo 080.png",
                "recents-folder-\(view[1])")
        }
    }

    /// A slideshow comes to the picture.
    func testASlideshowComesToTheFile() {
        let app = start(["-FerryBrowse", "1:Roll", "-FerryShow", "slideshow", "-FerryPlace", "recents"])
        let row = wait(app, "recents.item.Photo 080.png", "the file in Recents")
        tapStill(row, for: 1.0)
        menuItem(app, "Show in Folder").tap()
        waitFor(wait(app, "slideshow.position", "the place"), "label == '80 of 100'", "not at the picture")
    }

    /// A hit in the very folder that was searched: the search gives way.
    func testFromASearchInTheSameFolder() {
        let app = start(["-FerryBrowse", "1:Roll"])
        let field = app.searchFields.firstMatch
        for _ in 0..<3 where !field.exists {
            wait(app, "folder.list", "the files").swipeDown()
            _ = field.appears(within: 5)
        }
        tapStill(field)
        waitForKeyboard(app)
        field.typeText("Photo 057")
        let hit = wait(app, "search.hit.Photo 057.png", "a hit")
        waitHittable(hit, "the hit")
        tapStill(hit)
        goesOn(app, from: 57)
        showInFolder(app, element(app, "search.hit.Photo 057.png"), "Photo 057.png", "search-folder")
    }

    /// At the largest text, where a row takes half the screen.
    func testAtTheLargestText() {
        let app = start([
            "-FerryPlace", "recents", "-UIPreferredContentSizeCategoryName",
            "UICTContentSizeCategoryAccessibilityXXXL",
        ])
        showInFolder(
            app, wait(app, "recents.item.Photo 080.png", "the file in Recents"), "Photo 080.png",
            "recents-folder-large")
    }

    /// From one of two panes, into that one.
    func testInOneOfTwoPanes() {
        let app = start(["-FerryBrowse", "1:Notes", "-FerryPanes", "YES", "-FerryPlace", "recents"])
        showInFolder(
            app, wait(app, "recents.item.Photo 080.png", "the file in Recents"), "Photo 080.png", "recents-folder-panes"
        )
        XCTAssertTrue(element(app, "item.Ideas.txt").exists, "the other pane went along")
    }

    /// A file on a computer over SSH is in Recents like any other, and leads
    /// to its folder there.
    func testOverSSH() {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "ssh", "-FerryWelcome", "skip", "-FerryBrowse",
            "11:Drawings",
        ])
        tap(app, "item.Hull.pdf", "the file")
        tap(app, "viewer.done", "Done")
        go(app, to: "Recents")
        wait(app, "recents.item.Drawings", "the folder in Recents")
        showInFolder(app, wait(app, "recents.item.Hull.pdf", "the file in Recents"), "Hull.pdf", "recents-ssh")
    }
}

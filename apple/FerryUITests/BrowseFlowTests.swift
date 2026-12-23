import XCTest

/// Browse's main flows, end to end, over the stand-in core and its sample
/// files (`-FerryPreviewCore YES`): nothing here needs a server, a
/// sign-in, or files of anyone's.
@MainActor
final class BrowseFlowTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(_ arguments: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-FerryPreviewCore", "YES"] + arguments
        app.launch()
        return app
    }

    private func element(_ app: XCUIApplication, _ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    @discardableResult
    private func wait(
        _ app: XCUIApplication, _ identifier: String, _ what: String, timeout: TimeInterval = 15,
        file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        XCTAssertTrue(found.waitForExistence(timeout: timeout), "\(what) (\(identifier)) is missing", file: file, line: line)
        return found
    }

    private func waitGone(
        _ element: XCUIElement, _ what: String, timeout: TimeInterval = 15, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        XCTAssertTrue(element.waitForNonExistence(timeout: timeout), "\(what) is still there", file: file, line: line)
    }

    private func attach(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testBrowsingIntoFoldersAndBack() throws {
        let app = launch()
        wait(app, "home.location.On My iPhone", "the device's location").tap()
        wait(app, "folder.list", "the folder")
        wait(app, "item.Photos", "the Photos folder")
        // Hidden files are shown unless switched off (SPEC §17.4).
        XCTAssertTrue(element(app, "item..ferry-settings").exists, "the hidden file is not listed")

        element(app, "item.Projects").tap()
        wait(app, "item.ferry", "the folder inside").tap()
        wait(app, "item.Package.swift", "the files two folders down")
        attach(app, "Folder")

        // The path bar goes straight back up.
        wait(app, "path.0", "the path bar's first crumb").tap()
        wait(app, "item.Photos", "the location's root, by the path bar")
    }

    func testRenamingAFile() throws {
        let app = launch(["-FerryBrowse", "1:"])
        let row = wait(app, "item.Shopping.txt", "the file")
        row.press(forDuration: 1.0)
        let rename = app.buttons["Rename"].firstMatch
        XCTAssertTrue(rename.waitForExistence(timeout: 10), "the context menu has no Rename")
        rename.tap()

        // The sheet opens with the name selected up to its extension, so
        // typing replaces the name and keeps ".txt".
        let field = wait(app, "name.field", "the name field")
        XCTAssertEqual(field.value as? String, "Shopping.txt")
        field.typeText("Chandlery")
        XCTAssertEqual(field.value as? String, "Chandlery.txt")
        wait(app, "name.confirm", "the confirm button").tap()
        wait(app, "item.Chandlery.txt", "the renamed file")
        XCTAssertFalse(element(app, "item.Shopping.txt").exists, "the old name is still listed")
    }

    func testDeletingAFileAsksFirst() throws {
        let app = launch(["-FerryBrowse", "1:Notes"])
        let row = wait(app, "item.Ideas.txt", "the file")
        row.swipeLeft()
        let delete = app.buttons["Delete"].firstMatch
        XCTAssertTrue(delete.waitForExistence(timeout: 10), "the swipe has no Delete")
        delete.tap()
        // Nothing is deleted until the confirmation.
        let confirm = wait(app, "folder.delete.confirm", "the confirmation")
        XCTAssertTrue(row.exists)
        confirm.tap()
        waitGone(row, "the deleted file")
        XCTAssertTrue(element(app, "item.Packing list.md").exists, "another file went too")
    }

    func testSelectingAndCopyingToAnotherLocation() throws {
        let app = launch(["-FerryBrowse", "1:Photos"])
        wait(app, "item.Fog.png", "the photos")
        wait(app, "folder.menu", "the folder's menu").tap()
        wait(app, "folder.menu.select", "Select").tap()
        element(app, "item.Fog.png").tap()
        element(app, "item.Gulls.png").tap()
        wait(app, "folder.selection.copy", "Copy in the selection bar").tap()

        wait(app, "destination.picker", "the destination picker")
        wait(app, "destination.location.NAS", "the NAS in the picker").tap()
        wait(app, "destination.folder.Shared", "the Shared folder").tap()
        wait(app, "destination.choose", "the button that copies here").tap()
        waitGone(element(app, "destination.picker"), "the picker")

        // The job is in Transfers, finished, and the selection is over.
        wait(app, "browse.transfers", "the transfers indicator").tap()
        wait(app, "transfers.list", "the Transfers screen")
        wait(app, "transfers.finished.101", "the copy, finished")
        attach(app, "Copied")
    }

    func testOpeningAnImage() throws {
        let app = launch(["-FerryBrowse", "1:Photos"])
        wait(app, "item.Fog.png", "the photo").tap()
        wait(app, "viewer.screen", "the viewer")
        wait(app, "viewer.image", "the image viewer")
        attach(app, "Image")
        wait(app, "viewer.done", "Done").tap()
        waitGone(element(app, "viewer.screen"), "the viewer")
        wait(app, "item.Fog.png", "the folder, after the viewer closes")
    }

    func testOpeningATextFileAndEditingIt() throws {
        let app = launch(["-FerryBrowse", "1:"])
        wait(app, "item.Shopping.txt", "the text file").tap()
        wait(app, "viewer.text", "the text viewer")
        let text = wait(app, "editor.text", "the text")
        XCTAssertTrue((text.value as? String)?.contains("Brass polish") == true, "the file's text is not shown")

        wait(app, "editor.edit", "Edit").tap()
        text.tap()
        text.typeText("Lamp oil")
        let save = wait(app, "editor.save", "Save")
        XCTAssertTrue(save.isEnabled, "typing did not make the file saveable")
        save.tap()
        // Saved: the button goes quiet again, and Done closes without asking.
        let quiet = NSPredicate(format: "isEnabled == false")
        expectation(for: quiet, evaluatedWith: save)
        waitForExpectations(timeout: 10)
        attach(app, "Editor")
        wait(app, "viewer.done", "Done").tap()
        waitGone(element(app, "viewer.screen"), "the viewer")
    }

    func testTransfersShowsARunningJobAndItsHistory() throws {
        let app = launch(["-FerryBrowse", "1:", "-FerryTransfers", "YES"])
        wait(app, "transfers.list", "the Transfers screen")
        wait(app, "transfers.finished.11", "the finished copy")
        let failed = wait(app, "transfers.finished.12", "the job that failed")
        attach(app, "Transfers")
        failed.tap()
        wait(app, "transfer.failures", "the files that failed")
    }
}

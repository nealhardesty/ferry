import XCTest

/// Browse's main flows, end to end, over the stand-in core and its sample
/// files (`-FerryPreviewCore YES`): nothing here needs a server, a
/// sign-in, or files of anyone's.
final class BrowseFlowTests: FlowTestCase {
    private func preview(_ arguments: [String] = []) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES"] + arguments)
    }

    func testBrowsingIntoFoldersAndBack() throws {
        let app = preview()
        tap(app, "home.location.\(Self.deviceFolder)", "the device's location")
        wait(app, "item.Photos", "the Photos folder")
        // Hidden files are shown unless switched off (SPEC §17.4).
        XCTAssertTrue(element(app, "item..tidewatch").exists, "the hidden file is not listed")

        element(app, "item.Projects").tap()
        tap(app, "item.ferry", "the folder inside")
        wait(app, "item.Package.swift", "the files two folders down")
        attach(app, "Folder")

        // The path bar goes straight back up.
        tap(app, "path.0", "the path bar's first crumb")
        wait(app, "item.Photos", "the location's root, by the path bar")
    }

    func testRenamingAFile() throws {
        let app = preview(["-FerryBrowse", "1:"])
        // Brought to the middle first: at the foot of a tall screen the row
        // lies under the status strip, which takes the touch.
        let row = reach(app, "item.Shopping.txt", "the file")
        pressForMenu(app, row)
        button(app, "Rename").tap()

        // The sheet opens with the name selected up to its extension, so
        // typing replaces the name and keeps ".txt".
        let field = wait(app, "name.field", "the name field")
        waitFor(field, "value == 'Shopping.txt'", "the old name is not in the field")
        // The name is selected once the field is editing, which is when
        // the keyboard is up.
        waitForKeyboard(app)
        field.typeText("Chandlery")
        waitFor(field, "value == 'Chandlery.txt'", "typing did not replace the name and keep its extension")
        tap(app, "name.confirm", "the confirm button")
        wait(app, "item.Chandlery.txt", "the renamed file")
        XCTAssertFalse(element(app, "item.Shopping.txt").exists, "the old name is still listed")
    }

    func testDeletingAFileAsksFirst() throws {
        let app = preview(["-FerryBrowse", "1:Notes"])
        let row = wait(app, "item.Ideas.txt", "the file")
        row.swipeLeft()
        // The row's own Delete: the folder's keyboard shortcuts are buttons
        // too, outside the list.
        let swiped = app.collectionViews.buttons["Delete"].firstMatch
        waitHittable(swiped, "the swipe's Delete")
        tapStill(swiped)
        // Nothing is deleted until the confirmation, which names the file.
        let question = app.staticTexts["Delete “Ideas.txt”?"].firstMatch
        if !question.appears() {
            print(app.debugDescription)
            XCTFail("nothing asked before deleting")
        }
        XCTAssertTrue(row.exists)
        // The dialog's Delete is the newest button of that name.
        let buttons = app.buttons.matching(NSPredicate(format: "label == %@", "Delete"))
        let confirm = buttons.element(boundBy: buttons.count - 1)
        waitHittable(confirm, "the confirmation's Delete")
        tapStill(confirm)
        waitGone(row, "the deleted file")
        XCTAssertTrue(element(app, "item.Packing list.md").exists, "another file went too")
    }

    /// The question about a folder says how much is in it; Cancel keeps it.
    func testDeletingAFolderSaysWhatItHolds() {
        let app = preview(["-FerryBrowse", "1:"])
        let row = wait(app, "item.Notes", "the folder")
        row.swipeLeft()
        let swiped = app.collectionViews.buttons["Delete"].firstMatch
        waitHittable(swiped, "the swipe's Delete")
        tapStill(swiped)
        XCTAssertTrue(app.staticTexts["Delete “Notes”?"].firstMatch.appears(), "nothing asked before deleting")
        let holds = NSPredicate(format: "label MATCHES %@", "[0-9]+ files, .*(B|bytes)\\. This cannot be undone\\.")
        XCTAssertTrue(
            app.staticTexts.matching(holds).firstMatch.appears(), "it does not say how much is in it")
        attach(app, "delete-folder")
    }

    /// The line about a folder's sync opens that sync, in the same pane.
    func testTheLineAboutAFoldersSyncOpensIt() {
        let app = preview(["-FerryBrowse", "1:Notes"])
        let line = wait(app, "folder.syncmark", "the line about its sync")
        waitHittable(line, "the line")
        XCTAssertGreaterThanOrEqual(line.frame.height, 43.5, "too small for a finger")
        attach(app, "folder-sync-line")
        tapStill(line)
        wait(app, "syncdetail", "the sync")
        attach(app, "folder-sync-opened")
    }

    func testSelectingAndCopyingToAnotherLocation() throws {
        let app = preview(["-FerryBrowse", "1:Photos"])
        wait(app, "item.Fog.png", "the photos")
        tap(app, "folder.menu", "the folder's menu")
        button(app, "Select").tap()
        // Selecting: the bar of actions is up before rows are chosen.
        wait(app, "folder.selection.count", "the selection bar")
        element(app, "item.Fog.png").tap()
        element(app, "item.Gulls.png").tap()
        waitFor(
            element(app, "folder.selection.count"), "label CONTAINS '2'", "two rows were tapped and two are not chosen")
        tap(app, "folder.selection.copy", "Copy in the selection bar")

        wait(app, "destination.picker", "the destination picker")
        // The picker opens in the folder the pictures are in: one tap to the list.
        wait(app, "destination.choose", "Copy Here, for the folder the picker opened in")
        tap(app, "destination.locations", "Locations, in the picker")
        reach(app, "destination.location.NAS", "the NAS in the picker").tap()
        tap(app, "destination.folder.Shared", "the Shared folder")
        tap(app, "destination.choose", "the button that copies here")
        waitGone(element(app, "destination.picker"), "the picker")

        // The job is in Transfers, finished, and the selection is over.
        tap(app, "browse.transfers", "the transfers indicator")
        wait(app, "transfers.list", "the Transfers screen")
        wait(app, "transfers.finished.101", "the copy, finished")
        attach(app, "Copied")
    }

    func testOpeningAnImage() throws {
        let app = preview(["-FerryBrowse", "1:Photos"])
        tap(app, "item.Fog.png", "the photo")
        wait(app, "viewer.screen", "the viewer")
        wait(app, "viewer.image", "the image viewer")
        attach(app, "Image")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        wait(app, "item.Fog.png", "the folder, after the viewer closes")
    }

    func testOpeningATextFileAndEditingIt() throws {
        let app = preview(["-FerryBrowse", "1:"])
        // Brought to the middle first: at the foot of a tall screen the row
        // lies under the status strip, which takes the touch.
        reach(app, "item.Shopping.txt", "the text file").tap()
        wait(app, "viewer.text", "the text viewer")
        let text = element(app, "editor.text")
        XCTAssertTrue(text.appears(), "the text is missing")
        waitFor(text, "value CONTAINS 'Brass polish'", "the file's text is not shown")

        tap(app, "editor.edit", "Edit")
        typeInEditor(app, "Lamp oil")
        let save = wait(app, "editor.save", "Save")
        waitFor(save, "isEnabled == true", "typing did not make the file saveable")
        tapStill(save)
        // Saved: the button goes quiet again, and Done closes without asking.
        waitFor(save, "isEnabled == false", "the file was not saved")
        attach(app, "Editor")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
    }

    func testTransfersShowsARunningJobAndItsHistory() throws {
        let app = preview(["-FerryBrowse", "1:", "-FerryTransfers", "YES"])
        wait(app, "transfers.list", "the Transfers screen")
        wait(app, "transfers.finished.11", "the finished copy")
        let failed = wait(app, "transfers.finished.12", "the job that failed")
        attach(app, "Transfers")
        tapStill(failed)
        // The sheet opens at half height; the failures are further down.
        XCTAssertTrue(
            app.staticTexts["Status, Finished with problems"].appears())
        // The sheet opens half way: pulled up, it shows the files that failed.
        app.swipeUp()
        wait(app, "transfer.failure.0", "the first file that failed")
        wait(app, "transfer.failure.1", "the second file that failed")
    }

    /// The folder's menu opens at the first tap and stays, also when the
    /// listing arrives as it opens or when it is open: on a slow server the
    /// tap was lost, and an open menu closed (SPEC §27).
    func testTheFoldersMenuStaysWhenTheListingArrives() {
        let folders: [(String, [String])] = [
            ("list", ["-FerryBrowse", "1:"]), ("icons", ["-FerryBrowse", "1:", "-FerryIcons", "YES"]),
            ("tree", ["-FerryBrowse", "1:", "-FerryShow", "tree"]),
            ("empty", ["-FerryBrowse", "1:Notes/Empty"]),
        ]
        var lost: [String] = []
        for (name, arguments) in folders {
            for (when, after) in [("early", "0.02"), ("late", "0.8")] {
                let app = launch(
                    ["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryListAfterTouch", after] + arguments)
                let menu = wait(app, "folder.menu", "the folder's menu")
                waitHittable(menu, "the folder's menu")
                XCTAssertTrue(element(app, "list.loading").exists, "the listing came before the tap, \(name)")
                menu.tap()
                waitGone(element(app, "list.loading"), "Loading, \(name)")
                Patience.rest(1)
                attach(app, "menu-\(name)-\(when)")
                if !app.buttons["Select"].firstMatch.exists { lost.append("\(name), \(when)") }
                // The search field is where it was, on an iPhone.
                if UIDevice.current.userInterfaceIdiom == .phone {
                    XCTAssertTrue(app.searchFields.firstMatch.exists, "the search field went away, \(name)")
                }
            }
        }
        XCTAssertEqual(lost, [], "the menu closed, or never opened")
    }
}

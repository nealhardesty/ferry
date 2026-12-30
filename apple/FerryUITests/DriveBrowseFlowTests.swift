import XCTest

/// A Google Drive in Browse, over the stand-in core.
final class DriveBrowseFlowTests: FlowTestCase {
    /// Drive keeps what is deleted: the question says so, and does not say
    /// that it cannot be undone.
    func testDeletingOnDriveSaysItGoesToDrivesTrash() throws {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "drive", "-FerryBrowse", "10:",
        ])
        let row = reach(app, "item.Berths.pdf", "the file on Drive")
        row.swipeLeft()
        let swiped = app.collectionViews.buttons["Delete"].firstMatch
        waitHittable(swiped, "the swipe's Delete")
        swiped.tap()
        let words = app.staticTexts["It goes to Google Drive's trash, which Google empties after 30 days."].firstMatch
        XCTAssertTrue(words.appears(), "the question does not say where the file goes")
        XCTAssertFalse(app.staticTexts["This cannot be undone."].exists)
        attach(app, "drive-delete")
        let buttons = app.buttons.matching(NSPredicate(format: "label == %@", "Delete"))
        let confirm = buttons.element(boundBy: buttons.count - 1)
        waitHittable(confirm, "the confirmation's Delete")
        confirm.tap()
        waitGone(row, "the deleted file")
        reach(app, "item.Moorings.pdf", "the file beside it, which stays")
        reach(app, "item.Harbour plan", "the Google document")
    }

    /// A Google document is offered what works on it and nothing else, and
    /// a selection says how many it leaves out.
    func testAGoogleDocumentIsOfferedOnlyWhatWorks() throws {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "drive", "-FerryBrowse", "10:",
        ])
        reach(app, "item.Harbour plan", "the Google document")
        press(app, "item.Harbour plan", "the Google document", for: 1.2)
        XCTAssertTrue(app.buttons["Open in Browser"].firstMatch.appears(), "no Open in Browser")
        for offered in ["Rename", "Get Info", "Add to Favorites", "Delete"] {
            XCTAssertTrue(app.buttons[offered].firstMatch.exists, "\(offered) is not offered")
        }
        for absent in ["Copy", "Move", "Share…", "Duplicate", "Compress"] {
            XCTAssertFalse(app.buttons[absent].firstMatch.exists, "\(absent) is offered")
        }
        attach(app, "drive-document-menu")

        button(app, "Select").tap()
        // The document alone: nothing to copy or move. With a file: the file.
        let copy = wait(app, "folder.selection.copy", "Copy")
        XCTAssertFalse(copy.isEnabled, "Copy is offered with only a document chosen")
        let note = app.staticTexts["1 can't be copied"].firstMatch
        XCTAssertTrue(note.appears(), "nothing says what is left out")
        reach(app, "item.Berths.pdf", "the file on Drive").tap()
        waitFor(copy, "isEnabled == true", "Copy is off although a file is chosen")
        XCTAssertTrue(note.exists)
        attach(app, "drive-selection")
    }
}

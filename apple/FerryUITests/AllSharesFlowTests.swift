import XCTest

/// An SMB connection to all of a server's shares (SPEC §8.11), over the
/// stand-in core: "Office" lists its shares, "Workshop" will not.
final class AllSharesFlowTests: FlowTestCase {
    private func preview(_ arguments: [String] = []) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryPreviewScenario", "all-shares"] + arguments)
    }

    /// Whether a menu that is up offers this. Not whether a button of the
    /// name exists: the folder's keyboard shortcuts are buttons too, and
    /// none of them can be tapped.
    private func isOffered(_ app: XCUIApplication, _ label: String) -> Bool {
        app.buttons.matching(NSPredicate(format: "label == %@", label)).allElementsBoundByIndex
            .contains { $0.isHittable }
    }

    func testSharesAreOpenedAndNothingIsChangedAmongThem() {
        let app = preview(["-FerryBrowse", "8:"])
        let share = wait(app, "item.home", "a share")
        wait(app, "item.media", "another share")
        attach(app, "Shares")

        tap(app, "folder.menu", "the folder's menu")
        XCTAssertTrue(app.buttons["Select"].firstMatch.appears())
        attach(app, "Shares menu")
        for name in ["New Folder", "New File", "Add from Files…", "Paste"] {
            XCTAssertFalse(isOffered(app, name), "\(name) is offered among the shares")
        }
        // Closed by choosing: the same menu starts selecting.
        button(app, "Select").tap()
        tapStill(share)
        wait(app, "folder.selection.shares", "what can be done with a share")
        attach(app, "Shares selected")
        XCTAssertFalse(element(app, "folder.selection.move").isEnabled)
        XCTAssertFalse(element(app, "folder.selection.delete").isEnabled)
        button(app, "Done").tap()

        pressForMenu(app, share)
        attach(app, "Share menu")
        for name in ["Rename", "Move", "Delete", "Compress", "Duplicate"] {
            XCTAssertFalse(isOffered(app, name), "\(name) is offered for a share")
        }
        button(app, "Get Info").tap()
        wait(app, "info.share.available", "the share's own space")
        attach(app, "Share info")
        button(app, "Done").tap()

        // Inside a share: a folder like any other.
        tap(app, "item.home", "the share")
        wait(app, "item.Timetable.pdf", "a file in the share")
        tap(app, "folder.menu", "the folder's menu")
        _ = menuItem(app, "New Folder")
        attach(app, "Inside a share")
    }

    func testASyncsFolderIsChosenInsideAShare() {
        let app = preview(["-FerrySyncs", "new"])
        reach(app, "newsync.hub.place.Office", "the server").tap()
        // Not "all of it": the shares, to open one.
        wait(app, "syncpicker.folder.media", "a share")
        wait(app, "shares.open-one", "why nothing can be chosen here")
        XCTAssertFalse(element(app, "syncpicker.choose").isEnabled, "the server's list of shares can be chosen")
        XCTAssertFalse(element(app, "syncpicker.newfolder").exists, "a folder can be made among the shares")
        attach(app, "Sync picker, shares")
        tap(app, "syncpicker.folder.media", "a share")
        wait(app, "syncpicker.folder.Photos", "a folder in the share")
        attach(app, "Sync picker, in a share")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        // Above the places, and the list is where the choice was made.
        wait(app, "newsync.target.place.Archive", "the places to sync with")
        for _ in 0..<4 where !element(app, "newsync.hub.chosen").exists { app.swipeDown() }
        chosen(app, "media")
    }

    func testAFileIsCopiedIntoAShareAndNotBesideThem() {
        let app = preview(["-FerryBrowse", "1:Notes"])
        let row = wait(app, "item.Ideas.txt", "the file")
        pressForMenu(app, row)
        menuItem(app, "Copy").tap()
        tap(app, "destination.locations", "Locations, in the picker")
        reach(app, "destination.location.Office", "the server").tap()
        wait(app, "destination.folder.home", "a share")
        wait(app, "shares.open-one", "why nothing can be chosen here")
        XCTAssertFalse(element(app, "destination.choose").isEnabled, "a file can be put beside the shares")
        attach(app, "Copy to, shares")
        tap(app, "destination.folder.home", "a share")
        waitFor(element(app, "destination.choose"), "isEnabled == true", "a share cannot be chosen")
    }

    func testAServerThatWillNotListItsSharesOffersOneShare() {
        let app = preview(["-FerryBrowse", "9:"])
        let choose = button(app, "Choose One Share")
        attach(app, "Shares not listed")
        // The strip of the sample sync goes when that has ended, and the
        // buttons move down with the middle of the folder. On a slow
        // machine that was between looking and tapping, and the finger met
        // Try Again (2026-12-30).
        for strip in ["strip", "strip.ended"] { waitGone(element(app, strip), "the sync's strip") }
        tapStill(choose)
        let share = reach(app, "connection.smb.share", "the share's name")
        attach(app, "One share, in the form")
        tapStill(share)
        share.typeText("parts")
        let save = wait(app, "connection.form.save", "Save")
        waitFor(save, "isEnabled == true", "a named share cannot be saved")
        tapStill(save)
        wait(app, "item.Drawings", "the share's own files")
    }

    func testTheFormOffersAllSharesAndOneShare() {
        let app = preview(["-FerrySheet", "add-connection"])
        // Below the fold on an iPhone: this device and Git come first.
        reach(app, "connection.kind.smb", "SMB").tap()
        type(app, "connection.smb.host", "nas.local", "the address")
        type(app, "connection.smb.user", "sam", "the user name")
        type(app, "connection.smb.password", "right-password", "the password")
        reach(app, "connection.form.test", "Test Connection").tap()
        _ = reach(app, "connection.report.ok", "the passed test")
        attach(app, "Form, all shares")
        reach(app, "connection.smb.shares", "All Shares or One Share").tap()
        button(app, "One Share").tap()
        _ = reach(app, "connection.smb.share.home", "a share the test found")
        attach(app, "Form, one share")
        XCTAssertTrue(wait(app, "connection.form.save", "Add").exists)
    }
}

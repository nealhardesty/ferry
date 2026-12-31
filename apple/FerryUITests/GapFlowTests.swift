import XCTest

/// What phase 2 added late, end to end in the app, over the stand-in core
/// (`-FerryPreviewCore YES`): the editor's draft, servers offered first,
/// iCloud's folder, and the viewers for HTML, SVG and GIF.
final class GapFlowTests: FlowTestCase {
    private func preview(_ arguments: [String] = []) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES"] + arguments)
    }

    /// Typing that was never saved is there after the app is killed: Ferry
    /// says so when it opens, the editor offers the text, and saving ends it.
    func testUnsavedTypingSurvivesTheAppBeingKilled() throws {
        let arguments = ["-FerryBrowse", "1:", "-FerryDrafts", "YES"]
        var app = preview(arguments)
        // A draft an earlier, failed run of this test left: out of the way.
        let stale = app.alerts.buttons["Discard"]
        if stale.appears(within: 3) { tapStill(stale) }

        reach(app, "item.Shopping.txt", "the text file").tap()
        wait(app, "viewer.text", "the text viewer")
        let text = element(app, "editor.text")
        waitFor(text, "value CONTAINS 'Brass polish'", "the file's text is not shown")
        tap(app, "editor.edit", "Edit")
        typeInEditor(app, "Lamp oil")
        // Long enough for the pause after which a draft is written.
        Thread.sleep(forTimeInterval: 2.5)
        app.terminate()

        app = preview(arguments)
        let open = app.alerts.buttons["Open"]
        XCTAssertTrue(open.appears(), "Ferry did not say that text was kept")
        attach(app, "draft-offered-at-launch")
        tapStill(open)
        wait(app, "viewer.text", "the text viewer")
        wait(app, "editor.draft", "the offer to put the text back")
        let kept = element(app, "editor.text")
        waitFor(kept, "NOT (value CONTAINS 'Lamp oil')", "the text was put back unasked")
        attach(app, "draft-offered-in-editor")
        let restore = app.buttons["Restore"]
        XCTAssertTrue(restore.appears(), "there is no Restore")
        tapStill(restore)
        waitFor(kept, "value CONTAINS 'Lamp oil'", "the kept text did not come back")
        let save = wait(app, "editor.save", "Save")
        waitFor(save, "isEnabled == true", "restored text is not saveable")
        tapStill(save)
        waitFor(save, "isEnabled == false", "the file was not saved")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        app.terminate()

        // Saved: nothing is offered the next time.
        app = preview(arguments)
        wait(app, "item.Shopping.txt", "the folder")
        XCTAssertFalse(app.alerts.buttons["Open"].appears(within: 3), "a saved file still had a draft")
    }

    /// Add Location looks for servers only when asked, lists what it finds
    /// above everything else, and a found server fills in the form.
    func testAServerFoundOnTheNetworkFillsInTheForm() throws {
        let app = preview(["-FerrySheet", "add-connection"])
        tap(app, "connection.add.discover", "Look for Servers")
        tap(app, "connection.add.found.Attic NAS", "the server that was found")
        let host = wait(app, "connection.smb.host", "the SMB form's address")
        waitFor(host, "value CONTAINS 'Attic-NAS.local'", "the found server's address is not in the form")
        attach(app, "server-found-fills-form")
    }

    /// Ferry's folder in iCloud Drive is one tap in Add Location, and what
    /// is in it can be browsed.
    func testFerrysICloudFolderIsAddedInOneTap() throws {
        let app = preview(["-FerrySheet", "add-connection", "-FerryICloud", "pretend"])
        tap(app, "connection.kind.icloud", "iCloud Drive")
        waitGone(element(app, "connection.kind.icloud"), "Add Location")
        attach(app, "icloud-added")
    }

    /// An HTML file is rendered with scripts and the internet off, each
    /// behind its own switch; an SVG is drawn; a GIF can be paused.
    func testHTMLAndSVGAndGIFOpenInTheirViewers() throws {
        let app = preview(["-FerryBrowse", "1:Projects/site"])
        tap(app, "item.index.html", "the page")
        wait(app, "viewer.html.preview", "the rendered page")
        let scripts = wait(app, "viewer.html.scripts", "the switch for scripts")
        let remote = wait(app, "viewer.html.remote", "the switch for the internet")
        XCTAssertEqual(scripts.value as? String, "0", "scripts are on before anyone allowed them")
        XCTAssertEqual(remote.value as? String, "0", "the internet is allowed before anyone allowed it")
        attach(app, "html-sandboxed")
        // A script can send past every rule, so it never runs with the internet off.
        turnOn(scripts, "scripts")
        waitFor(remote, "value == '1'", "scripts did not bring the internet with them")
        attach(app, "html-scripts")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")

        tap(app, "item.logo.svg", "the drawing")
        wait(app, "viewer.svg.preview", "the drawn SVG")
        XCTAssertEqual(
            app.buttons.matching(identifier: "editor.edit").count, 1, "the editor's buttons are there more than once")
        attach(app, "svg")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")

        tap(app, "item.wake.gif", "the animation")
        wait(app, "viewer.gif.play", "the pause button")
        wait(app, "viewer.position", "which file of how many this is")
        attach(app, "gif")
        tap(app, "viewer.gif.play", "Pause")
        // The tap arrived: the button now offers the opposite.
        waitFor(element(app, "viewer.gif.play"), "label == 'Play'", "Pause did not pause the animation")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
    }

    /// The app opens in the folder it was left in.
    func testTheAppOpensWhereItWasLeft() throws {
        let arguments = ["-FerryRestore", "YES"]
        var app = preview(arguments)
        goToBrowseHome(app)
        tap(app, "home.location.\(Self.deviceFolder)", "the device's location")
        tap(app, "item.Photos", "the Photos folder")
        wait(app, "item.Fog.png", "the photos")
        // Remembering is a write to the defaults; the system takes a moment.
        Thread.sleep(forTimeInterval: 1)
        app.terminate()

        app = preview(arguments)
        wait(app, "item.Fog.png", "the folder the app was left in")
        attach(app, "restored-folder")
        // Left tidy for the next run of this test.
        goToBrowseHome(app)
        Thread.sleep(forTimeInterval: 1)
        app.terminate()
    }

    /// A sync's trash is in the sample folder and is not listed.
    func testFerrysOwnFilesAreNotListed() throws {
        let app = preview(["-FerryBrowse", "1:Music"])
        wait(app, "item.Harbour bell.wav", "the folder")
        XCTAssertFalse(element(app, "item..sync-trash").exists, "the sync's trash is listed")
        wait(app, "folder.free", "how much room is left")
    }
}

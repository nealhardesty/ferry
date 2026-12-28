import XCTest

/// What the core's later calls changed on screen (docs/handoff/core-seams.md):
/// damaged files, placeholder folders, a vault that skips what it cannot
/// read, the licence notices, the diagnostic report, and iCloud Drive.
///
/// All over the stand-in core (`-FerryPreviewCore YES`) but the last, which
/// runs the **real core** over a pretend iCloud (`-FerryICloud pretend`):
/// the same calls a device makes, with a folder playing iCloud's part.
/// Nothing here has an iCloud account behind it.
final class SeamsFlowTests: FlowTestCase {
    private func preview(_ arguments: [String] = []) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip"] + arguments)
    }

    /// A damaged file says what it is when tapped, and once selected only
    /// what does not read it is offered: Delete stays, Copy and Move go.
    func testADamagedFileIsOfferedOnlyWhatDoesNotReadIt() throws {
        let app = preview(["-FerryPreviewExtras", "YES", "-FerryBrowse", "7:"])
        let torn = reach(app, "item.Torn ticket.pdf", "the damaged file")
        waitFor(torn, "label CONTAINS 'Damaged'", "the row does not say the file is damaged")
        torn.tap()
        wait(app, "info.damaged", "what tapping a damaged file says")
        attach(app, "damaged-info")
        XCTAssertFalse(element(app, "viewer.screen").exists, "a damaged file was opened")
        tap(app, "info.done", "Done")
        waitGone(element(app, "info.damaged"), "the info sheet")

        tap(app, "folder.menu", "the folder's menu")
        button(app, "Select").tap()
        wait(app, "folder.selection.count", "the selection bar")
        reach(app, "item.Torn ticket.pdf", "the damaged file").tap()
        let copy = wait(app, "folder.selection.copy", "Copy")
        let move = wait(app, "folder.selection.move", "Move")
        let delete = wait(app, "folder.selection.delete", "Delete")
        waitFor(element(app, "folder.selection.count"), "label BEGINSWITH '1'", "the file was not selected")
        XCTAssertFalse(copy.isEnabled, "Copy is offered for a damaged file")
        XCTAssertFalse(move.isEnabled, "Move is offered for a damaged file")
        XCTAssertTrue(delete.isEnabled, "a damaged file cannot be deleted")
        wait(app, "folder.selection.damaged", "why Copy and Move are off")
        attach(app, "damaged-selected")

        // One damaged file among sound ones is enough to switch them off;
        // without it they come back.
        reach(app, "item.Itinerary.md", "a sound file").tap()
        waitFor(element(app, "folder.selection.count"), "label BEGINSWITH '2'", "the second file was not selected")
        XCTAssertFalse(copy.isEnabled, "Copy is offered with a damaged file among the chosen")
        reach(app, "item.Torn ticket.pdf", "the damaged file").tap()
        waitFor(copy, "isEnabled == true", "Copy did not come back for the sound file")
        waitGone(element(app, "folder.selection.damaged"), "the note about damage")
    }

    /// A folder that Don't Sync This left as a placeholder opens the folder
    /// it stands for, where it is kept.
    func testAPlaceholderFolderOpensWhereItIsKept() throws {
        let app = preview(["-FerryPreviewExtras", "YES", "-FerryBrowse", "1:"])
        let row = reach(app, "item.Old films", "the placeholder folder")
        waitFor(row, "label CONTAINS 'Not on this device'", "the row does not say it is a placeholder")
        row.tap()
        // The films are on the NAS; the placeholder itself is empty.
        reach(app, "item.Trailer.mov", "a file of the folder it stands for")
        wait(app, "item.Harbour Lights.mkv", "another of them")
        attach(app, "placeholder-folder-opened")
    }

    /// With a vault open skipping unreadable entries, a conflict cannot be
    /// settled and the trash cannot be emptied; each says why, and putting
    /// a file back still works.
    func testNothingIsRemovedForGoodThroughAVaultThatSkips() throws {
        var app = preview(["-FerryPreviewSkipping", "YES", "-FerrySyncs", "conflicts"])
        wait(app, "conflicts", "Conflicts")
        reach(app, "skipping.notice", "why nothing can be settled")
        attach(app, "skipping-conflicts")
        let keepBoth = reach(app, "conflicts.keepboth", "Keep Both")
        XCTAssertFalse(keepBoth.isEnabled, "a conflict can be settled through a vault that skips")
        XCTAssertFalse(element(app, "conflicts.keephub").isEnabled)
        app.terminate()

        app = preview(["-FerryPreviewSkipping", "YES", "-FerrySyncs", "trash:5"])
        wait(app, "trash", "the trash")
        wait(app, "skipping.notice", "why the trash cannot be emptied")
        let empty = wait(app, "trash.emptyall", "Empty")
        XCTAssertFalse(empty.isEnabled, "the trash can be emptied through a vault that skips")
        let putBack = app.buttons.matching(identifier: "trash.restore").firstMatch
        XCTAssertTrue(putBack.waitForExistence(timeout: FlowTestCase.patience), "nothing is in the trash")
        XCTAssertTrue(putBack.isEnabled, "putting a file back removes nothing, and should still work")
        attach(app, "skipping-trash")
        app.terminate()

        // The same screens without it, so the test is of the difference.
        app = preview(["-FerrySyncs", "trash:5"])
        wait(app, "trash", "the trash")
        waitFor(wait(app, "trash.emptyall", "Empty"), "isEnabled == true", "Empty is off for an ordinary sync")
        XCTAssertFalse(element(app, "skipping.notice").exists)
    }

    /// Settings › About › Acknowledgements lists the core's Rust crates,
    /// each with its licence's text, and says where an MPL crate's source is.
    func testTheLicencesOfTheCoreAreInTheApp() throws {
        let app = preview(["-FerryOpen", "about"])
        reach(app, "about.acknowledgements", "Acknowledgements").tap()
        wait(app, "about.acknowledgements.list", "the list of notices")
        XCTAssertFalse(
            element(app, "about.acknowledgements.missing").exists, "this build has no notices of the core's crates")
        wait(app, "about.acknowledgements.editor", "the editor's notices")
        attach(app, "acknowledgements")

        let search = app.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: FlowTestCase.patience), "the list cannot be searched")
        search.tap()
        waitForKeyboard(app)
        search.typeText("tokio")
        tap(app, "about.acknowledgements.crate.tokio", "tokio")
        wait(app, "about.acknowledgements.crate", "the crate's notice")
        let text = reach(app, "about.acknowledgements.licence", "the licence's text")
        waitFor(text, "label CONTAINS 'Permission is hereby granted'", "tokio's notice is not the MIT licence")
        attach(app, "acknowledgements-tokio")
        app.navigationBars.buttons.firstMatch.tap()

        // The search is still there, holding what was typed.
        let again = app.searchFields.firstMatch
        XCTAssertTrue(again.waitForExistence(timeout: FlowTestCase.patience))
        again.tap()
        waitForKeyboard(app)
        let typed = (again.value as? String) ?? ""
        again.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: typed.count) + "uniffi_core")
        tap(app, "about.acknowledgements.crate.uniffi_core", "a crate under the MPL")
        wait(app, "about.acknowledgements.source", "where the crate's source is")
        attach(app, "acknowledgements-mpl")
    }

    /// Diagnostics offers a report that can be read in full before it is
    /// shared, and no longer offers a log that does not exist.
    func testTheDiagnosticReportIsReadBeforeItIsShared() throws {
        let app = preview(["-FerryOpen", "diagnostics"])
        reach(app, "diagnostics.report", "Diagnostic Report").tap()
        let text = wait(app, "diagnostics.report.text", "the report")
        waitFor(text, "label CONTAINS 'Ferry diagnostic report'", "the report is not shown")
        waitFor(text, "label CONTAINS 'Locations ('", "the report does not count the locations")
        let said = text.label
        for name in ["Nextcloud", "Attic", "Papers", "cloud.example"] {
            XCTAssertFalse(said.contains(name), "the report names \(name)")
        }
        wait(app, "diagnostics.report.share", "Share")
        attach(app, "diagnostic-report")
        app.navigationBars.buttons.firstMatch.tap()
        reach(app, "diagnostics.export-config", "Export the Configuration")
        XCTAssertFalse(element(app, "diagnostics.export-log").exists, "a log that cannot be exported is offered")
        XCTAssertFalse(element(app, "diagnostics.log-detail").exists)
    }

    /// The real core over a pretend iCloud: a file that is not downloaded
    /// is listed as the file it is, opens by being fetched, is downloaded
    /// and given back by hand; a file iCloud does not have yet cannot be
    /// given up; a version iCloud held back appears as a conflict copy.
    func testFilesInICloudAreListedFetchedAndGivenBack() throws {
        let app = launch([
            "-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerryICloud", "pretend", "-FerryICloudSeed", "YES",
            "-FerrySheet", "add-connection",
        ])
        tap(app, "connection.kind.icloud", "iCloud Drive")
        waitGone(element(app, "connection.kind.icloud"), "Add Location")
        goToBrowseHome(app)
        reach(app, "home.location.Ferry in iCloud Drive", "Ferry's folder in iCloud Drive").tap()

        // Listed by its own name, never the stand-in's, and marked.
        let minutes = wait(app, "item.Minutes.txt", "the file that is in iCloud only")
        waitFor(minutes, "label CONTAINS 'In iCloud, not downloaded'", "the row does not say where the file is")
        XCTAssertFalse(element(app, "item..Minutes.txt.icloud").exists, "the stand-in on disk is listed")
        let notes = wait(app, "item.Notes.txt", "the file that is here")
        XCTAssertFalse(notes.label.contains("iCloud"), "a file that is here and uploaded has nothing to say")
        let draft = wait(app, "item.Draft.txt", "the file iCloud does not have yet")
        waitFor(draft, "label CONTAINS 'Not uploaded to iCloud yet'", "the row does not say it is not uploaded")
        // The version iCloud held back is a file beside the original.
        let copy = app.descendants(matching: .any).matching(
            NSPredicate(format: "identifier BEGINSWITH 'item.Plan (conflict, Laptop'")
        ).firstMatch
        XCTAssertTrue(copy.waitForExistence(timeout: FlowTestCase.patience), "the held-back version was not kept")
        wait(app, "item.Plan.txt", "the original, still there")
        attach(app, "icloud-folder")

        // Download Now, by hand.
        pressForMenu(app, minutes)
        menuItem(app, "Download Now").tap()
        waitFor(minutes, "NOT (label CONTAINS 'iCloud')", "the file did not arrive")
        attach(app, "icloud-downloaded")

        // Remove Download gives it back; the row stays.
        pressForMenu(app, minutes)
        menuItem(app, "Remove Download").tap()
        waitFor(minutes, "label CONTAINS 'In iCloud, not downloaded'", "the download was not removed")

        // Not offered for the only copy of a file.
        pressForMenu(app, draft)
        let info = menuItem(app, "Get Info")
        XCTAssertFalse(app.buttons["Remove Download"].exists, "Remove Download is offered for the only copy")
        XCTAssertFalse(app.buttons["Download Now"].exists)
        info.tap()
        let where_ = wait(app, "info.cloud", "where iCloud has the file")
        waitFor(where_, "label CONTAINS 'Not uploaded'", "Get Info does not say it is not uploaded")
        tap(app, "info.done", "Done")
        waitGone(element(app, "info.cloud"), "the info sheet")

        // Tapping a file that is in iCloud is asking for it: it opens.
        minutes.tap()
        wait(app, "viewer.screen", "the viewer")
        let text = wait(app, "editor.text", "the file's text")
        waitFor(text, "value CONTAINS 'Kept in iCloud until asked for.'", "the file's content did not come")
        attach(app, "icloud-opened")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the viewer")
        waitFor(minutes, "NOT (label CONTAINS 'iCloud')", "the row does not show that the file is here now")
    }
}

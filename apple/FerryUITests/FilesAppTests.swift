import XCTest

/// Where a sync's files are, as the rest of the phone sees them (SPEC
/// §19.6): a folder that is in Ferry's own storage shows in the Files app
/// under On My iPhone › Ferry, and other apps reach it there.
///
/// Over the real core, with real files, and then in the Files app itself.
final class FilesAppTests: FlowTestCase {
    private let files = XCUIApplication(bundleIdentifier: "com.apple.DocumentsApp")

    override func tearDown() {
        files.terminate()
        super.tearDown()
    }

    /// Something in the Files app by the start of its name: Files hides
    /// extensions and adds dates and sizes to a row's label.
    private func row(_ name: String) -> XCUIElement {
        // Inside the list only: the status bar's way back to Ferry is a
        // button called "Ferry" too.
        files.collectionViews.descendants(matching: .any)
            .matching(
                NSPredicate(
                    format: "(elementType == 75 OR elementType == 9 OR elementType == 48) AND label BEGINSWITH %@", name
                )
            )
            .firstMatch
    }

    /// Opens something in Files, by name, waiting for it first.
    private func open(_ name: String, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        let target = row(name)
        XCTAssertTrue(
            target.waitForExistence(timeout: FlowTestCase.patience),
            "the Files app does not show \(what) (\(name))", file: file, line: line)
        attach(files, "files-before-\(name)")
        target.tap()
        // A tap that lands while Files is still settling does nothing:
        // the row is still there, and is tapped once more.
        let settled = NSPredicate(format: "exists == false OR hittable == false")
        if XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: settled, object: target)], timeout: 3)
            != .completed, target.exists, target.isHittable
        {
            target.tap()
        }
    }

    func testAFolderSyncedIntoFerrysOwnStorageIsInTheFilesApp() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .phone,
            "SKIPPED: the Files app is driven as it is laid out on an iPhone. Run with the default device.")
        // Two real folders in Ferry's Documents, fifteen files in the
        // first; a sync carries them to the second.
        let app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerrySyncs", "new"])
        tap(app, "newsync.hub.place.UI Test From", "the seeded folder")
        reach(app, "newsync.target.place.UI Test To", "the other seeded folder").tap()
        tap(app, "newsync.start", "Start Syncing")
        wait(app, "syncdetail.lastrun", "the run's result", timeout: 120)
        // The sync's own screen says where the folder is.
        let place = reach(app, "syncdetail.where.UI Test To", "where the second folder is, in words")
        XCTAssertTrue(
            place.label.contains("Files app"), "the place does not say it is in the Files app: \(place.label)")
        attach(app, "ferry-sync-ran")

        // The Files app, from its top: Browse, On My iPhone, Ferry.
        files.launch()
        let browse = files.tabBars.buttons["Browse"].firstMatch
        XCTAssertTrue(browse.waitForExistence(timeout: FlowTestCase.patience), "the Files app has no Browse tab")
        browse.tap()
        // A second tap goes back to the top of Browse from wherever it was.
        if !row("On My iPhone").waitForExistence(timeout: 5) { browse.tap() }
        open("On My iPhone", "On My iPhone")
        open("Ferry", "Ferry's folder under On My iPhone")
        // The location "UI Test To" is the folder ferry-ui-sync/To on disk.
        open("ferry-ui-sync", "the folder that holds the test's two folders")
        open("To", "the folder the sync wrote to")
        XCTAssertTrue(
            row("Readme").waitForExistence(timeout: FlowTestCase.patience),
            "the file the sync copied is not in the Files app")
        XCTAssertTrue(row("Letters").exists, "the folder the sync copied is not in the Files app")
        attach(files, "files-synced-folder")
    }
}

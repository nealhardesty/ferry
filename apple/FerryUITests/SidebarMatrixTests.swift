import XCTest

/// SPEC §16.1: every row of the iPad's sidebar replaces whatever the rest
/// of the window shows, from every kind of screen, without Back. Found
/// broken by the owner in 0.5.0 (306): with a sync's screen showing, a
/// location's row changed nothing until Back was pressed.
final class SidebarMatrixTests: FlowTestCase {
    /// One step of the walk: a row of the sidebar, or a push inside what
    /// is shown, so that the next row is tapped from deeper down.
    private enum Step: String {
        case location = "a location's row"
        case favourite = "a favorite's row"
        case recents = "Recents' row"
        case syncs = "Syncs' row"
        case sync = "a sync's row"
        case otherSync = "another sync's row"
        case intoHistory = "into the sync's history"
        case intoFolder = "into a folder of the location"
    }

    /// Every row from every kind of screen, as one walk: what a step
    /// leaves showing is what the next is tapped from. From a sync's
    /// screen, its history, a folder deep down, Recents and the list of
    /// syncs: a location, a favorite, Recents, Syncs, the same sync (to
    /// its top) and another sync.
    private static let walk: [Step] = [
        // The owner's case first: a sync's screen, then a location.
        .sync, .location,
        .intoFolder, .recents, .otherSync, .intoHistory, .location,
        .intoFolder, .sync, .intoHistory, .recents, .syncs, .sync,
        .intoHistory, .sync, .intoHistory, .syncs, .location,
        .intoFolder, .location, .intoFolder, .otherSync, .recents, .location,
        .sync, .otherSync, .favourite, .sync, .intoHistory, .favourite,
        .recents, .favourite, .syncs, .favourite, .recents, .sync,
    ]

    func testEveryRowOfTheSidebarReplacesWhatIsShown() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .pad,
            "SKIPPED: the sidebar is an iPad matter. Run with DEVICE=\"iPad Pro 11-inch (M5)\".")
        defer { XCUIDevice.shared.orientation = .portrait }
        for (orientation, name) in [(UIDeviceOrientation.landscapeLeft, "landscape"), (.portrait, "portrait")] {
            XCUIDevice.shared.orientation = orientation
            // The sample's running sync lasts the whole walk: rows are
            // tapped while a sync runs, as the owner did.
            let app = launch([
                "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerrySidebar", "open",
                "-FerryPreviewPace", "20000",
            ])
            wait(app, "item.Photos", "a folder, to begin with, \(name)")
            var before = "a location"
            for (number, step) in Self.walk.enumerated() {
                take(app, step, "step \(number + 1), \(step.rawValue) from \(before), \(name)")
                before = step.rawValue
            }
            attach(app, "sidebar-walk-\(name)")
            app.terminate()
        }
    }

    /// The Favorites heading stays when the last favorite is removed, and
    /// says how to add one; one added from the folder beside it shows at
    /// once, with the sidebar on screen the whole time.
    func testFavoritesStayInTheSidebarWithNoneInThem() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .pad,
            "SKIPPED: the sidebar is an iPad matter. Run with DEVICE=\"iPad Pro 11-inch (M5)\".")
        defer { XCUIDevice.shared.orientation = .portrait }
        XCUIDevice.shared.orientation = .landscapeLeft
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "1:Photos", "-FerrySidebar", "open",
        ])
        for name in ["Photos", "Documents", "Timetable 2026.pdf"] {
            let favourite = row(app, "home.favourite.\(name)", "a favorite, \(name)")
            favourite.swipeLeft()
            let remove = app.buttons["Remove"].firstMatch
            XCTAssertTrue(remove.appears(within: 10), "no Remove on \(name)")
            tapStill(remove)
            waitGone(favourite, "\(name), removed")
        }
        _ = row(app, "home.favourites.none", "how to add a favorite")
        attach(app, "sidebar-no-favorites")
        // As the hint says.
        pressForMenu(app, wait(app, "item.Fog.png", "a file in the folder beside it"))
        button(app, "Add to Favorites").tap()
        _ = row(app, "home.favourite.Fog.png", "the new favorite")
        waitGone(element(app, "home.favourites.none"), "the hint, with a favorite there")
        attach(app, "sidebar-favorite-added")
    }

    /// The tab bar does the equivalent: a tab shows its place whatever the
    /// other showed, and each keeps what it had.
    func testEveryTabShowsItsPlaceFromASyncsScreen() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .phone,
            "SKIPPED: the tab bar is the iPhone's. Run with the default device.")
        let app = launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerrySyncs", "list"])
        tap(app, "syncs.row.Notes", "a sync, in the list")
        // Asked of a row on each screen, not of the list: at a list's middle
        // the system meets the row there, and says the list cannot be tapped.
        waitHittable(wait(app, "syncdetail.lastrun", "the sync's own screen"), "the sync's own screen")
        app.tabBars.buttons["Browse"].firstMatch.tap()
        waitHittable(
            wait(app, "home.location.\(Self.deviceFolder)", "Browse"), "Browse, from a sync's screen")
        XCTAssertFalse(element(app, "syncdetail").exists, "the sync's screen is still shown under Browse")
        app.tabBars.buttons["Recents"].firstMatch.tap()
        waitHittable(wait(app, "recents.list", "Recents").buttons.firstMatch, "Recents, from Browse")
        // Syncs kept what it showed, and the tab pressed again goes to its top.
        let syncs = app.tabBars.buttons["Syncs"].firstMatch
        tapStill(syncs)
        waitHittable(wait(app, "syncdetail.lastrun", "the sync's screen, kept"), "the sync's screen, kept")
        tapStill(syncs)
        waitHittable(wait(app, "syncs.row.Notes", "the list of syncs"), "the list, by the tab pressed again")
    }

    // MARK: The walk

    private func row(_ app: XCUIApplication, _ identifier: String, _ what: String) -> XCUIElement {
        sidebarRow(app, identifier, what)
    }

    private func take(_ app: XCUIApplication, _ step: Step, _ what: String) {
        switch step {
        case .location:
            row(app, "home.location.\(Self.deviceFolder)", what).tap()
            // Its top, also when a folder inside it was showing.
            shows(app, "item.Photos", what)
        case .favourite:
            row(app, "home.favourite.Documents", what).tap()
            shows(app, "folder.menu", what)
            XCTAssertFalse(element(app, "item.Photos").exists, "\(what): the folder before is still shown")
        case .recents:
            row(app, "sidebar.recents", what).tap()
            shows(app, "recents.list", what)
        case .syncs:
            row(app, "sidebar.syncs", what).tap()
            shows(app, "syncs.row.Notes", what)
        case .sync:
            let notes = row(app, "sidebar.sync.Notes", what)
            tapStill(notes)
            // Its top, also when its history was showing.
            shows(app, "syncdetail", what)
            waitFor(notes, "isSelected == true", "\(what): the sync is not the one marked")
        case .otherSync:
            let other = row(app, "sidebar.sync.Documents", what)
            tapStill(other)
            shows(app, "syncdetail", what)
            waitFor(other, "isSelected == true", "\(what): the other sync is not the one marked")
        case .intoHistory:
            reach(app, "syncdetail.history", "History").tap()
            waitGone(element(app, "syncdetail"), "\(what): the sync's screen, under its history")
        case .intoFolder:
            tap(app, "item.Photos", "a folder in the location")
            waitGone(element(app, "item.Photos"), "\(what): the location's top, under the folder")
        }
    }

    /// One thing that only the top of each kind of screen has.
    private static let marks = ["syncdetail", "syncs.row.Notes", "recents.list", "item.Photos"]

    /// The window shows this and nothing of the other kinds of screen.
    private func shows(_ app: XCUIApplication, _ mark: String, _ what: String) {
        wait(app, mark, "\(what): not shown")
        for other in Self.marks where other != mark && !(mark == "folder.menu" && other == "item.Photos") {
            XCTAssertFalse(element(app, other).exists, "\(what): \(other) is still shown")
        }
    }
}

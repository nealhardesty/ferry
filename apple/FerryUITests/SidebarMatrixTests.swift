import XCTest

/// SPEC §16.1: every row of the iPad's sidebar replaces whatever the rest
/// of the window shows, from every kind of screen, without Back. Found
/// broken by the owner in 0.5.0 (306): with a sync's screen showing, a
/// location's row changed nothing until Back was pressed.
final class SidebarMatrixTests: FlowTestCase {
    /// A kind of screen to start from.
    private enum Start: String, CaseIterable {
        case sync = "a sync's screen"
        case syncDeeper = "a sync's history"
        case folderDeeper = "a folder inside a location"
        case recents = "Recents"
        case syncs = "the list of syncs"
    }

    /// A row of the sidebar, and what the window must then show.
    private enum Row: String, CaseIterable {
        case location = "a location"
        case favourite = "a favorite"
        case recents = "Recents"
        case syncs = "Syncs"
        case sameSync = "the sync, again"
        case otherSync = "another sync"
    }

    /// One thing that only the top of each kind of screen has.
    private static let marks = [
        "syncdetail", "syncs.status.Notes", "recents.list", "folder.menu",
    ]

    func testEveryRowOfTheSidebarReplacesWhatIsShown() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .pad,
            "SKIPPED: the sidebar is an iPad matter. Run with DEVICE=\"iPad Pro 11-inch (M5)\".")
        defer { XCUIDevice.shared.orientation = .portrait }
        for (orientation, name) in [(UIDeviceOrientation.landscapeLeft, "landscape"), (.portrait, "portrait")] {
            XCUIDevice.shared.orientation = orientation
            // The sample's running sync lasts the whole walk: a row is
            // tapped while a sync runs, as the owner did.
            let app = launch([
                "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerrySidebar", "open",
                "-FerryPreviewPace", "20000",
            ])
            wait(app, "item.Photos", "a folder, to begin with, \(name)")
            for start in Start.allCases {
                for row in Row.allCases {
                    go(app, to: start, "\(name), before \(row.rawValue)")
                    choose(app, row, "from \(start.rawValue), \(name)")
                }
            }
            attach(app, "sidebar-matrix-\(name)")
            app.terminate()
        }
    }

    /// The tab bar does the equivalent: a tab shows its place whatever the
    /// other showed, and each keeps what it had.
    func testEveryTabShowsItsPlaceFromASyncsScreen() throws {
        try XCTSkipUnless(
            UIDevice.current.userInterfaceIdiom == .phone,
            "SKIPPED: the tab bar is the iPhone's. Run with the default device.")
        let app = launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerrySyncs", "list"])
        tap(app, "syncs.row.Notes", "a sync, in the list")
        waitHittable(wait(app, "syncdetail", "the sync's own screen"), "the sync's own screen")
        app.tabBars.buttons["Browse"].firstMatch.tap()
        waitHittable(wait(app, "browse.home", "Browse"), "Browse, from a sync's screen")
        XCTAssertFalse(element(app, "syncdetail").exists, "the sync's screen is still shown under Browse")
        app.tabBars.buttons["Recents"].firstMatch.tap()
        waitHittable(wait(app, "recents.list", "Recents"), "Recents, from Browse")
        // Syncs kept what it showed, and the tab pressed again goes to its top.
        let syncs = app.tabBars.buttons["Syncs"].firstMatch
        syncs.tap()
        waitHittable(wait(app, "syncdetail", "the sync's screen, kept"), "the sync's screen, kept")
        syncs.tap()
        waitHittable(wait(app, "syncs.status.Notes", "the list of syncs"), "the list, by the tab pressed again")
    }

    // MARK: The walk

    private func row(_ app: XCUIApplication, _ identifier: String, _ what: String) -> XCUIElement {
        reach(app, identifier, "\(what), in the sidebar")
    }

    private func go(_ app: XCUIApplication, to start: Start, _ when: String) {
        switch start {
        case .sync:
            row(app, "sidebar.sync.Notes", "a sync").tap()
            shows(app, "syncdetail", "\(start.rawValue), \(when)")
        case .syncDeeper:
            row(app, "sidebar.sync.Notes", "a sync").tap()
            shows(app, "syncdetail", "a sync's screen, \(when)")
            reach(app, "syncdetail.history", "History").tap()
            waitGone(element(app, "syncdetail.history"), "the sync's screen, under its history, \(when)")
        case .folderDeeper:
            row(app, "home.location.\(Self.deviceFolder)", "a location").tap()
            shows(app, "folder.menu", "the location, \(when)")
            tap(app, "item.Photos", "a folder in it")
            waitGone(element(app, "item.Photos"), "the location's top, under the folder, \(when)")
        case .recents:
            row(app, "sidebar.recents", "Recents").tap()
            shows(app, "recents.list", "\(start.rawValue), \(when)")
        case .syncs:
            row(app, "sidebar.syncs", "Syncs").tap()
            shows(app, "syncs.status.Notes", "\(start.rawValue), \(when)")
        }
    }

    private func choose(_ app: XCUIApplication, _ chosen: Row, _ when: String) {
        let what = "\(chosen.rawValue), \(when)"
        switch chosen {
        case .location:
            row(app, "home.location.\(Self.deviceFolder)", "a location").tap()
            shows(app, "folder.menu", what)
            // Its top, also when a folder inside it was showing.
            waitHittable(wait(app, "item.Photos", "the location's top, \(what)"), "the location's top, \(what)")
        case .favourite:
            row(app, "home.favourite.Documents", "a favorite").tap()
            shows(app, "folder.menu", what)
            XCTAssertFalse(element(app, "item.Photos").exists, "the favorite did not replace the folder, \(what)")
        case .recents:
            row(app, "sidebar.recents", "Recents").tap()
            shows(app, "recents.list", what)
        case .syncs:
            row(app, "sidebar.syncs", "Syncs").tap()
            shows(app, "syncs.status.Notes", what)
        case .sameSync:
            let notes = row(app, "sidebar.sync.Notes", "the sync")
            notes.tap()
            shows(app, "syncdetail", what)
            // Its top: History is offered again.
            _ = reach(app, "syncdetail.history", "History, at the top of the sync's screen, \(what)")
            waitFor(notes, "isSelected == true", "the sync is not the one marked, \(what)")
        case .otherSync:
            let other = row(app, "sidebar.sync.Documents", "another sync")
            other.tap()
            shows(app, "syncdetail", what)
            waitFor(other, "isSelected == true", "the other sync is not the one marked, \(what)")
        }
    }

    /// The window shows this and nothing of the other kinds of screen. By
    /// what is there, not by what can be touched: a list that runs under
    /// the sidebar's glass answers "cannot be touched" at its middle.
    private func shows(_ app: XCUIApplication, _ mark: String, _ what: String) {
        wait(app, mark, "\(what): not shown")
        for other in Self.marks where other != mark {
            XCTAssertTrue(
                element(app, other).waitForNonExistence(timeout: 10), "\(what): \(other) is still shown")
        }
    }
}

final class SidebarProbeTests: FlowTestCase {
    func testProbe() throws {
        XCUIDevice.shared.orientation = .landscapeLeft
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "1:", "-FerrySidebar", "open",
            "-FerryPreviewPace", "20000",
        ])
        wait(app, "item.Photos", "a folder")
        func say(_ step: String) {
            Thread.sleep(forTimeInterval: 1.5)
            attach(app, "probe-\(step)")
            var line = "PROBE \(step):"
            for mark in [
                "syncdetail", "syncdetail.more", "syncs.status.Notes", "recents.list", "folder.menu", "item.Photos",
            ] {
                let found = element(app, mark)
                line += " \(mark)=\(found.exists ? (found.isHittable ? "hit" : "there") : "no")"
            }
            print(line)
        }
        say("0-folder")
        reach(app, "sidebar.sync.Photos to NAS", "the running sync").tap()
        say("1-running-sync")
        reach(app, "home.location.\(Self.deviceFolder)", "a location").tap()
        say("2-location-after-running-sync")
        reach(app, "sidebar.sync.Notes", "an idle sync").tap()
        say("3-idle-sync")
        reach(app, "home.location.\(Self.deviceFolder)", "a location").tap()
        say("4-location-after-idle-sync")
        reach(app, "sidebar.recents", "Recents").tap()
        say("5-recents")
        reach(app, "sidebar.sync.Notes", "an idle sync").tap()
        say("6-sync-after-recents")
        reach(app, "sidebar.recents", "Recents").tap()
        say("7-recents-after-sync")
        reach(app, "sidebar.syncs", "Syncs").tap()
        say("8-syncs")
    }
}

import XCTest

/// Rows that open on a tap and have a long-press menu, on a device so busy
/// that the app hears of the finger late (`-FerryPressStall`, and
/// `RowPress` in the app). Over the stand-in core.
final class RowPressFlowTests: FlowTestCase {
    private func start(_ arguments: [String], stall: String?) -> XCUIApplication {
        launch(
            ["-FerryPreviewCore", "YES", "-FerryPreviewScenario", "git", "-FerryWelcome", "skip"]
                + (stall.map { ["-FerryPressStall", $0] } ?? []) + arguments)
    }

    /// The app stops answering before the menu is due and until after the
    /// finger is up, and again before the row acts, as a slow device does
    /// that brings up the menu: the menu may come, and the row must not open.
    /// (Whether it comes varies: a finger that is up before the app answers
    /// again is sometimes no long press to the system.)
    func testALongPressOnABusyDeviceDoesNotOpenTheRow() {
        for (view, arguments) in Self.views {
            let app = start(["-FerryBrowse", "1:"] + arguments, stall: "0.2,1.2,0.6")
            row(app, "Projects").press(forDuration: 1.0)
            XCTAssertFalse(
                element(app, "item.ferry").appears(within: 5),
                "a long press opened the row in the \(view)")
        }
    }

    /// The same at the top of the app: a location on an iPhone, a sync in
    /// an iPad's sidebar.
    func testALongPressOnABusyDeviceDoesNotOpenAPlace() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryPressStall", "0.2,1.2,0.6"])
        if Self.deviceFolder.contains("iPad") {
            sidebarRow(app, "sidebar.sync.Notes", "a sync, in the sidebar").press(forDuration: 1.0)
            XCTAssertFalse(element(app, "syncdetail").appears(within: 5), "a long press opened the sync")
        } else {
            press(app, "home.location.Archive", "a location", for: 1.0)
            XCTAssertFalse(
                app.navigationBars["Archive"].appears(within: 5), "a long press opened the location")
        }
    }

    /// The same for rows that are the system's own links, which are guarded
    /// where the stack is told to go to them.
    func testALongPressOnABusyDeviceDoesNotFollowALink() {
        let lists: [(String, [String], String)] = [
            ("Locations", ["-FerrySettings", "places"], "places.location."),
            ("Vaults", ["-FerrySettings", "vaults"], "vaults.row."),
            ("Syncs", ["-FerrySyncs", "list"], "syncs.row."),
            ("Changes", ["-FerryPreviewScenario", "git", "-FerryGit", "1:changes"], "git.file."),
        ]
        for (title, arguments, identifier) in lists {
            let app = launch(
                ["-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerryPressStall", "0.2,1.2,0.6"] + arguments)
            let row = app.descendants(matching: .any).matching(
                NSPredicate(format: "identifier BEGINSWITH %@", identifier)
            ).firstMatch
            XCTAssertTrue(row.appears(), "\(title) has no row")
            tapStill(row, for: 1.0)
            // An iPad's list of syncs has no title: the sync's own screen
            // is looked for.
            let followed =
                title == "Syncs"
                ? element(app, "syncdetail").appears(within: 5)
                : app.navigationBars[title].goes(within: 5)
            XCTAssertFalse(followed, "a long press followed a link in \(title)")
        }
    }

    /// A tap the app hears of a second late is still a tap.
    func testATapOnABusyDeviceStillOpensTheRow() {
        for (view, arguments) in Self.views {
            let app = start(["-FerryBrowse", "1:"] + arguments, stall: "0,1.2,0.6")
            row(app, "Projects").tap()
            wait(app, "item.ferry", "what is in the folder, from the \(view)")
        }
    }

    /// A slow tap, shorter than a menu takes, opens the row as before.
    func testASlowTapOpensTheRow() {
        let app = start(["-FerryBrowse", "1:"], stall: nil)
        press(app, "item.Projects", "the folder", for: 0.3)
        wait(app, "item.ferry", "what is in the folder")
    }

    /// The row and not the arrow before it, which in the tree has the same
    /// identifier.
    private func row(_ app: XCUIApplication, _ name: String) -> XCUIElement {
        let row = app.buttons.matching(
            NSPredicate(format: "identifier == %@ AND label BEGINSWITH %@", "item.\(name)", name)
        ).firstMatch
        XCTAssertTrue(row.appears(), "\(name) is not listed")
        return row
    }

    private static let views = [
        ("list", []), ("icons", ["-FerryIcons", "YES"]), ("tree", ["-FerryShow", "tree"]),
    ]
}

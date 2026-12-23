import XCTest

/// The setup flows, end to end in the app. All but the last run over the
/// stand-in core (`-FerryPreviewCore YES`), which answers like the real one
/// with no store and no network; the last runs over the real core, because
/// it is about what the database keeps.
final class SetupFlowTests: FlowTestCase {
    @discardableResult
    private func wait(
        _ app: XCUIApplication, _ identifier: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath,
        line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        XCTAssertTrue(found.waitForExistence(timeout: timeout), "\(identifier) did not appear", file: file, line: line)
        return found
    }

    /// Scrolls a form, a little at a time, until the element is there and
    /// can be tapped. A form makes its rows as they come into view.
    private func reach(
        _ app: XCUIApplication, _ identifier: String, file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        let window = app.windows.firstMatch
        _ = found.waitForExistence(timeout: 5)
        for _ in 0..<14 {
            if found.exists, found.isHittable { return found }
            let from = window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.42))
            let to = window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.24))
            // Held at the end: a list still coasting takes the next tap as "stop".
            from.press(forDuration: 0.05, thenDragTo: to, withVelocity: .default, thenHoldForDuration: 0.3)
        }
        XCTAssertTrue(found.waitForExistence(timeout: 3), "\(identifier) did not appear", file: file, line: line)
        return found
    }

    private func type(_ app: XCUIApplication, _ identifier: String, _ text: String) {
        let field = reach(app, identifier)
        field.tap()
        waitForKeyboard(app)
        field.typeText(text)
    }

    private func keep(_ app: XCUIApplication, _ name: String) {
        attach(app, name)
    }

    /// Google Drive from Add Location to a location. The stand-in browser
    /// sheet approves at once;
    /// the client ID has the shape of one and belongs to nobody.
    func testSigningInToGoogleDrive() {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "first-location", "-FerryWelcome", "skip",
            "-FerrySheet", "add-connection",
        ])
        wait(app, "connection.kind.drive").tap()
        let signIn = wait(app, "drive.sign-in")
        XCTAssertFalse(signIn.isEnabled, "nothing to sign in with yet")
        type(app, "drive.client-id", "1234567890-abcdefghijklmnop.apps.googleusercontent.com\n")
        keep(app, "drive-setup")
        reach(app, "drive.sign-in").tap()
        XCTAssertTrue(
            signIn.waitForNonExistence(timeout: FlowTestCase.patience), "the sheet closes once Drive is a location")
        keep(app, "drive-added")
    }

    func testWelcomeLeadsToAFirstLocation() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerryPreviewScenario", "fresh"])

        wait(app, "welcome.start").tap()
        wait(app, "welcome.name")
        wait(app, "welcome.name.continue").tap()
        wait(app, "welcome.location.own").tap()
        wait(app, "welcome.done")
        keep(app, "Welcome, done")
        wait(app, "welcome.finish").tap()

        // Welcome is gone and Browse is inside the new location.
        XCTAssertTrue(element(app, "welcome.finish").waitForNonExistence(timeout: FlowTestCase.patience))
        XCTAssertTrue(
            app.staticTexts["On My iPhone"].firstMatch.waitForExistence(timeout: FlowTestCase.patience)
                || app.staticTexts["On My iPad"].firstMatch.waitForExistence(timeout: 2),
            "the first location is not on screen: \(app.debugDescription)")
    }

    func testAVaultIsCreatedLockedAndUnlocked() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerrySheet", "create-vault:1"])
        let password = "tide-pool-lantern-42"

        type(app, "vault.create.name", "Letters")
        type(app, "vault.create.password", password)
        type(app, "vault.create.confirm", password)
        flip(reach(app, "vault.create.acknowledge"))
        reach(app, "vault.create.confirm-button").tap()

        wait(app, "vault.created.title", timeout: 120)
        keep(app, "Vault created")
        wait(app, "vault.created.done").tap()

        // Lock it from its own screen.
        wait(app, "root.settings").tap()
        wait(app, "settings.vaults").tap()
        wait(app, "vaults.row.Letters").tap()
        wait(app, "vault.detail.lock").tap()
        wait(app, "vault.detail.unlock").tap()

        // A wrong password is refused in words; the right one opens it.
        type(app, "vault.unlock.password", "not-the-password")
        wait(app, "vault.unlock.confirm").tap()
        wait(app, "vault.unlock.problem")
        keep(app, "Wrong password")

        type(app, "vault.unlock.password", password)
        wait(app, "vault.unlock.confirm").tap()
        wait(app, "vault.detail.lock", timeout: 120)
    }

    func testAnSMBConnectionFailsItsTestThenPasses() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerrySheet", "add-connection"])

        wait(app, "connection.kind.smb").tap()
        type(app, "connection.smb.host", "nas.local")
        type(app, "connection.smb.user", "sam")
        // The stand-in refuses exactly this password.
        type(app, "connection.smb.password", "wrong")
        reach(app, "connection.form.test").tap()
        _ = reach(app, "connection.report.failed")
        keep(app, "Test failed")
        XCTAssertFalse(element(app, "connection.form.save").isEnabled, "a failed test must not be saved")

        // Put the right password in its place and test again.
        app.swipeDown()
        app.swipeDown()
        let field = reach(app, "connection.smb.password")
        field.tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 8) + "right-password")
        reach(app, "connection.form.test").tap()
        _ = reach(app, "connection.report.ok")

        // The server offered its shares: choose one, and the form can be saved.
        app.swipeDown()
        reach(app, "connection.smb.share.home").tap()
        _ = reach(app, "connection.report.ok")
        keep(app, "Test passed")
        let save = wait(app, "connection.form.save")
        XCTAssertTrue(save.isEnabled)
        save.tap()
        XCTAssertTrue(save.waitForNonExistence(timeout: FlowTestCase.patience), "the sheet did not close")
    }

    func testASettingSurvivesARelaunch() {
        // The real core: the value is in its database.
        var app = launch(["-FerryWelcome", "skip", "-FerryOpen", "settings"])
        wait(app, "settings.appearance").tap()
        var toggle = wait(app, "settings.appearance.folders-first")
        let before = toggle.value as? String
        flip(toggle)
        waitFor(toggle, "value != '\(before ?? "")'", "the switch did not move")
        let after = toggle.value as? String
        XCTAssertNotEqual(before, after)

        app.terminate()
        app = launch(["-FerryWelcome", "skip", "-FerryOpen", "settings"])
        wait(app, "settings.appearance").tap()
        toggle = wait(app, "settings.appearance.folders-first")
        XCTAssertEqual(toggle.value as? String, after, "the setting did not survive a relaunch")

        // Leave it as it was found.
        flip(toggle)
    }
}

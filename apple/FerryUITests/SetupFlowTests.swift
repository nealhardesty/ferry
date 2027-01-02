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
        XCTAssertTrue(found.appears(within: timeout), "\(identifier) did not appear", file: file, line: line)
        return found
    }

    /// The shared `reach`, named by the identifier alone.
    private func reach(
        _ app: XCUIApplication, _ identifier: String, file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        reach(app, identifier, identifier, file: file, line: line)
    }

    private func type(_ app: XCUIApplication, _ identifier: String, _ text: String) {
        let field = reach(app, identifier)
        tapStill(field)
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
        reach(app, "connection.kind.drive", "Google Drive, among the kinds").tap()
        // The wizard: why, whose Drive, and the steps at Google, each with
        // one button that opens the page.
        wait(app, "drive.why")
        wait(app, "drive.route")
        _ = reach(app, "drive.step.personalClient.open")
        keep(app, "drive-wizard")
        // Typing still works, for when nothing else does.
        let signIn = reach(app, "drive.sign-in")
        XCTAssertFalse(signIn.isEnabled, "nothing to sign in with yet")
        type(app, "drive.client-id", "1234567890-abcdefghijklmnop.apps.googleusercontent.com\n")
        // Recognised, it is shown with its middle hidden and the project
        // number whole.
        let taken = reach(app, "drive.client-id.taken")
        waitFor(taken, "label CONTAINS '1234567890'", "the project number is not shown: \(taken.label)")
        XCTAssertFalse(taken.label.contains("abcdefghijklmnop"), "the client ID is shown whole: \(taken.label)")
        keep(app, "drive-setup")
        // Signing in goes straight on to a listing, and ends at "Drive
        // connected".
        reach(app, "drive.sign-in").tap()
        _ = reach(app, "drive.connected")
        keep(app, "drive-connected")
        reach(app, "drive.done").tap()
        XCTAssertTrue(
            element(app, "drive.done").goes(),
            "the sheet closes once Drive is a location and Done is pressed")
        keep(app, "drive-added")
    }

    /// A `ferry://google-client` link, as the Camera app or a message
    /// opens one: the wizard opens with the ID in it, masked, and nothing
    /// is signed in until the button is pressed.
    func testAClientIDLinkOpensTheWizardWithTheIDInIt() {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "first-location", "-FerryWelcome", "skip",
            "-FerryOpenURL", "ferry://google-client?id=1234567890-abcdefghijklmnop.apps.googleusercontent.com",
        ])
        let taken = reach(app, "drive.client-id.taken")
        waitFor(taken, "label CONTAINS '1234567890'", "the ID from the link is not shown: \(taken.label)")
        XCTAssertFalse(taken.label.contains("abcdefghijklmnop"), "the client ID is shown whole: \(taken.label)")
        XCTAssertFalse(element(app, "drive.connected").exists, "a link signed in by itself")
        XCTAssertTrue(reach(app, "drive.sign-in").isEnabled, "the ID from the link cannot be signed in with")
        keep(app, "drive-from-link")
    }

    func testWelcomeLeadsToAFirstLocation() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerryPreviewScenario", "fresh"])

        tap(app, "welcome.start", "welcome.start")
        wait(app, "welcome.name")
        tap(app, "welcome.name.continue", "welcome.name.continue")
        reach(app, "welcome.location.own").tap()
        wait(app, "welcome.done")
        keep(app, "Welcome, done")
        tap(app, "welcome.finish", "welcome.finish")

        // Welcome is gone and Browse is inside the new location.
        XCTAssertTrue(element(app, "welcome.finish").goes())
        XCTAssertTrue(
            app.staticTexts["Ferry on My iPhone"].firstMatch.appears()
                || app.staticTexts["Ferry on My iPad"].firstMatch.appears(within: 2),
            "the first location is not on screen: \(app.debugDescription)")
    }

    func testAVaultIsCreatedLockedAndUnlocked() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerrySheet", "create-vault:1"])
        let password = "tide-pool-lantern-42"

        type(app, "vault.create.name", "Letters")
        type(app, "vault.create.password", password)
        type(app, "vault.create.confirm", password)
        reach(app, "vault.create.confirm-button").tap()

        wait(app, "vault.created.title", timeout: 120)
        keep(app, "Vault created")
        tap(app, "vault.created.done", "vault.created.done")

        // Lock it from its own screen.
        openSettings(app)
        reach(app, "settings.vaults").tap()
        reach(app, "vaults.row.Letters").tap()
        tap(app, "vault.detail.lock", "vault.detail.lock")
        tap(app, "vault.detail.unlock", "vault.detail.unlock")

        // A wrong password is refused in words; the right one opens it.
        type(app, "vault.unlock.password", "not-the-password")
        tap(app, "vault.unlock.confirm", "vault.unlock.confirm")
        wait(app, "vault.unlock.problem")
        keep(app, "Wrong password")

        type(app, "vault.unlock.password", password)
        tap(app, "vault.unlock.confirm", "vault.unlock.confirm")
        wait(app, "vault.detail.lock", timeout: 120)
    }

    /// As New Vault: what was typed is not lost to a swipe, and a form
    /// nobody touched still closes with one.
    func testASwipeClosesOnlyAnUntouchedConnectionForm() {
        let arguments = [
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "first-location", "-FerryWelcome", "skip",
            "-FerrySheet", "add-connection",
        ]
        var app = launch(arguments)
        reach(app, "connection.kind.webdav").tap()
        type(app, "connection.webdav.url", "https://example.com")
        swipeSheetDown(app, from: wait(app, "connection.form.save"))
        settle()
        XCTAssertEqual(
            element(app, "connection.webdav.url").value as? String, "https://example.com",
            "a swipe closed the form and lost what was typed")
        app.terminate()

        app = launch(arguments)
        reach(app, "connection.kind.webdav").tap()
        swipeSheetDown(app, from: wait(app, "connection.form.save"))
        XCTAssertTrue(
            element(app, "connection.form.save").goes(),
            "an untouched form no longer closes with a swipe")
    }

    /// Drags a sheet down by its top bar, the way a person closes one.
    private func swipeSheetDown(_ app: XCUIApplication, from bar: XCUIElement) {
        let start = bar.coordinate(withNormalizedOffset: CGVector(dx: -2, dy: 0.5))
        start.press(
            forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: 700)), withVelocity: .fast,
            thenHoldForDuration: 0)
    }

    func testAnSMBConnectionFailsItsTestThenPasses() {
        let app = launch(["-FerryPreviewCore", "YES", "-FerrySheet", "add-connection"])

        // Below the fold on an iPhone: this device and Git come first.
        reach(app, "connection.kind.smb").tap()
        type(app, "connection.smb.host", "nas.local")
        type(app, "connection.smb.user", "sam")
        // The stand-in refuses exactly this password.
        type(app, "connection.smb.password", "wrong")
        // Test Connection is directly under the sign-in fields, above the share.
        let test = reach(app, "connection.form.test")
        let domain = element(app, "connection.smb.domain")
        XCTAssertTrue(domain.exists, "the sign-in fields are not on the form")
        XCTAssertGreaterThan(test.frame.minY, domain.frame.maxY - 1, "Test Connection is above the sign-in fields")
        XCTAssertLessThan(
            test.frame.minY - domain.frame.maxY, 80, "something stands between the sign-in fields and Test Connection")
        // The shares are below the fold of an iPad's shorter sheet.
        let share = reach(app, "connection.smb.shares")
        if test.exists {
            XCTAssertLessThan(test.frame.maxY, share.frame.minY + 1, "Test Connection is below the shares")
        }
        _ = reach(app, "connection.form.test")
        tapStill(test)
        _ = reach(app, "connection.report.failed")
        keep(app, "Test failed")
        // Add tests before it adds: with the wrong password it stays here,
        // with the reason, and nothing is added.
        let add = element(app, "connection.form.save")
        XCTAssertTrue(add.isEnabled, "Add is offered whenever the form is complete")
        tapStill(add)
        _ = reach(app, "connection.report.failed")
        XCTAssertTrue(add.exists, "a failed test must not be saved")

        // Put the right password in its place and test again. The field is
        // above. Not a swipe: at the top of the form a second one pulls the
        // whole sheet away (2026-12-28). A short drag, held at its end,
        // only scrolls.
        let window = app.windows.firstMatch
        func scrollUp(to wanted: XCUIElement) {
            for _ in 0..<5 where placed(wanted) == nil {
                window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.25)).press(
                    forDuration: 0.05, thenDragTo: window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45)),
                    withVelocity: .default, thenHoldForDuration: 0.3)
            }
        }
        scrollUp(to: element(app, "connection.smb.password"))
        let field = reach(app, "connection.smb.password")
        tapStill(field)
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 8) + "right-password")
        reach(app, "connection.form.test").tap()
        _ = reach(app, "connection.report.ok")

        // All Shares is what a new connection is to; One Share offers the
        // names the test found, and the form can be saved with one.
        reach(app, "connection.smb.shares").tap()
        button(app, "One Share").tap()
        reach(app, "connection.smb.share.home").tap()
        // Above the shares, and sometimes out of sight by now.
        scrollUp(to: element(app, "connection.report.ok"))
        _ = reach(app, "connection.report.ok")
        keep(app, "Test passed")
        let save = wait(app, "connection.form.save")
        XCTAssertTrue(save.isEnabled)
        tapStill(save)
        XCTAssertTrue(save.goes(), "the sheet did not close")
    }

    func testASettingSurvivesARelaunch() {
        // The real core: the value is in its database.
        var app = launch(["-FerryWelcome", "skip", "-FerryOpen", "settings"])
        reach(app, "settings.appearance").tap()
        var toggle = wait(app, "settings.appearance.folders-first")
        let wasOn = (toggle.value as? String) == "1"
        set(toggle, on: !wasOn, "the switch did not move")
        let after = toggle.value as? String

        app.terminate()
        app = launch(["-FerryWelcome", "skip", "-FerryOpen", "settings"])
        reach(app, "settings.appearance").tap()
        toggle = wait(app, "settings.appearance.folders-first")
        XCTAssertEqual(toggle.value as? String, after, "the setting did not survive a relaunch")

        // Leave it as it was found.
        set(toggle, on: wasOn, "the switch did not go back")
    }
}

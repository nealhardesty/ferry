import XCTest

/// What is on the screen once a vault is locked while a file of it is open
/// (SPEC §10.5): nothing of the file, and a line that says why.
final class VaultLockFlowTests: FlowTestCase {
    private func open(_ file: String, _ more: [String]) -> XCUIApplication {
        launch(
            [
                "-FerryPreviewCore", "YES", "-FerryPreviewExtras", "YES", "-FerryWelcome", "skip", "-FerryBrowse", "7:",
                "-FerryView", "7:\(file)",
            ] + more)
    }

    private func leaveSettings(_ app: XCUIApplication) {
        let bar = app.navigationBars["Security"].firstMatch
        tapStill(bar.buttons.firstMatch)
        tapStill(app.navigationBars["Settings"].buttons["Done"].firstMatch)
    }

    private func isClosed(_ app: XCUIApplication) {
        waitGone(element(app, "viewer.screen"), "the open file")
        wait(app, "folder.locked", "that the vault is locked")
        wait(app, "folder.locked.closed", "why the file is closed")
    }

    /// Locked by hand in Settings, over a PDF with its file's details open.
    func testLockedByHand() {
        let app = open("Long book.pdf", ["-FerrySettings", "security"])
        let lock = reach(app, "settings.security.lock-all", "Lock All Vaults Now")
        XCTAssertTrue(app.descendants(matching: .any)["viewer.pdf.position"].firstMatch.exists, "no file was open")
        tapStill(lock)
        // The screen it was locked in stays.
        waitFor(lock, "isEnabled == false", "the vaults did not lock")
        attach(app, "vault-locked-settings")
        leaveSettings(app)
        isClosed(app)
        attach(app, "vault-locked-by-hand")
    }

    /// With Ferry itself: what the viewer had put over itself goes too, and
    /// nothing of it is there when the lock screen has gone.
    func testLockedWithFerry() {
        let app = open("Long book.pdf", ["-FerrySettings", "security", "-FerryBiometrics", "none"])
        turnOn(wait(app, "settings.security.app-lock", "App Lock switch"), "App Lock did not switch on")
        leaveSettings(app)
        tap(app, "viewer.more", "More")
        let info = button(app, "Get Info")
        for _ in 0..<3 where !info.isHittable { button(app, "Two Pages").swipeUp() }
        tapStill(info)
        wait(app, "info.where", "the file's details")
        attach(app, "vault-lock-before")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: FlowTestCase.patience), "Ferry did not leave")
        app.activate()
        waitGone(element(app, "lock.screen"), "the lock screen")
        XCTAssertFalse(element(app, "info.where").exists, "the details of the file are still there")
        isClosed(app)
        attach(app, "vault-locked-with-ferry")
    }

    /// Someone writes in a vault's file, goes to another app for a moment,
    /// and Ferry locks: the text is out of sight, and there again.
    func testUnsavedTextIsThereAfterTheLock() {
        let app = open("Itinerary.md", ["-FerrySettings", "security", "-FerryBiometrics", "none"])
        turnOn(wait(app, "settings.security.app-lock", "App Lock switch"), "App Lock did not switch on")
        leaveSettings(app)
        tap(app, "editor.edit", "Edit")
        typeInEditor(app, "Cabin twelve")
        waitFor(element(app, "editor.text"), "value CONTAINS 'Cabin twelve'", "the text was not typed")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: FlowTestCase.patience), "Ferry did not leave")
        app.activate()
        waitGone(element(app, "lock.screen"), "the lock screen")
        isClosed(app)
        let line = wait(app, "folder.locked.unsaved", "that a file has unsaved changes")
        XCTAssertFalse(line.label.contains("Itinerary"), "it names the file")
        let seen = app.debugDescription
        XCTAssertFalse(seen.contains("Cabin twelve") || seen.contains("Itinerary"), "something of the file is left")
        attach(app, "vault-locked-unsaved")

        tap(app, "folder.unlock", "Unlock")
        // Its password is kept: the device's owner is enough.
        reach(app, "item.Itinerary.md", "the file").tap()
        waitFor(element(app, "editor.text"), "value CONTAINS 'Cabin twelve'", "the text did not come back")
        attach(app, "vault-text-back")
        let save = wait(app, "editor.save", "Save")
        waitFor(save, "isEnabled == true", "the text cannot be saved")
        tapStill(save)
        waitFor(save, "isEnabled == false", "the file was not saved")
    }
}

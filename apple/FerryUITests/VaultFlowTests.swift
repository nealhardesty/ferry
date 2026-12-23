import XCTest

/// A vault made in the app, used and locked, end to end over the **real
/// core** (SPEC §10): nothing here is the stand-in. Each test starts from an
/// app that has never been opened (`-FerryFreshStart YES`, debug builds).
final class VaultFlowTests: FlowTestCase {
    /// Welcome → New Vault → browse it → put files in → lock → unlock →
    /// the files are there.
    func testAVaultIsMadeFilledLockedAndOpenedAgain() throws {
        var app = launch(["-FerryFreshStart", "YES"])

        walkThroughWelcome(app)

        // A file outside the vault, to copy in later.
        wait(app, "folder.empty", "the first location, empty")
        newTextFile(app, named: "Outside", saying: "Written outside the vault.")

        // New Vault, from the list of places.
        goToBrowseHome(app)
        tap(app, "home.new-vault", "New Vault")
        createVault(app, named: "Letters")
        attach(app, "vault-created")
        tap(app, "vault.created.open", "Open Vault")

        // Inside the vault: empty, and writable.
        wait(app, "folder.empty", "the vault, empty")
        newTextFile(app, named: "Secret", saying: "Only the password opens this.")
        tap(app, "folder.menu", "the folder's menu")
        button(app, "New Folder").tap()
        let field = wait(app, "name.field", "the name field")
        waitForKeyboard(app)
        field.typeText("Inbox")
        tap(app, "name.confirm", "the button that makes the folder")
        wait(app, "item.Inbox", "the new folder")

        // Rename inside the vault.
        wait(app, "item.Secret.txt", "the file").press(forDuration: 1.0)
        button(app, "Rename").tap()
        let rename = wait(app, "name.field", "the name field")
        waitForKeyboard(app)
        waitFor(rename, "value == 'Secret.txt'", "the old name is not in the field")
        rename.typeText("Diary")
        waitFor(rename, "value == 'Diary.txt'", "the new name was not typed as given")
        tap(app, "name.confirm", "Rename")
        wait(app, "item.Diary.txt", "the renamed file")
        waitGone(element(app, "item.Secret.txt"), "the old name")

        // Copy a file in from outside.
        goToBrowseHome(app)
        // The folder of ciphertext is not a place of its own.
        XCTAssertFalse(
            element(app, "home.location.Letters (encrypted files)").exists,
            "the vault's encrypted files are listed as a place")
        tap(app, SetupNames.ownFolder(app), "Ferry's own folder")
        // What is on disk is the vault's encrypted form, reached through the folder it is in.
        wait(app, "item.Letters", "the folder that holds the vault's encrypted files")
        wait(app, "item.Outside.txt", "the file outside").press(forDuration: 1.0)
        button(app, "Copy").tap()
        wait(app, "destination.picker", "the destination picker")
        tap(app, "destination.location.Letters", "the vault in the picker")
        tap(app, "destination.choose", "the button that copies here")
        waitGone(element(app, "destination.picker"), "the picker")

        goToBrowseHome(app)
        tap(app, "home.location.Letters", "the vault")
        wait(app, "item.Outside.txt", "the file copied into the vault")

        // Delete inside the vault, after being asked.
        let copied = element(app, "item.Outside.txt")
        copied.press(forDuration: 1.0)
        button(app, "Delete").tap()
        XCTAssertTrue(
            app.staticTexts["Delete “Outside.txt”?"].firstMatch.waitForExistence(timeout: FlowTestCase.patience),
            "nothing asked before deleting")
        let buttons = app.buttons.matching(NSPredicate(format: "label == %@", "Delete"))
        buttons.element(boundBy: buttons.count - 1).tap()
        waitGone(copied, "the deleted file")
        attach(app, "vault-with-files")

        // Lock it from the list of places.
        goToBrowseHome(app)
        wait(app, "home.location.Letters", "the vault").press(forDuration: 1.0)
        button(app, "Lock").tap()
        let row = element(app, "home.location.Letters")
        waitFor(row, "label CONTAINS 'locked'", "the vault does not say it is locked")

        // Locked, it shows nothing; tapping it leads to the unlock sheet,
        // and the sheet leads back in.
        row.tap()
        wait(app, "vault.unlock.password", "the unlock sheet, by itself")
        XCTAssertFalse(element(app, "item.Diary.txt").exists, "a locked vault shows a file")
        type(app, "vault.unlock.password", "not-the-password", "the password field")
        tap(app, "vault.unlock.confirm", "Unlock")
        wait(app, "vault.unlock.problem", "the refusal of a wrong password")
        let secret = element(app, "vault.unlock.password")
        secret.tap()
        secret.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 20) + Self.vaultPassword)
        tap(app, "vault.unlock.confirm", "Unlock")
        waitGone(element(app, "vault.unlock.confirm"), "the unlock sheet")
        attach(app, "vault-unlocked")
        wait(app, "item.Diary.txt", "the file, after unlocking")
        wait(app, "item.Inbox", "the folder, after unlocking")

        // Closing the app locks the vault. Opened again, the files are
        // there behind the password, with what was written in them.
        app.terminate()
        app = launch([])
        tap(app, "home.location.Letters", "the vault, after a relaunch")
        // Dismissed, the sheet leaves the locked vault with its own Unlock button.
        tap(app, "vault.unlock.cancel", "Cancel, on the unlock sheet")
        wait(app, "folder.locked", "the vault, locked by closing the app")
        tap(app, "folder.unlock", "Unlock")
        type(app, "vault.unlock.password", Self.vaultPassword, "the password field")
        tap(app, "vault.unlock.confirm", "Unlock")
        waitGone(element(app, "vault.unlock.confirm"), "the unlock sheet")
        attach(app, "vault-unlocked-after-relaunch")
        tap(app, "item.Diary.txt", "the file")
        wait(app, "viewer.text", "the text viewer")
        let page = element(app, "editor.text")
        XCTAssertTrue(page.waitForExistence(timeout: FlowTestCase.patience), "the text is missing")
        waitFor(page, "value CONTAINS 'Only the password opens this.'", "the file does not hold what was written")
        attach(app, "vault-reopened")
    }

    /// A vault made in the app as the other side of a sync: the files
    /// arrive encrypted, and are read back through the vault.
    func testAVaultIsASyncTarget() throws {
        var app = launch(["-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerrySheet", "create-vault"])
        createVault(app, named: "Safe")
        tap(app, "vault.created.done", "Done")
        waitGone(element(app, "vault.created.done"), "New Vault")

        // Relaunched, the vault is locked, and two folders with fifteen
        // files are seeded (`-FerrySyncSeed`).
        app.terminate()
        app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "fresh", "-FerrySyncs", "new"])
        tap(app, "newsync.hub", "the first question")
        tap(app, "syncpicker.location.UI Test From", "the seeded folder")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        tap(app, "newsync.target", "the second question")
        // The vault's encrypted files are not offered as a side: only the vault.
        XCTAssertFalse(element(app, "syncpicker.location.Safe (encrypted files)").exists)
        // A locked vault is unlocked from the picker, then chosen.
        tap(app, "syncpicker.locked.Safe", "the locked vault")
        type(app, "vault.unlock.password", Self.vaultPassword, "the password field")
        tap(app, "vault.unlock.confirm", "Unlock")
        // Unlocked, a vault opens like any place: all of it is chosen here.
        tap(app, "syncpicker.location.Safe", "the vault, unlocked")
        tap(app, "syncpicker.choose", "the button that chooses this folder")
        tap(app, "newsync.save", "Continue")

        wait(app, "plan.firstrun", "the first-run note")
        reach(app, "plan.approve", "Approve").tap()
        wait(app, "plan.result", "the run's result", timeout: 120)
        attach(app, "vault-sync-ran")

        // Read back through the vault.
        goToBrowseHome(app)
        tap(app, "home.location.Safe", "the vault")
        wait(app, "item.Readme.txt", "the file the sync encrypted")
        tap(app, "item.Letters", "the folder the sync encrypted")
        tap(app, "item.Letter 1.txt", "a letter")
        wait(app, "viewer.text", "the text viewer")
        let page = element(app, "editor.text")
        XCTAssertTrue(page.waitForExistence(timeout: FlowTestCase.patience), "the text is missing")
        waitFor(page, "value CONTAINS 'Letter 1, written for a test.'", "the letter was not decrypted")
    }
}

/// Names the app gives things, as the tests find them.
@MainActor
enum SetupNames {
    /// Ferry's own folder: "On My iPhone" or "On My iPad".
    static func ownFolder(_ app: XCUIApplication, prefix: String = "home.location.") -> String {
        let pad = prefix + "On My iPad"
        return app.descendants(matching: .any)[pad].firstMatch.waitForExistence(timeout: 3)
            ? pad : prefix + "On My iPhone"
    }
}

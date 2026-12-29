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
        pressForMenu(app, wait(app, "item.Secret.txt", "the file"))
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
        pressForMenu(app, wait(app, "item.Outside.txt", "the file outside"))
        button(app, "Copy").tap()
        wait(app, "destination.picker", "the destination picker")
        tap(app, "destination.locations", "Locations, in the picker")
        reach(app, "destination.location.Letters", "the vault in the picker").tap()
        tap(app, "destination.choose", "the button that copies here")
        waitGone(element(app, "destination.picker"), "the picker")

        goToBrowseHome(app)
        tap(app, "home.location.Letters", "the vault")
        wait(app, "item.Outside.txt", "the file copied into the vault")

        // Delete inside the vault, after being asked.
        let copied = element(app, "item.Outside.txt")
        pressForMenu(app, copied)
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
        // On an iPad the vault is still what the right side shows, and
        // tapping its row again asks nothing: Unlock is there instead.
        if UIDevice.current.userInterfaceIdiom == .pad,
            !element(app, "vault.unlock.password").waitForExistence(timeout: 5)
        {
            tap(app, "folder.unlock", "Unlock, in the locked vault")
        }
        wait(app, "vault.unlock.password", "the unlock sheet")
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
        tap(app, "newsync.hub.place.UI Test From", "the seeded folder")
        // A locked vault is unlocked from the list, then chosen.
        reach(app, "newsync.target.locked.Safe", "the locked vault").tap()
        // The vault's encrypted files are not offered as a side: only the vault.
        XCTAssertFalse(element(app, "newsync.target.place.Safe (encrypted files)").exists)
        type(app, "vault.unlock.password", Self.vaultPassword, "the password field")
        tap(app, "vault.unlock.confirm", "Unlock")
        // Unlocked, a vault is chosen like any place: all of it, here.
        reach(app, "newsync.target.place.Safe", "the vault, unlocked").tap()
        tap(app, "newsync.start", "Start Syncing")

        // It runs at once; nothing is asked.
        wait(app, "syncdetail", "the sync's own screen")
        wait(app, "syncdetail.lastrun", "the run's result", timeout: 120)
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

    /// SPEC §10.3: a vault met while browsing. A folder inside a location
    /// holds a real vault that Ferry has never been told about; its
    /// listing shows the signs, the folder says so, and Unlock adds the
    /// vault where it is and opens it. A wrong password adds nothing.
    func testAVaultMetWhileBrowsingIsUnlockedWhereItIs() throws {
        let app = launch(["-FerryWelcome", "skip", "-FerrySyncSeed", "vault"])
        go(app, to: "Browse")
        tap(app, "home.location.UI Test Holder", "the location that holds the vault's folder", timeout: 60)
        // In the listing above it, it is a folder like any other so far.
        tap(app, "item.Sealed", "the folder that is a vault")
        let card = wait(app, "vaulthere", "the card that says this folder is a vault")
        XCTAssertTrue(
            app.staticTexts["This folder is a Cryptomator vault"].waitForExistence(timeout: 10),
            "the card does not say what the folder is")
        XCTAssertTrue(element(app, "item.masterkey.cryptomator").exists, "the encrypted files are not listed")
        attach(app, "vault-here")
        _ = card

        // A wrong password says so, and the sheet closed without one adds nothing.
        tap(app, "vaulthere.unlock", "Unlock, on the card")
        wait(app, "vault.unlock.password", "the unlock sheet")
        type(app, "vault.unlock.password", "not-the-password", "the password field")
        tap(app, "vault.unlock.confirm", "Unlock")
        wait(app, "vault.unlock.problem", "the refusal of a wrong password")
        tap(app, "vault.unlock.cancel", "Cancel, on the unlock sheet")
        waitGone(element(app, "vault.unlock.confirm"), "the unlock sheet")
        let unlock = wait(app, "vaulthere.unlock", "Unlock, still on the card")
        waitFor(unlock, "label == 'Unlock'", "a vault was added though the password was wrong: \(unlock.label)")

        // The right one: the decrypted view, right there.
        unlock.tap()
        wait(app, "vault.unlock.password", "the unlock sheet, again")
        type(app, "vault.unlock.password", "made for a test, 27", "the password field")
        tap(app, "vault.unlock.confirm", "Unlock")
        wait(app, "item.Secret plans", "a decrypted name, in the vault", timeout: 60)
        XCTAssertFalse(element(app, "item.masterkey.cryptomator").exists, "the encrypted files are still shown")
        attach(app, "vault-here-unlocked")

        // The folder is now marked as a vault in the listing above it.
        go(app, to: "Browse")
        goToBrowseHome(app)
        tap(app, "home.location.UI Test Holder", "the location above the vault")
        wait(app, "item.Sealed", "the vault's folder")
        wait(app, "item.vaultmark", "the vault's mark on its folder")
        attach(app, "vault-here-marked")
    }
}

/// Names the app gives things, as the tests find them.
@MainActor
enum SetupNames {
    /// Ferry's own folder: "Ferry on My iPhone" or "Ferry on My iPad".
    static func ownFolder(_ app: XCUIApplication, prefix: String = "home.location.") -> String {
        let pad = prefix + "Ferry on My iPad"
        return app.descendants(matching: .any)[pad].firstMatch.waitForExistence(timeout: 3)
            ? pad : prefix + "Ferry on My iPhone"
    }
}

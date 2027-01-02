import XCTest

/// Settings › Backup and Restore from a Backup (SPEC §13): over the
/// stand-in core, and one whole round over the real one.
final class BackupFlowTests: FlowTestCase {
    private func preview(_ arguments: [String]) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryPicks", "folder"] + arguments)
    }

    /// Both switches begin on; passwords without a passphrase get one line
    /// and no refusal; the first copy is made as the folder is chosen.
    func testABackupWithPasswordsAndNoPassphraseIsMadeWithoutAQuestion() throws {
        let app = preview(["-FerryWelcome", "skip", "-FerrySettings", "backup"])
        wait(app, "backup.choose.icloud", "iCloud Drive as the place")
        attach(app, "backup-first")
        let passwords = reach(app, "backup.passwords", "Include Passwords")
        XCTAssertEqual(isOn(passwords), true)
        let protect = reach(app, "backup.protect", "Protect with a Passphrase")
        XCTAssertEqual(isOn(protect), true)
        reach(app, "backup.passphrase", "the passphrase's field")
        set(reach(app, "backup.protect", "Protect with a Passphrase"), on: false, "Protect with a Passphrase")
        wait(app, "backup.open-passwords", "the line about passwords anyone can use")
        reach(app, "backup.choose.icloud", "iCloud Drive").tap()
        reach(app, "backup.last", "when the last copy was made")
        XCTAssertFalse(element(app, "backup.problem").exists)
        attach(app, "backup-made")
    }

    /// The passphrase is typed twice, and only then can a copy be made.
    func testThePassphraseIsTypedTwice() throws {
        let app = preview(["-FerryWelcome", "skip", "-FerrySettings", "backup"])
        reach(app, "backup.choose.folder", "Choose a Folder").tap()
        let now = reach(app, "backup.now", "Back Up Now")
        XCTAssertFalse(now.isEnabled, "a copy could be made without the passphrase that was asked for")
        type(app, "backup.passphrase", "a boat for two", "the passphrase")
        type(app, "backup.passphrase.again", "a boat for two", "the passphrase again")
        attach(app, "backup-passphrase")
        reach(app, "backup.now", "Back Up Now").tap()
        reach(app, "backup.last", "when the last copy was made")
        reach(app, "backup.passphrase.change", "Change the Passphrase")
        XCTAssertFalse(element(app, "backup.passphrase").exists, "the passphrase is still on the screen")
    }

    /// A new phone: from Welcome through the file, its passphrase and what
    /// it holds, to the list of what is left, which is found again later.
    func testWelcomeRestoresABackupAndTheListIsFoundAgain() throws {
        let app = preview(["-FerryPreviewScenario", "fresh", "-FerryWelcome", "show"])
        wait(app, "welcome.restore", "Restore from a Backup")
        attach(app, "restore-welcome")
        tap(app, "welcome.restore", "Restore from a Backup")
        type(app, "restore.passphrase", "not this", "the passphrase's question")
        tap(app, "restore.open", "Open")
        wait(app, "restore.problem", "that the passphrase is wrong")
        // At the field's end, and not `retype`: what it holds is dots.
        let field = wait(app, "restore.passphrase", "the passphrase")
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.5)).tap()
        waitForKeyboard(app)
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 8) + "a boat for two")
        attach(app, "restore-passphrase")
        tap(app, "restore.open", "Open")
        wait(app, "restore.item.Attic server", "the server in the backup")
        attach(app, "restore-contents")
        tap(app, "restore.go", "Restore")
        wait(app, "restore.finished", "that everything is here")
        attach(app, "restore-left")
        reach(app, "left.waits.Pictures to the attic", "the sync that waits for its folder")
        tap(app, "restore.done", "Done")
        waitGone(element(app, "welcome.restore"), "Welcome")

        openSettings(app)
        reach(app, "settings.backup", "Backup").tap()
        tap(app, "backup.left", "what is left to do")
        reach(app, "left.do.Camera Pictures", "Choose Folder").tap()
        waitGone(element(app, "left.do.Camera Pictures"), "the folder that was chosen")
        reach(app, "left.do.Pictures to the attic", "Turn On").tap()
        waitGone(element(app, "left.do.Pictures to the attic"), "the sync that was turned on")
        attach(app, "restore-left-later")
    }

    /// A restored sync says on its own row that its folder is missing, and
    /// the button for it is right there.
    func testASyncWithoutItsFolderOffersToChooseIt() throws {
        let app = preview([
            "-FerryPreviewScenario", "fresh", "-FerryWelcome", "skip", "-FerrySheet", "restore",
        ])
        type(app, "restore.passphrase", "a boat for two", "the passphrase")
        tap(app, "restore.open", "Open")
        tap(app, "restore.go", "Restore")
        tap(app, "restore.done", "Done")
        waitGone(element(app, "restore.finished"), "the restore screen")
        goToSyncsHome(app)
        let button = wait(app, "syncs.choose-folder.Pictures to the attic", "Choose Folder on the sync's row")
        attach(app, "sync-without-folder")
        button.tap()
        waitGone(element(app, "syncs.choose-folder.Pictures to the attic"), "Choose Folder, once it is chosen")
    }

    /// The whole round over the real core: a setup is backed up, Ferry is
    /// emptied as on a new phone, the backup brings the setup back, and the
    /// sync's first run between two folders that differ deletes nothing.
    func testAfterAWipeTheBackupBringsTheSyncBackAndItsFirstRunDeletesNothing() throws {
        var app = launch([
            "-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerrySyncSeed", "backup", "-FerryPicks", "backups",
            "-FerrySettings", "backup",
        ])
        set(reach(app, "backup.protect", "Protect with a Passphrase"), on: false, "Protect with a Passphrase")
        reach(app, "backup.choose.folder", "Choose a Folder").tap()
        reach(app, "backup.last", "when the last copy was made")
        XCTAssertFalse(element(app, "backup.problem").exists)
        app.terminate()

        app = launch([
            "-FerryFreshStart", "YES", "-FerryWelcome", "show", "-FerrySyncSeed", "wiped", "-FerryPicks", "folder",
        ])
        tap(app, "welcome.restore", "Restore from a Backup")
        wait(app, "restore.item.UI Test Kept", "the sync in the backup")
        attach(app, "restore-real-contents")
        tap(app, "restore.go", "Restore")
        wait(app, "restore.finished", "that everything is here")
        // The folder in Ferry's own was found again without a question.
        XCTAssertFalse(element(app, "left.do.UI Test From").exists)
        reach(app, "left.do.UI Test To", "Choose Folder").tap()
        reach(app, "left.do.UI Test Kept", "Turn On").tap()
        waitGone(element(app, "left.do.UI Test Kept"), "the sync that was turned on")
        tap(app, "restore.done", "Done")
        waitGone(element(app, "welcome.restore"), "Welcome")

        goToSyncsHome(app)
        tap(app, "syncs.run.UI Test Kept", "Sync Now")
        waitFor(
            wait(app, "syncs.status.UI Test Kept", "the sync's state"), "label CONTAINS 'Up to date'",
            "the sync did not end well")
        attach(app, "restore-real-synced")
        for place in ["UI Test From", "UI Test To"] {
            goToBrowseHome(app)
            tap(app, "home.location.\(place)", "the folder \(place)")
            for name in ["Both", "Only in Ferry", "Only in Picked"] {
                wait(app, "item.\(name).txt", "\(name).txt in \(place)")
            }
        }
    }
}

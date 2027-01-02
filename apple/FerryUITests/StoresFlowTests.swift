import Darwin
import XCTest

/// A server added from Add Location and browsed, end to end over the **real
/// core** and the local test stores (`make stores-up`): WebDAV on 18080, S3
/// on 19000, SMB on 11445. Each test is skipped, saying so, when its store
/// is not running. The credentials are the published test ones of
/// `scripts/stores/env.sh`; they open nothing but those containers.
final class StoresFlowTests: FlowTestCase {
    private static let secret = "ferry-test-secret"

    private func listening(on port: UInt16) -> Bool {
        let descriptor = socket(AF_INET, SOCK_STREAM, 0)
        guard descriptor >= 0 else { return false }
        defer { close(descriptor) }
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        return withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) == 0
            }
        }
    }

    private func addLocation(kind: String) -> XCUIApplication {
        let app = launch(["-FerryFreshStart", "YES", "-FerryWelcome", "skip", "-FerrySheet", "add-connection"])
        // Below the fold: the places on this device come first.
        reach(app, "connection.kind.\(kind)", "the kind of server").tap()
        return app
    }

    /// Test, then Add, then the location's folder in Browse.
    private func testAndAdd(_ app: XCUIApplication, named name: String) {
        type(app, "connection.form.name", name, "the name")
        reach(app, "connection.form.test", "Test Connection").tap()
        _ = reach(app, "connection.report.ok", "the passed test")
        attach(app, "\(name)-tested")
        let add = wait(app, "connection.form.save", "Add")
        waitFor(add, "isEnabled == true", "a connection that passed its test cannot be added")
        tapStill(add)
    }

    /// In the new location: a folder is made, seen, and removed again, so
    /// the store is left as it was found.
    private func makeAndRemoveAFolder(_ app: XCUIApplication, in location: String, keepsEmptyFolders: Bool = true) {
        goToBrowseHome(app)
        tap(app, "home.location.\(location)", "the new location")
        wait(app, "folder.menu", "the folder's menu")
        let name = "ui-test-\(Int(Date().timeIntervalSince1970))"
        tap(app, "folder.menu", "the folder's menu")
        button(app, "New Folder").tap()
        let field = wait(app, "name.field", "the name field")
        waitForKeyboard(app)
        field.typeText(name)
        waitFor(field, "value == '\(name)'", "the name was not typed as given")
        tap(app, "name.confirm", "the button that makes the folder")
        if !keepsEmptyFolders {
            // The new folder opens, saying why it is not listed yet; a
            // file put in it brings it into being.
            wait(app, "folder.empty", "the new folder, opened because the store would not list it")
            attach(app, "\(location)-new-folder")
            newTextFile(app, named: "Note", saying: "In a bucket.")
            wait(app, "item.Note.txt", "the file in the new folder")
            goBack(app)
        }
        let row = reach(app, "item.\(name)", "the new folder, listed by the server")
        attach(app, "\(location)-browsed")
        pressForMenu(app, row)
        button(app, "Delete").tap()
        XCTAssertTrue(
            app.staticTexts["Delete “\(name)”?"].firstMatch.appears(),
            "nothing asked before deleting")
        let buttons = app.buttons.matching(NSPredicate(format: "label == %@", "Delete"))
        buttons.element(boundBy: buttons.count - 1).tap()
        waitGone(row, "the deleted folder")
    }

    func testAWebDAVServerIsAddedAndBrowsed() throws {
        try XCTSkipUnless(listening(on: 18080), "SKIPPED: no WebDAV server on 127.0.0.1:18080. Run make stores-up.")
        let app = addLocation(kind: "webdav")
        type(app, "connection.webdav.url", "http://127.0.0.1:18080", "the address")
        type(app, "connection.webdav.user", "ferry", "the user name")
        type(app, "connection.webdav.password", Self.secret, "the password")
        // An address that is not encrypted is said to be, before anything is sent.
        _ = reach(app, "connection.webdav.http-warning", "the warning about http://")
        testAndAdd(app, named: "Test WebDAV")
        // And asked about once more before the password is kept for it.
        button(app, "Save Anyway").tap()
        waitGone(element(app, "connection.form.save"), "the form")
        makeAndRemoveAFolder(app, in: "Test WebDAV")
    }

    /// A computer over SSH: the form, its real fingerprint, a folder made
    /// and removed on it, and a terminal there.
    func testAComputerOverSSHIsAddedBrowsedAndItsTerminalUsed() throws {
        try XCTSkipUnless(listening(on: 11022), "SKIPPED: no SSH server on 127.0.0.1:11022. Run make stores-up.")
        let app = addLocation(kind: "ssh")
        type(app, "connection.ssh.host", "ferry@127.0.0.1:11022\n", "the address")
        type(app, "connection.ssh.password", Self.secret, "the password")
        type(app, "connection.form.name", "Test SSH", "the name")
        tap(app, "connection.form.save", "Add")
        wait(app, "host-key.fingerprint", "the computer's fingerprint")
        tap(app, "host-key.trust", "Connect")
        waitGone(element(app, "connection.form.save"), "the form")
        makeAndRemoveAFolder(app, in: "Test SSH")

        tap(app, "folder.menu", "the folder's menu")
        button(app, "Open Terminal Here").tap()
        let terminal = wait(app, "terminal.screen", "the terminal")
        func shows(_ text: String) {
            eventually("the terminal does not show \(text)") {
                ((try? terminal.snapshot())?.value as? String)?.contains(text) == true
            }
        }
        shows("$")
        terminal.typeText("ls --color /\n")
        shows("usr")
        attach(app, "ssh-live-terminal")
        // (A test is given the first 512 letters of a value, no more.)
        terminal.typeText("clear; echo in-$((40 + 2))\n")
        shows("in-42")
        terminal.typeText("exit\n")
        wait(app, "terminal.ended", "why it ended")
        tap(app, "terminal.ended.close", "Close")
        wait(app, "folder.menu", "the folder again")
    }

    /// A computer that gives a terminal and no files: said on the form,
    /// added in one tap, and its folder's screen leads to the terminal.
    func testAComputerWithoutFilesIsAddedForItsTerminal() throws {
        try XCTSkipUnless(listening(on: 11028), "SKIPPED: no SSH server on 127.0.0.1:11028. Run make stores-up.")
        let app = addLocation(kind: "ssh")
        type(app, "connection.ssh.host", "ferry@127.0.0.1:11028\n", "the address")
        type(app, "connection.ssh.password", Self.secret, "the password")
        type(app, "connection.form.name", "Test Router", "the name")
        tap(app, "connection.form.save", "Add")
        wait(app, "host-key.fingerprint", "the computer's fingerprint")
        tap(app, "host-key.trust", "Connect")
        let add = reach(app, "connection.form.save-later", "Add It for the Terminal")
        attach(app, "ssh-no-files-form")
        tapStill(add)
        waitGone(element(app, "connection.form.save"), "the form")
        if !element(app, "list.terminal").appears(within: 5) {
            goToBrowseHome(app)
            tap(app, "home.location.Test Router", "the new location")
        }
        wait(app, "list.terminal", "Open Terminal")
        attach(app, "ssh-no-files")
        tap(app, "list.terminal", "Open Terminal")
        let terminal = wait(app, "terminal.screen", "the terminal")
        eventually("the terminal has no prompt") {
            ((try? terminal.snapshot())?.value as? String)?.contains("$") == true
        }
    }

    func testAnS3BucketIsAddedAndBrowsed() throws {
        try XCTSkipUnless(listening(on: 19000), "SKIPPED: no S3 server on 127.0.0.1:19000. Run make stores-up.")
        let app = addLocation(kind: "s3")
        type(app, "connection.s3.endpoint", "http://127.0.0.1:19000", "the endpoint")
        type(app, "connection.s3.region", "us-east-1", "the region")
        type(app, "connection.s3.bucket", "ferry-test", "the bucket")
        type(app, "connection.s3.access-key", "ferry", "the access key")
        type(app, "connection.s3.secret", Self.secret, "the secret key")
        testAndAdd(app, named: "Test S3")
        waitGone(element(app, "connection.form.save"), "the form")
        // S3 has no folders of its own: one exists while something is in it (SPEC §8).
        makeAndRemoveAFolder(app, in: "Test S3", keepsEmptyFolders: false)
    }

    func testAnSMBShareIsAddedAndBrowsed() throws {
        try XCTSkipUnless(listening(on: 11445), "SKIPPED: no SMB server on 127.0.0.1:11445. Run make stores-up.")
        let app = addLocation(kind: "smb")
        type(app, "connection.smb.host", "127.0.0.1", "the address")
        retype(app, "connection.smb.port", "11445", "the port")
        type(app, "connection.smb.user", "ferry", "the user name")
        type(app, "connection.smb.password", Self.secret, "the password")
        type(app, "connection.form.name", "Test SMB", "the name")
        reach(app, "connection.form.test", "Test Connection").tap()
        // The server lists its shares; one is chosen, and the test passes with it.
        _ = reach(app, "connection.report.ok", "the passed test of the whole server")
        reach(app, "connection.smb.shares", "All Shares or One Share").tap()
        button(app, "One Share").tap()
        reach(app, "connection.smb.share.ferry", "the share the server offered").tap()
        // The result is above the shares. Looked for downwards first, it is
        // never come back to: the caret in the name field blinks, so the
        // form never looks as if it had stopped moving.
        app.swipeDown()
        _ = reach(app, "connection.report.ok", "the passed test")
        attach(app, "Test SMB-tested")
        let add = wait(app, "connection.form.save", "Add")
        waitFor(add, "isEnabled == true", "a connection that passed its test cannot be added")
        tapStill(add)
        waitGone(element(app, "connection.form.save"), "the form")
        makeAndRemoveAFolder(app, in: "Test SMB")
    }

    /// All of the server's shares in one location, over the real core.
    func testAllOfAnSMBServersSharesAreAddedAndBrowsed() throws {
        try XCTSkipUnless(listening(on: 11445), "SKIPPED: no SMB server on 127.0.0.1:11445. Run make stores-up.")
        let app = addLocation(kind: "smb")
        type(app, "connection.smb.host", "127.0.0.1", "the address")
        retype(app, "connection.smb.port", "11445", "the port")
        type(app, "connection.smb.user", "ferry", "the user name")
        type(app, "connection.smb.password", Self.secret, "the password")
        testAndAdd(app, named: "Test Server")
        waitGone(element(app, "connection.form.save"), "the form")
        goToBrowseHome(app)
        tap(app, "home.location.Test Server", "the new location")
        wait(app, "item.ferry", "a share the account can open")
        wait(app, "item.ferry-ro", "another")
        XCTAssertFalse(element(app, "item.ferry-locked").exists, "a share the account cannot open is listed")
        attach(app, "Test Server-shares")
        tap(app, "folder.menu", "the folder's menu")
        XCTAssertTrue(app.buttons["Select"].firstMatch.appears())
        XCTAssertFalse(
            app.buttons.matching(NSPredicate(format: "label == 'New Folder'")).allElementsBoundByIndex
                .contains { $0.isHittable }, "a folder can be made beside the shares")
    }
}

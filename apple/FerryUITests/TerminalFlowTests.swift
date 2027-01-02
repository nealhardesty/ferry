import XCTest

/// A computer over SSH and its terminal (SPEC §16.2), over the stand-in core
/// and its stand-in shell: what the screens do, not what a computer does.
final class TerminalFlowTests: FlowTestCase {
    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    private func start(_ more: [String] = []) -> XCUIApplication {
        launch(["-FerryPreviewCore", "YES", "-FerryPreviewScenario", "ssh", "-FerryWelcome", "skip"] + more)
    }

    /// Opens the terminal of a location from its menu in Browse.
    private func openTerminal(_ app: XCUIApplication, _ location: String = "Mac mini") {
        let row = reach(app, "home.location.\(location)", "the location \(location)")
        let item = app.buttons["Open Terminal"].firstMatch
        for _ in 0..<3 where !item.exists {
            tapStill(row, for: 1.0)
            if item.appears(within: 8) { break }
        }
        button(app, "Open Terminal").tap()
        wait(app, "terminal.screen", "the terminal")
    }

    private func screen(_ app: XCUIApplication, _ holds: String, _ what: String, line: UInt = #line) {
        let terminal = element(app, "terminal.screen")
        eventually("\(what) is not on the screen", line: line) {
            ((try? terminal.snapshot())?.value as? String)?.contains(holds) == true
        }
    }

    private func enter(_ app: XCUIApplication, _ command: String) {
        element(app, "terminal.screen").typeText(command + "\n")
    }

    private func choose(_ app: XCUIApplication, _ item: String) {
        tap(app, "terminal.menu", "the terminal's menu")
        button(app, item).tap()
    }

    /// Address, password, the fingerprint once, and the location is there.
    func testAComputerIsAddedOnceItsFingerprintIsAccepted() {
        let app = start(["-FerrySheet", "add-connection"])
        reach(app, "connection.kind.ssh", "Computer over SSH, among the kinds").tap()
        type(app, "connection.ssh.host", "sam@mac-mini.local\n", "the address")
        waitFor(
            reach(app, "connection.ssh.user", "the user name"), "value == 'sam'",
            "the user name was not taken from the address")
        type(app, "connection.ssh.password", "sample", "the password")
        attach(app, "ssh-form")
        reach(app, "connection.form.save", "Add").tap()

        let print = wait(app, "host-key.fingerprint", "the fingerprint")
        XCTAssertTrue(print.label.contains("SHA") || print.label.count > 20, print.label)
        attach(app, "ssh-fingerprint")
        tap(app, "host-key.trust", "Connect")
        waitGone(element(app, "host-key.trust"), "the fingerprint's sheet")
        waitGone(element(app, "connection.ssh.host"), "the form, once the location is added")
    }

    /// A changed fingerprint: both are shown, and Connect is not offered
    /// before the person says that they know why.
    func testAChangedFingerprintStopsTheTerminal() {
        let app = start()
        openTerminal(app, "Rebuilt")
        tap(app, "terminal.ended.compare", "Compare Fingerprints")
        wait(app, "host-key.known", "the fingerprint of before")
        wait(app, "host-key.fingerprint", "the fingerprint of now")
        attach(app, "ssh-fingerprint-changed")
        XCTAssertFalse(element(app, "host-key.trust").isEnabled, "offered before it was compared")
        set(app.switches["host-key.compared"].firstMatch, on: true, "I know why it changed")
        tap(app, "host-key.trust", "Connect")
        waitGone(element(app, "host-key.trust"), "the fingerprint's sheet")
    }

    func testAKeyIsMadeAndItsPublicHalfCanBeCopied() {
        let app = start(["-FerrySheet", "add-connection"])
        reach(app, "connection.kind.ssh", "Computer over SSH").tap()
        type(app, "connection.ssh.host", "sam@mac-mini.local\n", "the address")
        reach(app, "connection.ssh.sign-in", "how to sign in").tap()
        button(app, "Key").tap()
        reach(app, "connection.ssh.key.make", "Make a New Key").tap()
        _ = reach(app, "ssh.public-key", "the public half")
        _ = reach(app, "ssh.public-key.line", "the line that adds it")
        attach(app, "ssh-key-made")
        XCTAssertFalse(app.debugDescription.contains("PRIVATE KEY"), "the private half is on the screen")
    }

    /// Typed, answered, control, a paste looked at first, and the end.
    func testATerminalIsUsedAndEnds() {
        let app = start()
        openTerminal(app)
        screen(app, "sam@mac-mini", "the prompt")
        enter(app, "echo hello")
        screen(app, "\nhello", "the answer")
        attach(app, "terminal")

        tap(app, "terminal.key.control", "ctrl")
        waitFor(element(app, "terminal.key.control"), "value == 'For the next key'", "ctrl is not held")
        element(app, "terminal.screen").typeText("a")
        screen(app, "^A", "Control-A")
        waitFor(element(app, "terminal.key.control"), "value == 'Off'", "ctrl is still held")
        tap(app, "terminal.key.esc", "esc")
        screen(app, "^[", "Escape")
        element(app, "terminal.screen").typeText("\n")

        enter(app, "link")
        enter(app, "drop")
        wait(app, "terminal.ended", "why it ended")
        attach(app, "terminal-ended")
        XCTAssertFalse(app.tabBars.firstMatch.isHittable, "the tab bar takes room from the terminal")
        screen(app, "hello", "what was there before")
        tap(app, "terminal.ended.again", "Connect Again")
        waitGone(element(app, "terminal.ended"), "the line that says it ended")
        enter(app, "echo again")
        screen(app, "\nagain", "the answer after connecting again")
    }

    func testGoingBackLeavesTheTerminalRunningAndCloseEndsIt() {
        let app = start()
        openTerminal(app)
        screen(app, "sam@mac-mini", "the prompt")
        enter(app, "echo kept")
        screen(app, "\nkept", "the answer")
        goBack(app)
        waitGone(element(app, "terminal.screen"), "the terminal")
        goToBrowseHome(app)
        openTerminal(app)
        screen(app, "\nkept", "what was there")
        choose(app, "Close Terminal")
        button(app, "Close Terminal").tap()
        waitGone(element(app, "terminal.screen"), "the terminal")
    }

    /// A computer with tmux: the session that was left is gone on with, a
    /// finger scrolls back in it, and it lives through a lost connection.
    func testATerminalGoesOnInTmux() {
        let app = start()
        openTerminal(app, "Studio")
        screen(app, "step 41 of 96", "what the session had on the screen")
        waitFor(element(app, "terminal.carrier"), "label == 'tmux · build'", "the session's name is not shown")
        attach(app, "terminal-tmux")
        element(app, "terminal.screen").swipeDown()
        screen(app, "lines back", "what a finger scrolled")

        enter(app, "drop")
        wait(app, "terminal.reconnecting", "the line that says it connects again")
        attach(app, "terminal-reconnecting")
        waitGone(element(app, "terminal.reconnecting"), "the line, once it is connected")
        screen(app, "step 41 of 96", "the same session")
        enter(app, "away")
        tap(app, "terminal.reconnecting.now", "Connect Now")
        waitGone(element(app, "terminal.reconnecting"), "the line, once it is connected")
        enter(app, "echo on")
        screen(app, "\non", "the answer")
    }

    /// Switched, made, left and ended, from the terminal's menu.
    func testTmuxSessionsInTheMenu() {
        let app = start()
        openTerminal(app, "Studio")
        screen(app, "step 41 of 96", "the session that was left")
        choose(app, "Sessions…")
        wait(app, "terminal.session.build", "the session that is shown")
        attach(app, "terminal-sessions")
        tap(app, "terminal.session.logs", "another session")
        screen(app, "tail -f", "the other session")
        waitFor(element(app, "terminal.carrier"), "label == 'tmux · logs'", "the other name is not shown")

        choose(app, "New Session")
        waitFor(element(app, "terminal.carrier"), "label == 'tmux · ferry'", "no new session")
        tap(app, "terminal.menu", "the terminal's menu")
        _ = button(app, "End Session…")
        attach(app, "terminal-tmux-menu")
        button(app, "End Session…").tap()
        tap(app, "terminal.end.confirm", "End Session")
        wait(app, "terminal.ended", "the end")
        tap(app, "terminal.ended.close", "Close")
        waitGone(element(app, "terminal.screen"), "the terminal")
        goBack(app)

        // Left, it is there again.
        openTerminal(app, "Studio")
        screen(app, "step 41 of 96", "the session that was left")
        choose(app, "Leave It Running")
        waitGone(element(app, "terminal.screen"), "the terminal")
        goBack(app)
        openTerminal(app, "Studio")
        screen(app, "step 41 of 96", "the session once more")
    }

    func testTmuxAtTheLargestText() {
        let app = start(["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"])
        openTerminal(app, "Studio")
        screen(app, "step 41", "the session")
        enter(app, "away")
        wait(app, "terminal.reconnecting.now", "Connect Now")
        attach(app, "terminal-reconnecting-largest-text")
        tap(app, "terminal.reconnecting.now", "Connect Now")
        waitGone(element(app, "terminal.reconnecting"), "the line, once it is connected")
        choose(app, "Sessions…")
        wait(app, "terminal.session.build", "the session that is shown")
        attach(app, "terminal-sessions-largest-text")
        tap(app, "terminal.sessions.done", "Done")
    }

    /// No word from the computer: one line, and the session goes on.
    func testSilenceIsALineAndNotTheEnd() {
        let app = start()
        openTerminal(app)
        screen(app, "sam@mac-mini", "the prompt")
        enter(app, "quiet")
        wait(app, "terminal.waiting", "the line that says nothing is heard")
        attach(app, "terminal-waiting")
        XCTAssertFalse(element(app, "terminal.ended").exists)
        enter(app, "echo back")
        screen(app, "\nback", "the answer")
        waitGone(element(app, "terminal.waiting"), "the line, once the computer is heard")
    }

    /// From a folder's menu, in the same pane, with the way back to it.
    func testOpenTerminalHereFromAFolder() {
        let app = start(["-FerryBrowse", "11:"])
        tap(app, "folder.menu", "the folder's menu", timeout: 120)
        button(app, "Open Terminal Here").tap()
        wait(app, "terminal.screen", "the terminal")
        screen(app, "sam@mac-mini", "the prompt")
        attach(app, "terminal-here")
        goBack(app)
        wait(app, "folder.menu", "the folder again")
    }

    /// A folder and its terminal side by side; turned, the computer hears of
    /// the new size.
    func testAFolderAndATerminalSideBySide() {
        let app = start(["-FerryBrowse", "11:"])
        tap(app, "folder.menu", "the folder's menu", timeout: 120)
        button(app, "Open Terminal Here").tap()
        wait(app, "terminal.screen", "the terminal")
        screen(app, "sam@mac-mini", "the prompt")
        enter(app, "size")
        screen(app, " by ", "its size")
        let before = size(app)
        choose(app, "Show Two Panes")
        wait(app, "pane.second", "the second pane")
        attach(app, "terminal-two-panes")
        XCUIDevice.shared.orientation = .landscapeLeft
        eventually("the computer was not told of the new size") {
            tapStill(element(app, "terminal.screen"))
            enter(app, "size")
            return size(app) != before && size(app) != nil
        }
        attach(app, "terminal-two-panes-turned")
        XCUIDevice.shared.orientation = .portrait
    }

    /// The last "80 by 24" on the screen.
    private func size(_ app: XCUIApplication) -> String? {
        let text = (try? element(app, "terminal.screen").snapshot())?.value as? String ?? ""
        return text.split(separator: "\n").last { $0.contains(" by ") }.map(String.init)
    }

    /// At the largest text there is still a terminal to be seen, and every
    /// step can be taken. (`XCUIDevice.appearance` changes nothing that is
    /// on the screen on iOS 27.3: for dark pictures the simulator is set by
    /// `xcrun simctl ui ‹device› appearance dark` before the run.)
    func testTheTerminalAtTheLargestText() {
        let app = start(["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"])
        openTerminal(app)
        screen(app, "mac-mini", "the prompt")
        enter(app, "ls")
        attach(app, "terminal-largest-text")
        enter(app, "drop")
        wait(app, "terminal.ended", "why it ended")
        attach(app, "terminal-ended-largest-text")
        tap(app, "terminal.ended.again", "Connect Again")
        waitGone(element(app, "terminal.ended"), "the line that says it ended")
    }

    /// Only a computer over SSH has one.
    func testAFileServerOffersNoTerminal() {
        let app = start(["-FerryBrowse", "1:"])
        tap(app, "folder.menu", "the folder's menu", timeout: 120)
        button(app, "Select")
        XCTAssertFalse(app.buttons["Open Terminal Here"].exists)
    }

    // MARK: Files in another way

    /// A computer no longer gives its files as before: its folder says so
    /// and leads on in one tap, and the connection then says how.
    func testTheOtherWayToTheFilesIsOfferedInTheFolder() {
        let app = start()
        reach(app, "home.location.Old NAS", "the location").tap()
        wait(app, "list.error", "why there are no files")
        XCTAssertFalse(app.staticTexts["Synced 3 hours ago"].exists, "a run that failed is called a sync")
        attach(app, "ssh-other-way-folder")
        tap(app, "other-way", "Use the Other Way")
        waitGone(element(app, "list.error"), "the error, once the other way is taken")
        wait(app, "item.Drawings", "a folder of the computer")
    }

    func testTheOtherWayToTheFilesIsOfferedInTheDetails() {
        let app = start(["-FerrySettings", "connection:32"])
        let files = reach(app, "connection.detail.files", "the line about the files")
        eventually("the details do not say what has changed") { files.label.contains("no longer gives") }
        attach(app, "ssh-other-way-details")
        tapStill(reach(app, "other-way", "Use the Other Way"))
        eventually("the details do not say how the files are reached") {
            self.element(app, "connection.detail.files").label.contains("own commands")
        }
        attach(app, "ssh-files-details")
    }

    /// A sync that stopped for it goes on as a first run, which asks.
    func testTheOtherWayToTheFilesIsOfferedInTheSync() {
        let app = start(["-FerrySyncs", "9"])
        wait(app, "syncdetail.other-way", "why the sync stopped")
        attach(app, "ssh-other-way-sync")
        tap(app, "other-way", "Use the Other Way")
        wait(app, "syncdetail.review", "Review Changes", timeout: 30)
        XCTAssertFalse(element(app, "other-way").exists, "it is still offered")
        attach(app, "ssh-other-way-review")
    }
}

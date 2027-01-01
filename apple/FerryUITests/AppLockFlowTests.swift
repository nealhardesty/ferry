import XCTest

/// The app lock with a PIN of Ferry's own (SPEC §14.3), end to end over the
/// stand-in core and a stand-in device with a passcode and no Face ID
/// (`-FerryBiometrics none`): the simulator has no passcode to ask for.
/// The rules themselves, the waits included, are `AppLockTests`.
final class AppLockFlowTests: FlowTestCase {
    private func typePin(_ app: XCUIApplication, _ pin: String, file: StaticString = #filePath, line: UInt = #line) {
        for digit in pin {
            tap(app, "pin.key.\(digit)", "the \(digit) key", file: file, line: line)
        }
    }

    /// Leaves Ferry and comes back, as a person does: with the lock set to
    /// "immediately" that is what locks it.
    private func leaveAndReturn(_ app: XCUIApplication) {
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: FlowTestCase.patience), "Ferry did not leave")
        app.activate()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: FlowTestCase.patience), "Ferry did not return")
    }

    /// The lock is switched on, a PIN is set after the warning that there is
    /// no reset, Ferry locks when left, a wrong PIN is refused, the right
    /// one opens it, and five wrong ones bring the wait.
    func testAPinLocksFerryRefusesAWrongOneAndMakesAGuesserWait() throws {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryWelcome", "skip", "-FerrySettings", "security", "-FerryBiometrics",
            "none",
        ])
        let toggle = wait(app, "settings.security.app-lock", "App Lock switch")
        turnOn(toggle, "App Lock did not switch on")

        // A first PIN: the warning, then the PIN twice.
        tap(app, "settings.security.pin.adopt", "Use a Ferry PIN")
        wait(app, "pin.no-reset", "the warning that there is no reset")
        attach(app, "pin-warning")
        reach(app, "pin.continue", "Choose a PIN").tap()
        wait(app, "pin.prompt", "the keypad")
        typePin(app, "246810")
        tap(app, "pin.next", "Next")
        waitFor(element(app, "pin.dots"), "value BEGINSWITH '0'", "the second entry did not start empty")
        typePin(app, "246810")
        tap(app, "pin.next", "Set the PIN")
        waitGone(element(app, "pin.sheet"), "the PIN sheet")
        let fallback = wait(app, "settings.security.fallback", "what stands behind the lock")
        waitFor(fallback, "label CONTAINS 'PIN' OR value CONTAINS 'PIN'", "the PIN is not in force")

        // Left and come back to: locked, with Ferry's keypad and no system prompt.
        leaveAndReturn(app)
        wait(app, "lock.pin.unlock", "the lock screen's keypad")
        attach(app, "locked-with-pin")
        XCTAssertFalse(element(app, "settings.security.app-lock").isHittable, "Settings can be used behind the lock")

        // One wrong PIN: said, and still locked.
        typePin(app, "111111")
        tap(app, "lock.pin.unlock", "Unlock")
        let problem = wait(app, "lock.problem", "that the PIN was wrong")
        XCTAssertTrue(problem.label.contains("4 more tries"), "it said: \(problem.label)")

        // The right one opens Ferry where it was left.
        typePin(app, "246810")
        tap(app, "lock.pin.unlock", "Unlock")
        waitGone(element(app, "lock.screen"), "the lock screen")
        waitHittable(wait(app, "settings.security.app-lock", "Settings"), "Settings, after unlocking")

        // Five wrong ones: the keypad stops and says for how long.
        leaveAndReturn(app)
        wait(app, "lock.pin.unlock", "the lock screen's keypad")
        for _ in 0..<5 {
            typePin(app, "000000")
            tap(app, "lock.pin.unlock", "Unlock")
            waitFor(element(app, "pin.dots"), "value BEGINSWITH '0'", "the try was not taken")
        }
        wait(app, "pin.waiting", "the wait after five wrong tries")
        waitFor(element(app, "pin.key.1"), "isEnabled == false", "the keypad still takes digits during the wait")
        attach(app, "pin-waiting")
        XCTAssertTrue(element(app, "lock.screen").exists)
    }

    /// A terminal is behind the lock like everything else: covered, and no
    /// key reaches it. Unlocked, it is as it was left.
    func testTheLockCoversATerminal() {
        let app = launch([
            "-FerryPreviewCore", "YES", "-FerryPreviewScenario", "ssh", "-FerryWelcome", "skip", "-FerrySettings",
            "security", "-FerryBiometrics", "none",
        ])
        turnOn(wait(app, "settings.security.app-lock", "App Lock switch"), "App Lock did not switch on")
        tap(app, "settings.security.pin.adopt", "Use a Ferry PIN")
        reach(app, "pin.continue", "Choose a PIN").tap()
        wait(app, "pin.prompt", "the keypad")
        for what in ["Next", "Set the PIN"] {
            waitFor(element(app, "pin.dots"), "value BEGINSWITH '0'", "the entry did not start empty")
            typePin(app, "246810")
            tap(app, "pin.next", what)
        }
        waitGone(element(app, "pin.sheet"), "the PIN sheet")

        if !element(app, "settings.done").exists { goBack(app) }
        tap(app, "settings.done", "Done")
        waitGone(element(app, "settings.done"), "Settings")
        goToBrowseHome(app)
        tap(app, "home.location.Mac mini", "the computer")
        tap(app, "folder.menu", "the folder's menu")
        button(app, "Open Terminal Here").tap()
        let terminal = wait(app, "terminal.screen", "the terminal")
        func shows(_ text: String) -> Bool {
            ((try? terminal.snapshot())?.value as? String)?.contains(text) == true
        }
        eventually("no prompt") { shows("sam@mac-mini") }
        terminal.typeText("echo hidden\n")
        eventually("no answer") { shows("\nhidden") }

        leaveAndReturn(app)
        wait(app, "lock.pin.unlock", "the lock screen's keypad")
        attach(app, "terminal-locked")
        XCTAssertFalse(app.keyboards.firstMatch.exists, "the keyboard is up over the lock")
        XCTAssertFalse(terminal.exists && terminal.isHittable, "the terminal can be used behind the lock")
        typePin(app, "246810")
        tap(app, "lock.pin.unlock", "Unlock")
        waitGone(element(app, "lock.screen"), "the lock screen")
        eventually("the terminal is not as it was left") { shows("\nhidden") }
    }
}

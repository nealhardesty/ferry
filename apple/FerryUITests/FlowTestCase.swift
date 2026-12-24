import XCTest

/// What the interface tests share: launching, finding things by their
/// identifiers, and waiting for them. Nothing here sleeps; every step waits
/// for what it needs, for as long as a slow machine may take.
@MainActor
class FlowTestCase: XCTestCase {
    /// How long anything may take to appear. Generous: a hosted runner is
    /// several times slower than a laptop, and a first launch slower again.
    static let patience: TimeInterval = 40

    override func setUp() {
        continueAfterFailure = false
    }

    func launch(_ arguments: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = arguments
        app.launch()
        return app
    }

    func element(_ app: XCUIApplication, _ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    @discardableResult
    func wait(
        _ app: XCUIApplication, _ identifier: String, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        if !found.waitForExistence(timeout: timeout) {
            // What was on screen instead goes to the log.
            print(app.debugDescription)
            XCTFail("\(what) (\(identifier)) is missing", file: file, line: line)
        }
        return found
    }

    func waitGone(
        _ element: XCUIElement, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        XCTAssertTrue(element.waitForNonExistence(timeout: timeout), "\(what) is still there", file: file, line: line)
    }

    /// Waits until an element can be tapped, then taps it. An element exists
    /// a moment before a sheet has finished arriving; a tap then lands on
    /// nothing.
    func tap(
        _ app: XCUIApplication, _ identifier: String, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        let found = wait(app, identifier, what, timeout: timeout, file: file, line: line)
        waitHittable(found, what, file: file, line: line)
        // A button that is on screen and not yet offered (a folder still
        // being listed, a form not yet complete) takes a tap and does
        // nothing: waited for until it is.
        waitFor(found, "isEnabled == true", "\(what) is not offered", file: file, line: line)
        found.tap()
    }

    func waitHittable(
        _ element: XCUIElement, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        let ready = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "exists == true AND isHittable == true"), object: element)
        if XCTWaiter().wait(for: [ready], timeout: timeout) != .completed {
            XCTFail("\(what) cannot be tapped", file: file, line: line)
        }
    }

    /// A button found by what it says: a menu's or a dialog's buttons do
    /// not carry identifiers.
    @discardableResult
    func button(
        _ app: XCUIApplication, _ label: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        var found = app.buttons[label].firstMatch
        if !found.waitForExistence(timeout: timeout) {
            print(app.debugDescription)
            XCTFail("no button says \(label)", file: file, line: line)
        }
        // Two things can say the same: a row's swipe action, which is
        // there and cannot be tapped, and the menu's item. The wider is
        // the menu's. (Asking whether the other can be tapped fails the
        // test outright: "Failed to determine hittability".)
        let all = app.buttons.matching(NSPredicate(format: "label == %@", label)).allElementsBoundByIndex
        if all.count > 1, let widest = all.max(by: { $0.frame.width < $1.frame.width }) { found = widest }
        return broughtUp(app, found, "the button that says \(label)", file: file, line: line)
    }

    /// Presses a row until its menu is up. The menu is known by an item
    /// every row's menu has and nothing else on the screen says.
    func pressForMenu(
        _ app: XCUIApplication, _ row: XCUIElement, file: StaticString = #filePath, line: UInt = #line
    ) {
        for _ in 0..<3 {
            row.press(forDuration: 1.0)
            if app.buttons["Get Info"].firstMatch.waitForExistence(timeout: 8) { return }
        }
        XCTFail("the row's menu did not come up", file: file, line: line)
    }

    /// A menu's item by what it says, when something else on the screen
    /// says the same and cannot be tapped: the one that can be is meant.
    /// (An identifier given to a button inside a `Menu` does not reach
    /// the menu the system draws.)
    func menuItem(
        _ app: XCUIApplication, _ label: String, file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        let all = app.buttons.matching(NSPredicate(format: "label == %@", label))
        let clock = ContinuousClock()
        let end = clock.now + .seconds(Int(FlowTestCase.patience))
        while clock.now < end {
            for index in 0..<all.count {
                let candidate = all.element(boundBy: index)
                if candidate.exists, candidate.isHittable { return candidate }
            }
            _ = XCTWaiter().wait(for: [XCTestExpectation()], timeout: 0.3)
        }
        XCTFail("nothing that says \(label) can be tapped", file: file, line: line)
        return all.firstMatch
    }

    private func broughtUp(
        _ app: XCUIApplication, _ found: XCUIElement, _ what: String, file: StaticString, line: UInt
    ) -> XCUIElement {
        // A long menu scrolls: what is beyond its edge is there, and cannot
        // be tapped until it is brought into view.
        //
        // First it is simply waited for. On a busy machine an item in
        // plain view is "not hittable" for several seconds, and scrolling
        // then takes it out of view (found 2026-12-23: New Folder, at the
        // top of the folder's menu, scrolled away and never came back).
        let ready = NSPredicate(format: "isHittable == true")
        func comes(within seconds: TimeInterval) -> Bool {
            XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: ready, object: found)], timeout: seconds)
                == .completed
        }
        if comes(within: 10) { return found }
        let window = app.windows.firstMatch
        // Then the menu is moved: up twice, for an item below its edge,
        // and back down past where it began, for one that was above it or
        // that the first moves hid.
        for up in [true, true, false, false, false, false] {
            // Dragged inside the menu, wherever it hangs: under the
            // button's own column, and just below the menu's top, which
            // is on the screen however little of the menu is. (A menu
            // that hangs above its row ends well above the bottom of the
            // screen.)
            let width = max(window.frame.width, 1)
            let height = max(window.frame.height, 1)
            let column = found.frame.width > 0 ? min(max(found.frame.midX / width, 0.1), 0.9) : 0.3
            let menu = app.collectionViews.containing(.button, identifier: found.label).firstMatch
            let top = menu.exists ? max(menu.frame.minY, 40) : height * 0.3
            let low = window.coordinate(withNormalizedOffset: CGVector(dx: column, dy: (top + 230) / height))
            let high = window.coordinate(withNormalizedOffset: CGVector(dx: column, dy: (top + 40) / height))
            (up ? low : high).press(
                forDuration: 0.05, thenDragTo: up ? high : low, withVelocity: .default, thenHoldForDuration: 0.3)
            if comes(within: 3) { return found }
        }
        waitHittable(found, what, file: file, line: line)
        return found
    }

    /// Scrolls a form or a list, a little at a time, until the element is
    /// there and can be tapped. Rows are made as they come into view.
    @discardableResult
    func reach(
        _ app: XCUIApplication, _ identifier: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        let window = app.windows.firstMatch
        _ = found.waitForExistence(timeout: 5)
        for _ in 0..<14 {
            if found.exists, found.isHittable, !isUnderKeyboard(app, found) { return found }
            let from = window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.42))
            let to = window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.24))
            // Held at the end: a list still coasting takes the next tap as "stop".
            from.press(forDuration: 0.05, thenDragTo: to, withVelocity: .default, thenHoldForDuration: 0.3)
        }
        if !found.waitForExistence(timeout: 5) {
            print(app.debugDescription)
            XCTFail("\(what) (\(identifier)) is missing", file: file, line: line)
        }
        return found
    }

    /// Types into a field, once the keyboard has it.
    func type(
        _ app: XCUIApplication, _ identifier: String, _ text: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let field = reach(app, identifier, what, file: file, line: line)
        field.tap()
        waitForKeyboard(app)
        field.typeText(text)
    }

    /// Types over what a field already holds: a port that starts as 445.
    func retype(
        _ app: XCUIApplication, _ identifier: String, _ text: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let field = reach(app, identifier, what, file: file, line: line)
        field.tap()
        waitForKeyboard(app)
        let held = (field.value as? String) ?? ""
        // The caret is put at the end by the tap's side of the field.
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.5)).tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: held.count) + text)
        waitFor(field, "value == '\(text)'", "\(what) does not hold what was typed", file: file, line: line)
    }

    /// Gives the keyboard time to come up before keys are sent to it. Not
    /// a failure when none does: with a hardware keyboard attached to the
    /// simulator there is none to show, and typing works all the same.
    /// Types into the editor, key by key on the keyboard on screen.
    ///
    /// Not `typeText`: the editor's page is not one of the system's text
    /// views, XCUITest cannot see that it holds the keyboard, and refuses
    /// to type "into nothing" (SPEC §27). Tapping the keys is what a
    /// person does, and needs no such knowledge. Letters, spaces, and what
    /// is on the keyboard's second plane.
    func typeInEditor(_ app: XCUIApplication, _ text: String, file: StaticString = #filePath, line: UInt = #line) {
        let page = element(app, "editor.text")
        XCTAssertTrue(
            page.waitForExistence(timeout: FlowTestCase.patience), "the editor has no page", file: file, line: line)
        page.tap()
        waitForKeyboard(app)
        let keyboard = app.keyboards.firstMatch
        func key(_ name: String) -> XCUIElement {
            let key = keyboard.keys[name]
            return key.exists ? key : keyboard.buttons[name]
        }
        for character in text {
            let name = String(character)
            if character == " " {
                key("space").tap()
            } else if character.isLetter {
                if character.isUppercase { key("shift").tap() }
                key(name).tap()
            } else {
                // Digits and punctuation: the second plane, and back.
                key("more").tap()
                key(name).tap()
                if !keyboard.keys["q"].exists { key("more").tap() }
            }
        }
        // What was typed is in the text, give or take where a line was
        // broken: compared by its longest word.
        let words: [Substring] = text.split { !$0.isLetter }
        let word = words.max { $0.count < $1.count }.map(String.init) ?? text
        let typed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value CONTAINS %@", word), object: page)
        if XCTWaiter().wait(for: [typed], timeout: FlowTestCase.patience) != .completed {
            XCTFail("the typing did not reach the text", file: file, line: line)
        }
    }

    func waitForKeyboard(_ app: XCUIApplication) {
        _ = app.keyboards.firstMatch.waitForExistence(timeout: 10)
    }

    /// Flips a switch in a form: the control is at the row's trailing edge.
    func flip(_ toggle: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
        let before = toggle.value as? String
        // A tap that lands while the form is still settling is taken by
        // the form, not the switch: tapped again until the switch has moved.
        for attempt in 0..<6 {
            // The control itself when the row holds one that can be
            // tapped, and otherwise where it is drawn. Turn about: once
            // in a long run the first of these did nothing four times.
            let control = toggle.switches.firstMatch
            if attempt % 2 == 1, control.exists, control.isHittable {
                control.tap()
            } else {
                toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
            }
            let moved = XCTNSPredicateExpectation(
                predicate: NSPredicate(format: "value != %@", before ?? ""), object: toggle)
            if XCTWaiter().wait(for: [moved], timeout: 3) == .completed { return }
        }
        // What was on the screen, for whoever reads the failure.
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = "the switch that did not move"
        picture.lifetime = .keepAlways
        add(picture)
        print(toggle.debugDescription)
        XCTFail("the switch did not move", file: file, line: line)
    }

    /// Leaves a switch on, however many taps that takes. `flip` stops at the
    /// first change it sees, and on a slow machine a tap it had given up on
    /// can land afterwards and turn the switch off again (seen on the hosted
    /// runner, 2026-12-24). So: tap only while it is off, and believe it is
    /// on only once it has stayed on.
    func turnOn(
        _ toggle: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line
    ) {
        let on = NSPredicate(format: "value == '1'")
        let off = NSPredicate(format: "value != '1'")
        for _ in 0..<8 {
            if (toggle.value as? String) != "1" {
                toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
                let turned = XCTNSPredicateExpectation(predicate: on, object: toggle)
                guard XCTWaiter().wait(for: [turned], timeout: 6) == .completed else { continue }
            }
            // Still on a moment later: no late tap has undone it.
            let undone = XCTNSPredicateExpectation(predicate: off, object: toggle)
            if XCTWaiter().wait(for: [undone], timeout: 2) != .completed { return }
        }
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = "the switch that would not stay on"
        picture.lifetime = .keepAlways
        add(picture)
        XCTFail(what, file: file, line: line)
    }

    /// Closes a context menu without choosing from it, and waits until it
    /// has gone: a tap made while it is leaving is lost.
    func dismissMenu(_ app: XCUIApplication, showing item: XCUIElement) {
        // Outside the menu and the row it belongs to: the dimmed edge of the screen.
        for spot in [CGVector(dx: 0.94, dy: 0.62), CGVector(dx: 0.94, dy: 0.2), CGVector(dx: 0.5, dy: 0.97)]
        where item.exists {
            app.coordinate(withNormalizedOffset: spot).tap()
            _ = item.waitForNonExistence(timeout: 5)
        }
        XCTAssertFalse(item.exists, "the menu did not close")
    }

    /// Waits for a property of an element: `value == "1"`, `isEnabled == true`.
    func waitFor(
        _ element: XCUIElement, _ format: String, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        let met = XCTNSPredicateExpectation(predicate: NSPredicate(format: format), object: element)
        if XCTWaiter().wait(for: [met], timeout: timeout) != .completed {
            XCTFail(what, file: file, line: line)
        }
    }

    /// Keeps a picture of the screen with the test's results. With
    /// `FERRY_SHOTS` set to a folder (`make ios-test SHOTS=<folder>`), the
    /// picture is also saved there, under the device and the appearance:
    /// `iphone-dark/Vault created.png`.
    func attach(_ app: XCUIApplication, _ name: String) {
        let screenshot = XCUIScreen.main.screenshot()
        let shot = XCTAttachment(screenshot: screenshot)
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
        guard let folder = ProcessInfo.processInfo.environment["FERRY_SHOTS"], !folder.isEmpty else { return }
        let idiom = UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        let look = XCUIDevice.shared.appearance == .dark ? "dark" : "light"
        let home = URL(fileURLWithPath: folder).appendingPathComponent("\(idiom)-\(look)")
        try? FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        let file = name.replacingOccurrences(of: "/", with: "-")
        try? screenshot.pngRepresentation.write(to: home.appendingPathComponent("\(file).png"))
    }

    /// One of the three places: a tab on iPhone, a sidebar row on iPad.
    /// The list of syncs, from wherever the Syncs tab was left.
    func goToSyncsHome(_ app: XCUIApplication) {
        go(app, to: "Syncs")
        let home = element(app, "syncs.new")
        for _ in 0..<6 where !home.exists {
            let back = app.navigationBars.buttons.firstMatch
            guard back.exists, back.isHittable else { break }
            back.tap()
            _ = home.waitForExistence(timeout: 3)
        }
        XCTAssertTrue(home.waitForExistence(timeout: FlowTestCase.patience), "the list of syncs is missing")
    }

    func go(_ app: XCUIApplication, to place: String) {
        let tab = app.tabBars.buttons[place].firstMatch
        if tab.waitForExistence(timeout: 5) {
            tab.tap()
        } else {
            button(app, place).tap()
        }
    }

    /// Browse's list of places, from wherever Browse is: back up its stack.
    /// Whether the keyboard is drawn over an element. The keyboard is
    /// another process's window, so an element under it still says it can
    /// be tapped, and the tap types a letter.
    func isUnderKeyboard(_ app: XCUIApplication, _ element: XCUIElement) -> Bool {
        let keyboard = app.keyboards.firstMatch
        guard keyboard.exists else { return false }
        let keys = keyboard.frame
        return keys.height > 0 && element.frame.maxY > keys.minY
    }

    /// Waits until the screen has stopped moving: two pictures alike, one
    /// after the other. A sheet still sliding up is audited as clipped
    /// text, and a row pressed while its list is still sliding back is
    /// opened as well as given its menu. A blinking caret never lets it
    /// finish; then it gives up quietly.
    func settle() {
        var last = XCUIScreen.main.screenshot().pngRepresentation
        for _ in 0..<12 {
            let now = XCUIScreen.main.screenshot().pngRepresentation
            if now == last { return }
            last = now
        }
    }

    func goToBrowseHome(_ app: XCUIApplication) {
        go(app, to: "Browse")
        let home = element(app, "browse.home")
        for _ in 0..<6 where !home.exists {
            let back = app.navigationBars.buttons.firstMatch
            guard back.exists, back.isHittable else { break }
            back.tap()
            _ = home.waitForExistence(timeout: 3)
        }
        XCTAssertTrue(home.waitForExistence(timeout: FlowTestCase.patience), "Browse's list of places is missing")
        settle()
    }

    static let vaultPassword = "tide-pool-lantern-42"

    /// Fills New Vault and waits for the vault to exist.
    func createVault(_ app: XCUIApplication, named name: String) {
        type(app, "vault.create.name", name, "the vault's name")
        type(app, "vault.create.password", Self.vaultPassword, "the password")
        type(app, "vault.create.confirm", Self.vaultPassword, "the password, again")
        let acknowledge = reach(app, "vault.create.acknowledge", "the acknowledgement")
        turnOn(acknowledge, "the acknowledgement did not switch on")
        let create = reach(app, "vault.create.confirm-button", "Create Vault")
        waitFor(create, "isEnabled == true", "Create Vault is not offered")
        create.tap()
        // Deriving the key takes a second or two on a laptop, and longer elsewhere.
        wait(app, "vault.created.title", "the note that the vault is ready", timeout: 120)
    }

    /// New File › Text from the folder's menu, named, with a line typed in
    /// and saved.
    func newTextFile(_ app: XCUIApplication, named name: String, saying text: String) {
        tap(app, "folder.menu", "the folder's menu")
        button(app, "New File").tap()
        button(app, "Text").tap()
        let field = wait(app, "name.field", "the name field")
        waitForKeyboard(app)
        // The suggested name is selected up to its extension: typing replaces it.
        waitFor(field, "value ENDSWITH '.txt'", "no name was suggested")
        field.typeText(name)
        waitFor(field, "value == '\(name).txt'", "the name was not typed as given")
        tap(app, "name.confirm", "the button that makes the file")
        // The new file opens in the editor, ready for typing.
        wait(app, "viewer.screen", "the editor")
        typeInEditor(app, text)
        let save = wait(app, "editor.save", "Save")
        waitFor(save, "isEnabled == true", "typing did not make the file saveable")
        save.tap()
        waitFor(save, "isEnabled == false", "the file was not saved")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the editor")
        wait(app, "item.\(name).txt", "the new file in its folder")
    }

    /// Welcome, to a first location: Ferry's own folder, opened in Browse.
    func walkThroughWelcome(_ app: XCUIApplication) {
        tap(app, "welcome.start", "Welcome's first button")
        tap(app, "welcome.name.continue", "Continue, past the device's name")
        tap(app, "welcome.location.own", "Ferry's own folder")
        tap(app, "welcome.finish", "the end of Welcome")
        waitGone(element(app, "welcome.finish"), "Welcome")
    }
}

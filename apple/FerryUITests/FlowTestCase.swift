import XCTest
import notify

/// What the interface tests share: launching, finding things by their
/// identifiers, and waiting for them. Nothing here sleeps; every step waits
/// for what it needs, for as long as a slow machine may take.
@MainActor
class FlowTestCase: XCTestCase {
    /// How long anything may take to appear (`Patience`).
    static let patience: TimeInterval = Patience.usual

    /// Ferry's own folder, as this kind of device names it: "Ferry on
    /// My iPhone", or "Ferry on My iPad" on an iPad.
    static let deviceFolder =
        (ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] ?? "").hasPrefix("iPad")
        ? "Ferry on My iPad" : "Ferry on My iPhone"

    /// The place that folder is in, as the Files app names it: "On My
    /// iPhone" or "On My iPad".
    static let wholeDevice = deviceFolder.replacingOccurrences(of: "Ferry on", with: "On")

    override func setUp() {
        continueAfterFailure = false
        // A test that failed sideways never got to turn the device back.
        MainActor.assumeIsolated { XCUIDevice.shared.orientation = .portrait }
    }

    /// Starts the app as the test wants it, and makes sure that it is that
    /// app which runs.
    ///
    /// Launch arguments have been lost, seconds after `xcodebuild` put the
    /// app back on the simulator: the app then came up on the real core
    /// with a person's first screen, and the test failed on something else
    /// (testAConflictLeadsToANewBranchAndAPullRequest, 2026-12-29). A debug
    /// build says how many of the tests' arguments it was given
    /// (`LaunchArguments.leaveReceipt`). When that is not how many were sent, the
    /// app is started once more, and the log says so in capitals. Twice is
    /// a fault.
    ///
    /// An iPad's sidebar is open unless the test says how it wants it: the
    /// window remembers it from the test before (the accessibility audit
    /// missed its first screen after a test that had closed it, 2026-12-30).
    @discardableResult
    func launch(_ wanted: [String]) -> XCUIApplication {
        let arguments = wanted.contains("-FerrySidebar") ? wanted : wanted + ["-FerrySidebar", "open"]
        let app = XCUIApplication()
        let sent = arguments.filter { $0.hasPrefix("-Ferry") }.count
        for attempt in 1...2 {
            app.launchArguments = attempt <= losesArguments ? [] : arguments
            if let token = Self.receiptToken { notify_set_state(token, Self.noReceipt) }
            if let token = Self.seedToken { notify_set_state(token, 0) }
            app.launch()
            launched = app
            guard let given = receipt(), given != sent else {
                if arguments.contains("-FerrySyncSeed") { waitForSeed() }
                return app
            }
            let what = "Ferry was started with \(sent) of the tests' arguments and was given \(given)"
            if attempt == 2 {
                XCTFail("\(what), twice")
            } else {
                print("LAUNCH ARGUMENTS LOST: \(what). Starting it once more.")
                XCTContext.runActivity(named: "LAUNCH ARGUMENTS LOST: started once more") { _ in app.terminate() }
                relaunches += 1
            }
        }
        return app
    }

    /// How many launches lose their arguments on purpose, for `PatienceTests`.
    var losesArguments = 0
    /// How many times an app had to be started once more.
    private(set) var relaunches = 0

    /// The state the app leaves its receipt in. Held by this process, so
    /// that it lives on between two launches.
    private static let receiptToken = token("com.roadwaffle.ferry.tests.launch-receipt")
    private static let seedToken = token("com.roadwaffle.ferry.tests.launch-receipt.seed")

    private static func token(_ name: String) -> Int32? {
        var token: Int32 = 0
        return notify_register_check(name, &token) == NOTIFY_STATUS_OK ? token : nil
    }

    /// Waits until the folders of `-FerrySyncSeed` are made. Until then
    /// Browse lists the ones an earlier test left, under the same names,
    /// and one opened then "is no longer there".
    private func waitForSeed() {
        guard let token = Self.seedToken else { return }
        var state: UInt64 = 0
        let said = Patience.until { notify_get_state(token, &state) == NOTIFY_STATUS_OK && state != 0 }
        if !said { XCTFail("the app never said that the test's folders are made") }
        if state == 2 { XCTFail("the test's folders could not be made: see the app's own output") }
    }
    private static let noReceipt = UInt64.max

    /// How many of the tests' arguments the running app was given; `nil`
    /// when it does not say in time, which is no proof of anything.
    private func receipt() -> Int? {
        guard let token = Self.receiptToken else { return nil }
        var given = Self.noReceipt
        guard Patience.until(20, { notify_get_state(token, &given) == NOTIFY_STATUS_OK && given != Self.noReceipt })
        else {
            print("PATIENCE: the app does not say what it was started with.")
            return nil
        }
        return Int(given)
    }

    /// The app the test launched last: what a helper that is handed only
    /// an element scrolls in.
    private(set) var launched: XCUIApplication?

    func element(_ app: XCUIApplication, _ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    @discardableResult
    func wait(
        _ app: XCUIApplication, _ identifier: String, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        if !found.appears(within: timeout) {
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
        XCTAssertTrue(element.goes(within: timeout), "\(what) is still there", file: file, line: line)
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

    /// Waits until a row can be pressed, then presses it.
    func press(
        _ app: XCUIApplication, _ identifier: String, _ what: String, for seconds: TimeInterval,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        let found = wait(app, identifier, what, file: file, line: line)
        waitHittable(found, what, file: file, line: line)
        found.press(forDuration: seconds)
    }

    /// Taps an element once it stands still, or presses it for a while: a
    /// sheet's or a cover's controls are there while it is still arriving,
    /// and a tap then lands on nothing. One that never settles, or is out
    /// of sight, is tapped all the same, which scrolls to it or fails.
    func tapStill(_ element: XCUIElement, for seconds: TimeInterval? = nil) {
        _ = element.isReady(in: launched ?? XCUIApplication(), within: 10)
        if let seconds { element.press(forDuration: seconds) } else { element.tap() }
    }

    func waitHittable(
        _ element: XCUIElement, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        if !element.isReady(in: launched ?? XCUIApplication(), within: timeout) {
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
        if !found.appears(within: timeout) {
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

    /// An item every row's menu has and nothing else on the screen says.
    /// (Get Info is also a button out of sight, for its keys.)
    func rowMenuSign(_ app: XCUIApplication) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label IN {'Add to Favorites', 'Remove from Favorites'}")).firstMatch
    }

    /// Presses a row until its menu is up.
    func pressForMenu(
        _ app: XCUIApplication, _ row: XCUIElement, file: StaticString = #filePath, line: UInt = #line
    ) {
        for _ in 0..<3 {
            tapStill(row, for: 1.0)
            if rowMenuSign(app).appears(within: 8) { return }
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
        var found: XCUIElement?
        _ = Patience.until {
            found = (0..<all.count).map { all.element(boundBy: $0) }.first { Look($0, hittable: true).isHittable }
            return found != nil
        }
        if let found { return found }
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
        func comes(within seconds: TimeInterval) -> Bool { found.isReady(in: app, within: seconds) }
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

    /// Where an element is now, from **one** look at the app; `nil` when it
    /// is not there. It never fails the test.
    ///
    /// Asking an element that is not there for its `frame`, `value` or
    /// `isHittable` fails the test with "Failed to get matching snapshot:
    /// No matches found", and `exists` a moment before proves nothing: a
    /// list makes and unmakes its rows. That is what stopped New Vault on
    /// the hosted runner's iPhone 18 Pro Max every time (2026-12-24;
    /// SPEC §27). A look that finds nothing takes some five seconds.
    func placed(_ element: XCUIElement) -> CGRect? {
        guard let frame = (try? element.snapshot())?.frame, !frame.isEmpty else { return nil }
        return frame
    }

    /// Whether a row's middle is below the end of the list that holds it.
    ///
    /// An iPad's sheet ends well above the end of the screen. A row that
    /// only peeks over the sheet's edge says it can be tapped, and a tap on
    /// its middle lands beside the sheet and closes it (New Sync's options,
    /// iPad Pro 11-inch, 2026-12-29). A phone's lists end with its screen.
    func isPastItsList(_ app: XCUIApplication, _ row: XCUIElement) -> Bool {
        guard UIDevice.current.userInterfaceIdiom == .pad,
            let look = try? row.snapshot(), !look.identifier.isEmpty,
            let list = placed(app.collectionViews.containing(.any, identifier: look.identifier).firstMatch)
        else { return false }
        return look.frame.midY + 8 > list.maxY
    }

    /// Scrolls a form or a list, a little at a time, until the element is
    /// in the middle of the screen and can be tapped. Rows are made as they
    /// come into view.
    ///
    /// It asks where the element is with `placed`, and asks anything more
    /// only once the element is well inside the screen, where no list
    /// unmakes it. Knowing where it is, it drags towards it; not knowing,
    /// it goes to the end of the list and then back to its start. The
    /// drags take turns between the list's edge and its middle, at
    /// different heights, so that no one row under the finger (a text
    /// field, a card) can hold the list still.
    @discardableResult
    func reach(
        _ app: XCUIApplication, _ identifier: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) -> XCUIElement {
        reach(app, element(app, identifier), "\(what) (\(identifier))", file: file, line: line)
    }

    /// The same for an element already in hand.
    @discardableResult
    func reach(
        _ app: XCUIApplication, _ found: XCUIElement, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) -> XCUIElement {
        let window = app.windows.firstMatch
        _ = found.appears(within: 5)
        // (across, lower, higher), as parts of the window. Never the far
        // right, where the scroll bar is, nor the bottom fifth, where a
        // keyboard or a tab bar would be.
        let drags: [(CGFloat, CGFloat, CGFloat)] = [
            (0.5, 0.60, 0.40), (0.03, 0.62, 0.40), (0.5, 0.42, 0.24), (0.03, 0.45, 0.25), (0.3, 0.32, 0.16),
        ]
        var towardsEnd = true
        var turnedBack = false
        var unmoved = 0
        var last: CGRect?
        var idle = 0
        for attempt in 0..<48 {
            let screen = placed(window) ?? CGRect(x: 0, y: 0, width: 400, height: 800)
            let keys = placed(app.keyboards.firstMatch)
            let low = screen.minY + screen.height * 0.14
            let frame = placed(found)
            // New Sync keeps Start Syncing in a bar over the end of its
            // list. A row behind it says it can be tapped, and the bar
            // takes the tap (found 2026-12-28 on an iPad's short sheet).
            var bar = screen.maxY
            if let start = placed(app.buttons["newsync.start"].firstMatch), start != frame { bar = start.minY - 50 }
            // The strip of a running sync begins at 84 parts of a hundred on
            // a phone, and takes the press of a row whose middle is behind it.
            let high = min(screen.minY + screen.height * 0.82, (keys?.minY ?? screen.maxY) - 8, bar)
            if let frame {
                let comfortable = frame.midY >= low && frame.midY <= high
                // As far as it goes, or no part of what scrolls: on the
                // screen at all will have to do.
                let settled = frame == last && frame.midY > screen.minY && frame.midY < (keys?.minY ?? screen.maxY)
                let hidden = (comfortable || settled) && isPastItsList(app, found)
                if (comfortable || settled), !hidden, found.isHittable { return found }
                if hidden || frame.midY > high {
                    towardsEnd = true
                } else if frame.midY < low {
                    towardsEnd = false
                } else {
                    // Where it should be and not to be tapped: on its way
                    // in, or behind something that is on its way out.
                    // Waited for; then nudged, one way and the other.
                    idle += 1
                    if idle <= 4 {
                        Patience.rest(0.5)
                        last = frame
                        continue
                    }
                    towardsEnd = idle % 2 == 1
                }
            }
            let (across, lower, higher) = drags[attempt % drags.count]
            let before = XCUIScreen.main.screenshot().pngRepresentation
            let down = window.coordinate(withNormalizedOffset: CGVector(dx: across, dy: lower))
            let up = window.coordinate(withNormalizedOffset: CGVector(dx: across, dy: higher))
            // Held at the end: a list still coasting takes the next tap as "stop".
            (towardsEnd ? down : up).press(
                forDuration: 0.05, thenDragTo: towardsEnd ? up : down, withVelocity: .default,
                thenHoldForDuration: 0.3)
            last = frame
            guard frame == nil else { continue }
            // Not knowing where it is: to the end of the list, and when
            // nothing moves any more under any of the drags, back to its
            // start, once. It may be above, on a screen shorter than the
            // one the test was written on.
            if XCUIScreen.main.screenshot().pngRepresentation == before {
                unmoved += 1
                if unmoved >= drags.count {
                    if turnedBack { break }
                    turnedBack = true
                    towardsEnd = false
                    unmoved = 0
                }
            } else {
                unmoved = 0
            }
        }
        if let frame = placed(found), frame.midY > 0, found.isHittable { return found }
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = "what could not be scrolled to: \(what)"
        picture.lifetime = .keepAlways
        add(picture)
        print(app.debugDescription)
        XCTFail("\(what) could not be scrolled to", file: file, line: line)
        return found
    }

    /// Types into a field, once the keyboard has it.
    func type(
        _ app: XCUIApplication, _ identifier: String, _ text: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let field = reach(app, identifier, what, file: file, line: line)
        tapStill(field)
        waitForKeyboard(app)
        field.typeText(text)
    }

    /// Types over what a field already holds: a port that starts as 445.
    func retype(
        _ app: XCUIApplication, _ identifier: String, _ text: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let field = reach(app, identifier, what, file: file, line: line)
        // The caret is put at the end by the tap's side of the field. One
        // tap, not two: an iPad's number pad is a popover, and a second tap
        // only closes it, with the caret left where the first one put it
        // (2026-12-28: 445 became 11445445).
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.5)).tap()
        waitForKeyboard(app)
        let held = (field.value as? String) ?? ""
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
            page.appears(), "the editor has no page", file: file, line: line)
        tapStill(page)
        waitForKeyboard(app)
        // A simulator whose keyboard was never up shows the system's tip
        // over the keys, which takes every tap (2026-12-30).
        let tip = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Speed up your typing'")).firstMatch
        if tip.appears(within: 1) {
            app.buttons["Continue"].firstMatch.tap()
            _ = Patience.until { !tip.exists }
        }
        let keyboard = app.keyboards.firstMatch
        // Where each key is, from one look at the keyboard a plane, and
        // the keys then tapped where they are. Asking the keyboard for
        // each key in turn is some forty questions a sentence, and one of
        // them once in a while is never answered: the test then hangs
        // until its allowance runs out (SPEC §27, 2026-12-23 and -24).
        var keys: [String: CGRect] = [:]
        func look() {
            keys = [:]
            guard let seen = try? keyboard.snapshot() else { return }
            var waiting: [any XCUIElementSnapshot] = [seen]
            while let next = waiting.popLast() {
                if next.elementType == .key || next.elementType == .button, !next.frame.isEmpty {
                    for name in [next.identifier, next.label] where !name.isEmpty && keys[name] == nil {
                        keys[name] = next.frame
                    }
                }
                waiting.append(contentsOf: next.children)
            }
        }
        let corner = app.coordinate(withNormalizedOffset: .zero)
        let origin = placed(app)?.origin ?? .zero
        func press(_ name: String) {
            if keys.isEmpty { look() }
            if let frame = keys[name] ?? keys[name.lowercased()] ?? keys[name.uppercased()] {
                corner.withOffset(CGVector(dx: frame.midX - origin.x, dy: frame.midY - origin.y)).tap()
                return
            }
            // Not where it was looked for: asked for by name, as before.
            let key = keyboard.keys[name]
            (key.exists ? key : keyboard.buttons[name]).tap()
        }
        for character in text {
            let name = String(character)
            if character == " " {
                press("space")
            } else if character.isLetter {
                if character.isUppercase { press("shift") }
                press(name)
            } else {
                // Digits and punctuation: the second plane, and back.
                press("more")
                look()
                press(name)
                look()
                if keys["q"] == nil && keys["Q"] == nil {
                    press("more")
                    look()
                }
            }
        }
        // What was typed is in the text, give or take where a line was
        // broken: compared by its longest word.
        let words: [Substring] = text.split { !$0.isLetter }
        let word = words.max { $0.count < $1.count }.map(String.init) ?? text
        waitFor(page, "value CONTAINS '\(word)'", "the typing did not reach the text", file: file, line: line)
    }

    func waitForKeyboard(_ app: XCUIApplication) {
        _ = app.keyboards.firstMatch.appears(within: 10)
    }

    /// Whether a switch is on, from one look (`placed` says why); `nil`
    /// when the switch is not there to be asked.
    func isOn(_ toggle: XCUIElement) -> Bool? {
        guard let value = (try? toggle.snapshot())?.value as? String else { return nil }
        return value == "1"
    }

    /// Leaves a switch in a form on, or off, however many taps that takes.
    ///
    /// Not "tap and see it move": a tap that lands while the form is still
    /// settling is taken by the form, and on a slow machine a tap that was
    /// given up on can land afterwards and move the switch back (seen on
    /// the hosted runner, 2026-12-24). So: tap only while it is not as
    /// wanted, and believe it only once it has stayed that way.
    ///
    /// And the switch may not be there after the tap. A tap that takes the
    /// keyboard away lets the form slide back, and a row at the bottom of
    /// a tall screen is unmade as it goes: asking that switch for its
    /// `value` fails the test outright (SPEC §27, 2026-12-24). So every
    /// look is `isOn`, and a switch that has gone is scrolled back to.
    func set(
        _ toggle: XCUIElement, on wanted: Bool, _ what: String, file: StaticString = #filePath, line: UInt = #line
    ) {
        let app = launched ?? XCUIApplication()
        // How the switch stands once it can be seen, scrolling to it when
        // it cannot; `nil` when it never says what is wanted in time.
        func becomes(_ state: Bool, within seconds: TimeInterval) -> Bool {
            Patience.until(seconds) {
                switch isOn(toggle) {
                case .some(state): return true
                case .none: reach(app, toggle, what, file: file, line: line)
                default: break
                }
                return false
            }
        }
        for attempt in 0..<8 {
            if isOn(toggle) == nil { reach(app, toggle, what, file: file, line: line) }
            if isOn(toggle) != wanted {
                // The control itself when the row holds one that can be
                // tapped, and otherwise where it is drawn, at the row's
                // trailing edge. Turn about: once in a long run the first
                // of these did nothing four times.
                let control = toggle.switches.firstMatch
                if attempt % 2 == 1, placed(control) != nil, control.isHittable {
                    control.tap()
                } else if placed(toggle) != nil {
                    toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
                }
                guard becomes(wanted, within: 6) else { continue }
            }
            // Still so a moment later: no late tap has undone it.
            if !becomes(!wanted, within: 2) { return }
        }
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = "the switch that would not stay \(wanted ? "on" : "off")"
        picture.lifetime = .keepAlways
        add(picture)
        print(app.debugDescription)
        XCTFail(what, file: file, line: line)
    }

    func turnOn(_ toggle: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        set(toggle, on: true, what, file: file, line: line)
    }

    /// Closes a context menu without choosing from it, and waits until it
    /// has gone: a tap made while it is leaving is lost.
    func dismissMenu(_ app: XCUIApplication, showing item: XCUIElement) {
        // Outside the menu and the row it belongs to: the dimmed edge of the
        // screen. On an iPad a folder's rows are on the right and the menu
        // reaches that edge, so there it is the sidebar's.
        let spots =
            Self.wholeDevice == "On My iPad"
            ? [CGVector(dx: 0.01, dy: 0.75), CGVector(dx: 0.01, dy: 0.3)]
            : [CGVector(dx: 0.94, dy: 0.62), CGVector(dx: 0.94, dy: 0.2), CGVector(dx: 0.5, dy: 0.97)]
        for spot in spots where item.exists {
            app.coordinate(withNormalizedOffset: spot).tap()
            _ = item.goes(within: 5)
        }
        XCTAssertFalse(item.exists, "the menu did not close")
    }

    /// Waits for a property of an element: `value == "1"`, `isEnabled == true`.
    func waitFor(
        _ element: XCUIElement, _ format: String, _ what: String, timeout: TimeInterval = FlowTestCase.patience,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        if !element.becomes(format, within: timeout) { XCTFail(what, file: file, line: line) }
    }

    /// Waits for something no one element's properties say.
    func eventually(
        _ what: String, file: StaticString = #filePath, line: UInt = #line, _ condition: () -> Bool
    ) {
        if !Patience.until(FlowTestCase.patience, condition) { XCTFail(what, file: file, line: line) }
    }

    /// Keeps a picture of the screen with the test's results. With
    /// `FERRY_SHOTS` set to a folder (`make ios-test SHOTS=<folder>`), the
    /// picture is also saved there, under the device and the appearance:
    /// `iphone-dark/Vault created.png`.
    /// What the screen showed when a test failed, kept beside the other
    /// pictures as `FAILED-‹test›.png`: the first thing anyone asks for.
    override func record(_ issue: XCTIssue) {
        // Not a failure yet: the wait that asked goes on (`Patience`).
        let said = issue.compactDescription
        if Thread.isMainThread, MainActor.assumeIsolated({ Patience.isUnansweredLook(said) }) { return }
        if let folder = ProcessInfo.processInfo.environment["FERRY_SHOTS"], !folder.isEmpty {
            let home = URL(fileURLWithPath: folder).appendingPathComponent("failed")
            try? FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
            let file = name.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: " ", with: "_")
            try? XCUIScreen.main.screenshot().pngRepresentation.write(to: home.appendingPathComponent("\(file).png"))
        }
        super.record(issue)
    }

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
    /// The first side of New Sync is this folder. Its row is a symbol and
    /// words under one identifier, and on an iPad the symbol comes first.
    func chosen(_ app: XCUIApplication, _ name: String, file: StaticString = #filePath, line: UInt = #line) {
        let row = app.descendants(matching: .any).matching(
            NSPredicate(format: "identifier == 'newsync.hub.chosen' AND label CONTAINS %@", name)
        ).firstMatch
        XCTAssertTrue(
            row.appears(), "\(name) is not filled in", file: file, line: line)
    }

    /// The Back button a person could tap now. Not "the first button of a
    /// navigation bar": on an iPad that is Hide Sidebar, behind a sheet as
    /// well, and tapping it goes nowhere (SPEC §27).
    func backButton(_ app: XCUIApplication) -> XCUIElement? {
        for query in [
            app.navigationBars.buttons.matching(identifier: "BackButton"),
            app.buttons.matching(identifier: "pane.back"),
        ] {
            // The last is in front: a sheet comes after what it covers.
            if let back = query.allElementsBoundByIndex.last(where: { $0.exists && $0.isHittable }) { return back }
        }
        return nil
    }

    func goBack(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        var back: XCUIElement?
        _ = Patience.until {
            back = backButton(app)
            return back != nil
        }
        guard let back else { return XCTFail("no Back button to tap", file: file, line: line) }
        tapStill(back)
    }

    /// The list of syncs, from wherever the Syncs tab was left.
    func goToSyncsHome(_ app: XCUIApplication) {
        go(app, to: "Syncs")
        let home = element(app, "syncs.new")
        for _ in 0..<6 where !home.exists {
            guard let back = backButton(app) else { break }
            tapStill(back)
            _ = home.appears(within: 3)
        }
        XCTAssertTrue(home.appears(), "the list of syncs is missing")
    }

    /// A row of the iPad's sidebar, brought into view by scrolling the
    /// sidebar itself: the locations head it and the syncs end it, and
    /// they can be a screen apart. (`reach` drags the middle of the
    /// window, which there is the place beside the sidebar.)
    @discardableResult
    func sidebarRow(
        _ app: XCUIApplication, _ identifier: String, _ what: String, file: StaticString = #filePath,
        line: UInt = #line
    ) -> XCUIElement {
        let found = element(app, identifier)
        let strip = element(app, "strip.running")
        // Clear of the strip at the sidebar's foot: a row half under it
        // answers that it can be tapped, and the tap lands on the strip.
        func ready() -> Bool {
            guard found.exists, found.isHittable else { return false }
            guard strip.exists, let row = placed(found), let foot = placed(strip) else { return true }
            return row.maxY <= foot.minY
        }
        if ready() { return found }
        let sidebar = wait(app, "browse.home", "the sidebar", file: file, line: line)
        for _ in 0..<4 {
            sidebar.swipeDown()
            if ready() { return found }
        }
        for _ in 0..<8 {
            sidebar.swipeUp(velocity: .slow)
            if ready() { return found }
        }
        XCTFail("\(what): the sidebar's row \(identifier) could not be scrolled to", file: file, line: line)
        return found
    }

    func go(_ app: XCUIApplication, to place: String) {
        let tab = app.tabBars.buttons[place].firstMatch
        if tab.appears(within: 5) {
            tapStill(tab)
            return
        }
        // iPad at full width: no tab bar, one sidebar that holds every
        // place (SPEC §16.1). Opened first if it is closed. Browse has no
        // row of its own there: its locations are the sidebar's rows.
        let show = app.buttons["browse.sidebar.show"].firstMatch
        if show.exists, show.isHittable { tapStill(show) }
        switch place {
        case "Syncs": sidebarRow(app, "sidebar.syncs", "Syncs, in the sidebar").tap()
        case "Recents": sidebarRow(app, "sidebar.recents", "Recents, in the sidebar").tap()
        default: wait(app, "browse.home", "the sidebar, where Browse's places are")
        }
    }

    /// Opens Settings from wherever the app is: the gear set apart in the
    /// tab bar, or on iPad at full width the gear at the top of the sidebar.
    func openSettings(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let gear = app.buttons["root.settings"].firstMatch
        let inBar = app.tabBars.buttons["Settings"].firstMatch
        let found = Patience.until {
            Look(gear, hittable: true).isHittable || Look(inBar, hittable: true).isHittable
        }
        if !found {
            // On iPad the gear is in the sidebar, which may be closed.
            let show = app.buttons["browse.sidebar.show"].firstMatch
            if show.exists, show.isHittable { tapStill(show) }
        }
        if gear.appears(within: 5), gear.isHittable {
            tapStill(gear)
        } else {
            XCTAssertTrue(inBar.appears(within: 5), "there is no way into Settings", file: file, line: line)
            tapStill(inBar)
        }
    }

    /// Browse's list of places, from wherever Browse is: back up its stack.
    /// Whether the keyboard is drawn over an element. The keyboard is
    /// another process's window, so an element under it still says it can
    /// be tapped, and the tap types a letter.
    func isUnderKeyboard(_ app: XCUIApplication, _ element: XCUIElement) -> Bool {
        guard let keys = placed(app.keyboards.firstMatch), let frame = placed(element) else { return false }
        return frame.maxY > keys.minY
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
            guard let back = backButton(app) else { break }
            tapStill(back)
            _ = home.appears(within: 3)
        }
        XCTAssertTrue(home.appears(), "Browse's list of places is missing")
        settle()
    }

    static let vaultPassword = "tide-pool-lantern-42"

    /// Fills New Vault and waits for the vault to exist.
    func createVault(_ app: XCUIApplication, named name: String) {
        type(app, "vault.create.name", name, "the vault's name")
        type(app, "vault.create.password", Self.vaultPassword, "the password")
        type(app, "vault.create.confirm", Self.vaultPassword, "the password, again")
        let create = reach(app, "vault.create.confirm-button", "Create Vault")
        waitFor(create, "isEnabled == true", "Create Vault is not offered")
        tapStill(create)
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
        tapStill(save)
        waitFor(save, "isEnabled == false", "the file was not saved")
        tap(app, "viewer.done", "Done")
        waitGone(element(app, "viewer.screen"), "the editor")
        wait(app, "item.\(name).txt", "the new file in its folder")
    }

    /// Welcome, to a first location: Ferry's own folder, opened in Browse.
    func walkThroughWelcome(_ app: XCUIApplication) {
        tap(app, "welcome.start", "Welcome's first button")
        tap(app, "welcome.name.continue", "Continue, past the device's name")
        reach(app, "welcome.location.own", "Ferry's own folder").tap()
        tap(app, "welcome.finish", "the end of Welcome")
        waitGone(element(app, "welcome.finish"), "Welcome")
    }
}

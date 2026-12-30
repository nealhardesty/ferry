import SwiftUI
import UIKit

/// A row that both opens on a tap and has a long-press menu.
///
/// On a busy device the finger can be down for long enough for the menu and
/// up again before the app has seen either, and then both happened: the
/// menu came up and the row opened behind it. How long the finger really
/// was down is in the touch's own times, which are the system's and not
/// those of a busy app. So a press as long as a menu takes never opens a
/// row, however late the app hears of it, and however late the row's own
/// action comes after that: iOS brings up the menu first, which on a slow
/// device takes longer than any limit by the clock (SPEC §27, 2026-12-30).
///
/// Only what the finger's own touch set off is refused. A pointer's click
/// and a key pressed since are other causes. A row's accessibility element
/// and its key do not come this way at all: SwiftUI gives both the row's
/// own action, not that of the button in here (SPEC §27, 2026-12-30). An
/// ordinary button that asks `mayOpen` itself needs an `accessibilityAction`
/// that does not.
struct RowButtonStyle: PrimitiveButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button(role: configuration.role) {
            if RowPress.mayOpen { configuration.trigger() }
        } label: {
            configuration.label
        }
        .buttonStyle(.plain)
    }
}

extension PrimitiveButtonStyle where Self == RowButtonStyle {
    /// For the button of a row that has a `contextMenu`; looks like `.plain`.
    static var row: RowButtonStyle { RowButtonStyle() }
}

/// The last time a finger was on the screen.
struct RowPress {
    /// How long a finger rests before the system shows a row's menu.
    static let menuTakes: TimeInterval = 0.5
    /// After a scroll a row acts at once or not at all.
    static var scrollTakes: TimeInterval {
        #if DEBUG
            if let held = PressStall.held { return held }
        #endif
        return 0.35
    }
    /// How often the app must have come round to its next piece of work,
    /// `stepTakes` apart at least, before an action after a long press has
    /// another cause, such as a key. A busy app comes round late, and its
    /// row's action comes no later than that.
    @MainActor static var steps: Int {
        #if DEBUG
            if let held = PressStall.held { return Int(held / stepTakes) }
        #endif
        return 20
    }
    static let stepTakes: TimeInterval = 0.05

    @MainActor fileprivate static var last = RowPress()
    /// The finger that is down, while one is.
    @MainActor fileprivate static weak var touch: UITouch?

    /// The last press. The button may act before the watcher has heard that
    /// the touch ended; the touch itself already knows.
    @MainActor static func latest() -> RowPress {
        guard let touch, touch.phase == .ended || touch.phase == .cancelled else { return last }
        var press = last
        press.end(at: touch.timestamp, taken: touch.phase == .cancelled, scrolled: touch.scrolls)
        return press
    }

    #if DEBUG
        /// When a finger last came down, for what the tests time by it.
        @MainActor static var lastBegan: TimeInterval { last.began }
    #endif

    /// Whether what a row does on a tap may be done now.
    @MainActor static var mayOpen: Bool {
        // If one of these runs, the source of an action cannot always be
        // told, and it must never be ignored.
        latest().opensRow(assisted: UIAccessibility.isVoiceOverRunning || UIAccessibility.isSwitchControlRunning)
    }

    /// The touch's own times, in seconds since the device started.
    private(set) var began: TimeInterval = 0
    private(set) var ended: TimeInterval?
    /// The system took the touch for something else: a menu, a drag.
    private(set) var taken = false
    /// The finger scrolled a list, so nothing slow is on its way: iOS
    /// brings up no menu then.
    private(set) var scrolled = false
    /// When the app heard that it ended.
    private var heard: TimeInterval = 0
    /// The press before this one opened nothing, and its row's action may
    /// still be on its way while this finger is down.
    private(set) var followsRefused = false
    /// Nothing of this press can still be on its way.
    private(set) var isOver = false

    mutating func begin(at time: TimeInterval) {
        let refused = !opensRow()
        let scroll = scrolled
        self = RowPress()
        began = time
        followsRefused = refused && !scroll
    }

    mutating func end(
        at time: TimeInterval, taken: Bool, scrolled: Bool = false,
        heard: TimeInterval = ProcessInfo.processInfo.systemUptime
    ) {
        ended = time
        self.taken = taken
        self.scrolled = scrolled
        self.heard = heard
    }

    /// Something else than a finger, a key or a pointer, was pressed since:
    /// what comes now is its doing. A finger that is still down is judged by
    /// itself when it lifts.
    mutating func pass() {
        followsRefused = false
        isOver = ended != nil
    }

    /// The press that began then has nothing on its way any more. A finger
    /// that came down since is still judged by itself.
    mutating func passed(_ press: TimeInterval) {
        if began == press { isOver = ended != nil } else { followsRefused = false }
    }

    /// Whether an action that comes now may open its row. `assisted`: while
    /// VoiceOver or Switch Control runs.
    func opensRow(assisted: Bool = false, now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> Bool {
        if isOver || assisted { return true }
        guard let ended else { return !followsRefused }
        if !taken && ended - began < Self.menuTakes { return true }
        return scrolled && now - heard >= Self.scrollTakes
    }

    /// Lets a refused press pass once the app has had the time to act on
    /// all of it. Each step waits for the one before to have run.
    @MainActor fileprivate static func letPass(_ press: TimeInterval, steps: Int) {
        DispatchQueue.main.asyncAfter(deadline: .now() + stepTakes) {
            if steps > 1 { letPass(press, steps: steps - 1) } else { last.passed(press) }
        }
    }
}

extension UITouch {
    /// Whether this finger scrolls a list or a page.
    fileprivate var scrolls: Bool {
        (gestureRecognizers ?? []).contains { recognizer in
            guard let scroll = recognizer.view as? UIScrollView, recognizer === scroll.panGestureRecognizer
            else { return false }
            return [.began, .changed, .ended].contains(recognizer.state)
        }
    }
}

/// Watches the window's keys for `RowPress`, and takes none.
private final class KeyWatcher: UIGestureRecognizer {
    init() {
        super.init(target: nil, action: nil)
        // Without them named, a recognizer hears of a remote's buttons only.
        allowedPressTypes = (0..<3000).map { NSNumber(value: $0) }
    }

    override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) { state = .failed }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent) {
        RowPress.last.pass()
        state = .failed
    }
}

/// Watches the window's touches for `RowPress`. It holds nothing back and
/// stops no other gesture, and so changes no tap, scroll, swipe or drag. It
/// recognizes one thing, a long press that ends on a `linkRow`, and only to
/// have that touch cancelled for the list below.
private final class PressWatcher: UIGestureRecognizer {
    init() {
        super.init(target: nil, action: nil)
        delaysTouchesBegan = false
        delaysTouchesEnded = false
    }

    override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        guard let touch = touches.first(where: { $0.type == .direct || $0.type == .pencil }) else {
            // A pointer's click is a cause of its own.
            RowPress.last.pass()
            return
        }
        RowPress.touch = touch
        RowPress.last.begin(at: touch.timestamp)
        #if DEBUG
            PressStall.after(touch)
        #endif
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        finish(touches, event, taken: false)
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        finish(touches, event, taken: true)
    }

    private func finish(_ touches: Set<UITouch>, _ event: UIEvent, taken: Bool) {
        var cancels = false
        if let watched = RowPress.touch, touches.contains(watched) {
            RowPress.last.end(at: watched.timestamp, taken: taken, scrolled: watched.scrolls)
            RowPress.touch = nil
            if !RowPress.last.opensRow(), !RowPress.last.scrolled {
                RowPress.letPass(RowPress.last.began, steps: RowPress.steps)
            }
            #if DEBUG
                PressStall.afterEnd()
                PressStall.activate(in: view)
            #endif
            cancels = !taken && !RowPress.last.opensRow() && isLinkRow(watched.view)
        }
        // Done with this round of touches; UIKit makes it ready for the next.
        if cancels {
            state = .recognized
        } else if event.allTouches?.allSatisfy({ $0.phase == .ended || $0.phase == .cancelled }) ?? true {
            state = .failed
        }
    }

    /// Whether a touch is on a marked row, and not on a switch or a button
    /// of its own inside it.
    private func isLinkRow(_ touched: UIView?) -> Bool {
        var view = touched
        while let here = view {
            if here is UIControl { return false }
            if here is UICollectionViewCell { return holdsMark(here) }
            view = here.superview
        }
        return false
    }

    private func holdsMark(_ view: UIView) -> Bool {
        view is LinkRowMark.Mark || view.subviews.contains(where: holdsMark)
    }
}

/// Puts one `PressWatcher` and one `KeyWatcher` on the window it is in.
private struct PressWatch: UIViewRepresentable {
    final class Finder: UIView {
        private let watchers = [PressWatcher(), KeyWatcher()]

        override func didMoveToWindow() {
            super.didMoveToWindow()
            for watcher in watchers {
                watcher.view?.removeGestureRecognizer(watcher)
                window?.addGestureRecognizer(watcher)
            }
        }
    }

    func makeUIView(context: Context) -> Finder {
        let view = Finder()
        view.isUserInteractionEnabled = false
        view.isAccessibilityElement = false
        return view
    }

    func updateUIView(_ view: Finder, context: Context) {}
}

/// Marks a list's row whose link has a long-press menu.
private struct LinkRowMark: UIViewRepresentable {
    final class Mark: UIView {}

    func makeUIView(context: Context) -> Mark {
        let view = Mark()
        view.isUserInteractionEnabled = false
        view.isAccessibilityElement = false
        return view
    }

    func updateUIView(_ view: Mark, context: Context) {}
}

extension View {
    /// For a `NavigationLink` with a `contextMenu` in a list. The link stays
    /// the system's own, which asks nobody before it goes: after a long
    /// press the list is told that the touch was cancelled.
    func linkRow() -> some View {
        background { LinkRowMark().accessibilityHidden(true) }
    }

    /// Once in each window, at its root: what `.buttonStyle(.row)` asks.
    func watchesPresses() -> some View {
        background { PressWatch().takesNoRoom() }
    }
}

#if DEBUG
    extension View {
        /// `-FerryPressKey Projects`: Command J is this row's own key. No key
        /// reaches a row in the simulator otherwise.
        @ViewBuilder func pressKey(_ name: String) -> some View {
            if LaunchArguments.string("FerryPressKey") == name {
                keyboardShortcut("j", modifiers: .command)
            } else {
                self
            }
        }
    }

    /// `-FerryPressStall 0.3,1.5`: the app stops answering 0.3 seconds after
    /// a finger comes down, for 1.5 seconds, as on a very busy device. A
    /// third number is a second stop, between the finger's end and what the
    /// row does then: as long as a slow device takes to bring up a menu. For
    /// the test that a long press then does not also open the row.
    private enum PressStall {
        /// `-FerryPressHeld 15`: for how many seconds what a finger did is
        /// refused, so that a test's key comes within that time.
        static var held: Double? { LaunchArguments.string("FerryPressHeld").flatMap(Double.init) }

        /// `-FerryPressActivates item.Notes`, or an element's label: as soon
        /// as a finger is up, the row is activated as VoiceOver, Switch
        /// Control, Voice Control and Full Keyboard Access do it, by its
        /// accessibility action.
        @MainActor static func activate(in window: UIView?) {
            guard let name = LaunchArguments.string("FerryPressActivates"), let window else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                _ = find(name, in: window, depth: 0)?.accessibilityActivate()
            }
        }

        @MainActor private static func find(_ name: String, in object: NSObject, depth: Int) -> NSObject? {
            let identifier =
                object.responds(to: Selector(("accessibilityIdentifier")))
                ? object.value(forKey: "accessibilityIdentifier") as? String : nil
            if identifier == name || object.accessibilityLabel == name, object.isAccessibilityElement {
                return object
            }
            guard depth < 60 else { return nil }
            var inside = (object.accessibilityElements ?? []).compactMap { $0 as? NSObject }
            if inside.isEmpty {
                let count = object.accessibilityElementCount()
                if count > 0, count < 1000 {
                    inside = (0..<count).compactMap { object.accessibilityElement(at: $0) as? NSObject }
                }
            }
            inside += (object as? UIView)?.subviews ?? []
            for next in inside {
                if let found = find(name, in: next, depth: depth + 1) { return found }
            }
            return nil
        }

        @MainActor static func afterEnd() {
            guard let words = LaunchArguments.string("FerryPressStall")?.split(separator: ","), words.count == 3,
                let length = Double(words[2])
            else { return }
            Thread.sleep(forTimeInterval: length)
        }

        @MainActor static func after(_ touch: UITouch) {
            guard let words = LaunchArguments.string("FerryPressStall")?.split(separator: ","), words.count >= 2,
                let wait = Double(words[0]), let length = Double(words[1])
            else { return }
            let late = ProcessInfo.processInfo.systemUptime - touch.timestamp
            DispatchQueue.main.asyncAfter(deadline: .now() + max(0, wait - late)) {
                Thread.sleep(forTimeInterval: length)
            }
        }
    }
#endif

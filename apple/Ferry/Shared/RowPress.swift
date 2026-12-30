import SwiftUI
import UIKit

/// A row that both opens on a tap and has a long-press menu.
///
/// On a busy device the finger can be down for long enough for the menu and
/// up again before the app has seen either, and then both happened: the
/// menu came up and the row opened behind it. How long the finger really
/// was down is in the touch's own times, which are the system's and not
/// those of a busy app. So a press as long as a menu takes never opens a
/// row, however late the app hears of it.
///
/// Everything that is not a finger is left alone: a pointer's click, the
/// keyboard, VoiceOver and Switch Control open the row as they always did.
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
    /// A button acts as its touch ends. What comes later than this has
    /// another cause, such as a key.
    static let belongs: TimeInterval = 0.35

    @MainActor fileprivate static var last = RowPress()
    /// The finger that is down, while one is.
    @MainActor fileprivate static weak var touch: UITouch?

    /// The last press. The button may act before the watcher has heard that
    /// the touch ended; the touch itself already knows.
    @MainActor static func latest() -> RowPress {
        guard let touch, touch.phase == .ended || touch.phase == .cancelled else { return last }
        var press = last
        press.end(
            at: touch.timestamp, taken: touch.phase == .cancelled, heard: ProcessInfo.processInfo.systemUptime)
        return press
    }

    #if DEBUG
        /// When a finger last came down, for what the tests time by it.
        @MainActor static var lastBegan: TimeInterval { last.began }
    #endif

    /// Whether what a row does on a tap may be done now.
    @MainActor static var mayOpen: Bool {
        latest().opensRow()
    }

    /// The touch's own times, in seconds since the device started.
    private(set) var began: TimeInterval = 0
    private(set) var ended: TimeInterval?
    /// When the app heard that it ended.
    private(set) var heard: TimeInterval = 0
    /// The system took the touch for something else: a menu, a drag.
    private(set) var taken = false

    mutating func begin(at time: TimeInterval) {
        self = RowPress()
        began = time
    }

    mutating func end(at time: TimeInterval, taken: Bool, heard: TimeInterval) {
        ended = time
        self.taken = taken
        self.heard = heard
    }

    /// Whether an action that comes now may open its row.
    func opensRow(now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> Bool {
        guard let ended, now - heard < Self.belongs else { return true }
        return !taken && ended - began < Self.menuTakes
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
        guard let touch = touches.first(where: { $0.type == .direct || $0.type == .pencil }) else { return }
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
            RowPress.last.end(at: watched.timestamp, taken: taken, heard: ProcessInfo.processInfo.systemUptime)
            RowPress.touch = nil
            cancels = !taken && !RowPress.mayOpen && isLinkRow(watched.view)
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

/// Puts one `PressWatcher` on the window it is in.
private struct PressWatch: UIViewRepresentable {
    final class Finder: UIView {
        private let watcher = PressWatcher()

        override func didMoveToWindow() {
            super.didMoveToWindow()
            watcher.view?.removeGestureRecognizer(watcher)
            window?.addGestureRecognizer(watcher)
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
    /// `-FerryPressStall 0.3,1.5`: the app stops answering 0.3 seconds after
    /// a finger comes down, for 1.5 seconds, as on a very busy device. For
    /// the test that a long press then does not also open the row.
    private enum PressStall {
        @MainActor static func after(_ touch: UITouch) {
            guard let words = LaunchArguments.string("FerryPressStall")?.split(separator: ","), words.count == 2,
                let wait = Double(words[0]), let length = Double(words[1])
            else { return }
            let late = ProcessInfo.processInfo.systemUptime - touch.timestamp
            DispatchQueue.main.asyncAfter(deadline: .now() + max(0, wait - late)) {
                Thread.sleep(forTimeInterval: length)
            }
        }
    }
#endif

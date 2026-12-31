import SwiftUI
import UIKit

/// Tells the window's deck which pane is in use: the one last touched, or
/// the one that the keyboard's or VoiceOver's focus is in. Before what is
/// touched hears of it, so that it already works in the pane in use.
///
/// A sheet over the window belongs to the pane it was opened from: what is
/// touched there changes nothing.
private struct PaneWatch: UIViewRepresentable {
    let deck: PaneDeck

    func makeUIView(context: Context) -> Finder {
        let view = Finder()
        view.deck = deck
        view.isUserInteractionEnabled = false
        view.isAccessibilityElement = false
        return view
    }

    func updateUIView(_ view: Finder, context: Context) { view.deck = deck }

    final class Finder: UIView {
        var deck: PaneDeck?
        private let watcher = TouchWatcher()

        override init(frame: CGRect) {
            super.init(frame: frame)
            watcher.touched = { [weak self] touch in self?.use(touch.view, at: touch.location(in: nil)) }
            // By selector: these come on the main thread, where this view is.
            let center = NotificationCenter.default
            for name in [
                UIAccessibility.elementFocusedNotification, UIFocusSystem.didUpdateNotification,
                UITextField.textDidBeginEditingNotification, UITextView.textDidBeginEditingNotification,
            ] {
                center.addObserver(self, selector: #selector(focusMoved(_:)), name: name, object: nil)
            }
        }

        @objc private func focusMoved(_ note: Notification) {
            focused(
                note.userInfo?[UIAccessibility.focusedElementUserInfoKey]
                    ?? note.userInfo?[UIFocusSystem.focusUpdateContextUserInfoKey] ?? note.object)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            watcher.view?.removeGestureRecognizer(watcher)
            window?.addGestureRecognizer(watcher)
        }

        private func focused(_ found: Any?) {
            guard let window else { return }
            if let context = found as? UIFocusUpdateContext {
                // A list's focus lands on a cell, SwiftUI's on an item of its own.
                if let view = context.nextFocusedView {
                    use(view, at: view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil))
                }
            } else if let view = found as? UIView {
                use(view, at: view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil))
            } else if let element = found as? NSObject {
                let frame = window.convert(element.accessibilityFrame, from: window.screen.coordinateSpace)
                guard !frame.isNull, window.bounds.intersects(frame) else { return }
                use(nil, at: CGPoint(x: frame.midX, y: frame.midY))
            }
        }

        private func use(_ view: UIView?, at point: CGPoint) {
            fileUsed(at: point)
            guard let window, let root = window.rootViewController, root.presentedViewController == nil else { return }
            if let view, !view.isDescendant(of: root.view) { return }
            let mirrored = effectiveUserInterfaceLayoutDirection == .rightToLeft
            let place = CGPoint(x: mirrored ? window.bounds.width - point.x : point.x, y: point.y)
            // The tab bar lies over the lower pane and belongs to neither.
            if isInTabBar(view) { return }
            if let id = deck?.pane(at: place) { deck?.use(id) }
        }

        /// Something is done in a file that is open, or in what stands over
        /// it (SPEC §10.5). A sheet over the window belongs to the pane in use.
        private func fileUsed(at point: CGPoint) {
            guard let deck else { return }
            let covered = window?.rootViewController?.presentedViewController != nil
            let mirrored = effectiveUserInterfaceLayoutDirection == .rightToLeft
            let place = CGPoint(x: mirrored ? bounds(of: window) - point.x : point.x, y: point.y)
            let id = covered ? nil : deck.pane(at: place)
            deck[id ?? deck.active].chrome.used()
        }

        private func bounds(of window: UIWindow?) -> CGFloat { window?.bounds.width ?? 0 }

        private func isInTabBar(_ view: UIView?) -> Bool {
            var here = view
            while let view = here {
                // The window's bar, with the strip docked to it. The tab
                // views inside the panes have theirs hidden.
                if view is UITabBar { return true }
                if let tabs = view.next as? UITabBarController, !tabs.isTabBarHidden { return true }
                here = view.superview
            }
            return false
        }
    }
}

/// Hears of each touch as it begins, holds nothing back and stops nothing.
private final class TouchWatcher: UIGestureRecognizer {
    var touched: ((UITouch) -> Void)?

    init() {
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
    }

    override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        if let touch = touches.first { touched?(touch) }
        state = .failed
    }
}

extension View {
    /// For a view that only has to be in the window. As large as the
    /// window it is found in place of a row: by VoiceOver under a finger,
    /// and by an interface test that asks what a tap would hit (SPEC §27).
    func takesNoRoom() -> some View {
        frame(width: 0, height: 0).accessibilityHidden(true)
    }

    /// Once in each window, at its root.
    func watchesPanes(_ deck: PaneDeck) -> some View {
        background { PaneWatch(deck: deck).takesNoRoom() }
    }

    /// How much of the window's foot the keyboard covers, as it begins to
    /// move. A keyboard that floats or is split covers no foot.
    func onKeyboardHeight(_ change: @escaping (CGFloat) -> Void) -> some View {
        background { KeyboardWatch(change: change).takesNoRoom() }
    }
}

extension View {
    /// Keeps a pane's content clear of the window's bar and strip the way a
    /// tab bar of its own would: as the safe area of the UIKit controller
    /// around it. SwiftUI's `safeAreaPadding` around a tab view or a
    /// navigation stack reaches the lists inside and nothing else: controls
    /// at a screen's foot stood under the bar (SPEC §27).
    ///
    /// Set inside the tab view or the stack that is to keep clear.
    ///
    /// - Parameter unseen: something lies over all of it. It is then hidden
    ///   from VoiceOver on that controller's own view: SwiftUI's
    ///   `accessibilityHidden` stops short of what UIKit holds inside.
    func keepsClear(foot: CGFloat, unseen: Bool = false) -> some View {
        background { FootKeeper(foot: foot, unseen: unseen).takesNoRoom() }
    }
}

private struct FootKeeper: UIViewRepresentable {
    let foot: CGFloat
    let unseen: Bool

    func makeUIView(context: Context) -> Finder {
        let view = Finder()
        view.isUserInteractionEnabled = false
        view.isAccessibilityElement = false
        return view
    }

    func updateUIView(_ view: Finder, context: Context) {
        view.foot = foot
        view.unseen = unseen
        view.set()
    }

    final class Finder: UIView {
        var foot: CGFloat = 0
        var unseen = false

        override func didMoveToWindow() {
            super.didMoveToWindow()
            set()
        }

        func set() {
            var here = next
            while let responder = here, !(responder is UITabBarController || responder is UINavigationController) {
                here = responder.next
            }
            guard let around = here as? UIViewController else { return }
            if around.additionalSafeAreaInsets.bottom != foot { around.additionalSafeAreaInsets.bottom = foot }
            if around.view.accessibilityElementsHidden != unseen { around.view.accessibilityElementsHidden = unseen }
        }
    }
}

private struct KeyboardWatch: UIViewRepresentable {
    let change: (CGFloat) -> Void

    func makeUIView(context: Context) -> Finder {
        let view = Finder()
        view.isUserInteractionEnabled = false
        view.change = change
        return view
    }

    func updateUIView(_ view: Finder, context: Context) { view.change = change }

    final class Finder: UIView {
        var change: ((CGFloat) -> Void)?
        private var last: CGFloat = 0

        override init(frame: CGRect) {
            super.init(frame: frame)
            for name in [UIResponder.keyboardWillChangeFrameNotification, UIResponder.keyboardWillHideNotification] {
                NotificationCenter.default.addObserver(
                    self, selector: #selector(keyboardMoves(_:)), name: name, object: nil)
            }
        }

        @objc private func keyboardMoves(_ note: Notification) {
            let hides = note.name == UIResponder.keyboardWillHideNotification
            moved(to: hides ? nil : note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        private func moved(to frame: CGRect?) {
            guard let window else { return }
            // What a sheet's field asks for is the sheet's matter.
            guard window.rootViewController?.presentedViewController == nil || frame == nil else { return }
            var height: CGFloat = 0
            if let frame {
                let here = window.convert(frame, from: window.screen.coordinateSpace)
                if here.maxY >= window.bounds.maxY - 1 { height = max(0, window.bounds.maxY - here.minY) }
            }
            guard height != last else { return }
            last = height
            change?(height)
        }
    }
}

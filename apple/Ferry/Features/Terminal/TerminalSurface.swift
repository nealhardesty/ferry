import SwiftTerm
import SwiftUI
import UIKit

/// The terminal itself: SwiftTerm's view (ARCHITECTURE §14) with Ferry's
/// rules on top. What is typed or shown here is never logged, kept or read
/// by anything but the person and the computer (SPEC §8.12).
final class TerminalSurface: TerminalView {
    /// Lines kept above the screen: enough to look back on a long build,
    /// and a bound on memory however much a program prints.
    static let scrollback = 10_000

    /// Something is to be pasted: the model looks at it first.
    var wantsPaste: ((String) -> Void)?
    /// Two fingers moved apart or together, as a factor.
    var pinched: ((CGFloat, Bool) -> Void)?
    /// Lines a finger scrolled: back when more than nothing.
    var scrolls: ((Int) -> Void)?
    /// The lines above the screen are kept by tmux on the computer, so a
    /// finger scrolls there. The library would send the arrow keys instead.
    var scrollsAtComputer = false {
        didSet {
            guard scrollsAtComputer != oldValue else { return }
            feed(text: scrollsAtComputer ? "\u{1b}[?1007l" : "\u{1b}[?1007h")
            glide?.cancel()
        }
    }
    private var scrolled: CGFloat = 0
    private var glide: Task<Void, Never>?
    /// Whether it may take the keyboard at all: not behind the app lock,
    /// and not once the session has ended.
    var takesKeyboard = true

    init(fontSize: CGFloat) {
        // The library can print what is typed when an environment variable
        // is set. Never in Ferry.
        TerminalView.textInputDebugEnabled = false
        var options = TerminalOptions()
        options.scrollback = Self.scrollback
        // A blinking one draws for ever, which costs the battery. A program
        // may still ask for it.
        options.cursorStyle = .steadyBlock
        // Pictures a program draws are kept small in all; files of the
        // device are never read for one.
        options.kittyGraphics.storageLimitBytesPerScreen = 16 * 1_048_576
        super.init(frame: .zero, font: Self.font(fontSize), options: options)
        // The keys are a row of the pane (`TerminalKeyRow`): an accessory
        // of the keyboard would lie across both panes.
        inputAccessoryView = nil
        bellStyle = .none
        optionAsMetaKey = true
        keyboardDismissMode = .none
        isAccessibilityElement = true
        accessibilityLabel = String(localized: "Terminal")
        accessibilityIdentifier = "terminal.screen"
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinch(_:))))
        let scroll = UIPanGestureRecognizer(target: self, action: #selector(scrollAtComputer(_:)))
        scroll.allowedScrollTypesMask = .all
        scroll.delegate = scrollGate
        addGestureRecognizer(scroll)
        applyColours()
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitAccessibilityContrast.self]) {
            (view: TerminalSurface, _) in view.applyColours()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    static func font(_ size: CGFloat) -> UIFont {
        .monospacedSystemFont(ofSize: size, weight: .regular)
    }

    private func applyColours() {
        let dark = traitCollection.userInterfaceStyle == .dark
        nativeForegroundColor = UIColor.label.resolvedColor(with: traitCollection)
        nativeBackgroundColor = UIColor.systemBackground.resolvedColor(with: traitCollection)
        installColors(TerminalPalette.colours(dark: dark))
    }

    // MARK: What the keyboard may do with what is typed

    /// The library switches off correction, spelling and smart marks. These
    /// too: nothing on the device completes, rewrites or learns a command.
    @objc var inlinePredictionType: UITextInlinePredictionType = .no
    @objc var writingToolsBehavior: UIWritingToolsBehavior = .none
    @objc var mathExpressionCompletionType: UITextMathExpressionCompletionType = .no

    // MARK: What the person does

    override var canBecomeFirstResponder: Bool { takesKeyboard && super.canBecomeFirstResponder }

    override func paste(_ sender: Any?) {
        guard takesKeyboard, let text = UIPasteboard.general.string, !text.isEmpty else { return }
        wantsPaste?(text)
    }

    @objc private func pinch(_ gesture: UIPinchGestureRecognizer) {
        switch gesture.state {
        case .changed: pinched?(gesture.scale, false)
        case .ended: pinched?(gesture.scale, true)
        default: break
        }
    }

    // MARK: Scrolling where tmux keeps the lines

    private let scrollGate = ScrollGate()

    /// Lets the gesture begin only where it has something to do, and beside
    /// the library's own.
    private final class ScrollGate: NSObject, UIGestureRecognizerDelegate {
        func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
            guard let surface = gesture.view as? TerminalSurface, surface.scrollsAtComputer,
                let pan = gesture as? UIPanGestureRecognizer
            else { return false }
            // A program there that asked for the mouse gets the wheel from
            // the library; letters that are marked are being marked.
            guard surface.terminalInputStateSnapshot()?.mouseMode == .off, !surface.hasActiveSelection else {
                return false
            }
            let speed = pan.velocity(in: surface)
            return abs(speed.y) >= abs(speed.x)
        }

        func gestureRecognizer(
            _ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
        ) -> Bool { other is UIPanGestureRecognizer }
    }

    @objc private func scrollAtComputer(_ gesture: UIPanGestureRecognizer) {
        switch gesture.state {
        case .began:
            glide?.cancel()
            scrolled = 0
            fallthrough
        case .changed:
            scroll(by: gesture.translation(in: self).y)
            gesture.setTranslation(.zero, in: self)
        case .ended:
            // It goes on a little, as every list does.
            var speed = gesture.velocity(in: self).y
            guard abs(speed) > 300, !UIAccessibility.isReduceMotionEnabled else { return }
            glide = Task { [weak self] in
                while abs(speed) > 60, !Task.isCancelled {
                    try? await Task.sleep(for: .milliseconds(33))
                    guard !Task.isCancelled else { return }
                    self?.scroll(by: speed * 0.033)
                    speed *= 0.9
                }
            }
        default: break
        }
    }

    private func scroll(by distance: CGFloat) {
        let rows = terminalInputStateSnapshot()?.dimensions.rows ?? 0
        guard rows > 0, bounds.height > 0 else { return }
        scrolled += distance / (bounds.height / CGFloat(rows))
        let lines = Int(scrolled)
        guard lines != 0 else { return }
        scrolled -= CGFloat(lines)
        scrolls?(lines)
    }

    /// VoiceOver's three fingers: a screen at a time.
    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        guard scrollsAtComputer, direction == .up || direction == .down else {
            return super.accessibilityScroll(direction)
        }
        let rows = max(2, (terminalInputStateSnapshot()?.dimensions.rows ?? 24) - 1)
        scrolls?(direction == .up ? rows : -rows)
        return true
    }

    // MARK: VoiceOver

    /// What is on the screen, without the empty lines under it.
    var visibleText: String {
        let lines = terminalStateSnapshot().visibleRows.map(\.text)
        let used = lines.lastIndex { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.map { $0 + 1 } ?? 0
        return lines.prefix(used).map { line in
            var line = line[...]
            while line.last == " " { line.removeLast() }
            return String(line)
        }.joined(separator: "\n")
    }

    override var accessibilityValue: String? {
        get { visibleText }
        set {}
    }
}

/// The sixteen colours programs ask for by number. The usual ones are made
/// for a black screen: their yellow and white cannot be read on a white
/// one, so there is a set for each, and every one of them can be read on
/// its own background (but for the two that are the background).
enum TerminalPalette {
    static let light: [UInt32] = [
        0x1D1D1F, 0xC0211B, 0x1E7A2E, 0x8A5A00, 0x0B5CAD, 0x8E3A9D, 0x0F7480, 0x6E6E73,
        0x55555A, 0xD0342C, 0x2A7E38, 0x946200, 0x1A6FC4, 0xA04BB0, 0x16808C, 0x8A8A8F,
    ]
    static let dark: [UInt32] = [
        0x3A3A3C, 0xFF6B63, 0x5BD672, 0xF0C24B, 0x6CB2FF, 0xDF8CF0, 0x63D2DE, 0xD1D1D6,
        0x8E8E93, 0xFF8A83, 0x7FE592, 0xFFD874, 0x93C7FF, 0xEBAAF7, 0x8CE3EC, 0xFFFFFF,
    ]

    static func colours(dark: Bool) -> [SwiftTerm.Color] {
        (dark ? Self.dark : light).map { hex in
            func part(_ shift: UInt32) -> UInt16 { UInt16((hex >> shift) & 0xFF) * 257 }
            return SwiftTerm.Color(red: part(16), green: part(8), blue: part(0))
        }
    }
}

/// Puts a model's surface on the screen. The view belongs to the model and
/// outlives this: going back to the folder and returning finds the terminal
/// as it was.
struct TerminalSurfaceView: UIViewRepresentable {
    let model: TerminalModel

    func makeUIView(context: Context) -> Holder {
        let holder = Holder()
        holder.hold(model.surface)
        return holder
    }

    func updateUIView(_ holder: Holder, context: Context) {
        holder.hold(model.surface)
    }

    /// The same surface can be asked for by a new screen before the old one
    /// is gone: whoever asked last has it.
    final class Holder: UIView {
        func hold(_ surface: TerminalSurface) {
            guard surface.superview !== self else { return }
            surface.frame = bounds
            surface.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            addSubview(surface)
        }
    }
}

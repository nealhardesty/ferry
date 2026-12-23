import SwiftUI
import UIKit

/// Lets the editor's toolbar reach the text view: find, go to a place,
/// undo and redo.
@MainActor
final class CodeTextController {
    fileprivate weak var view: CodeView?

    func find(replacing: Bool) {
        guard let interaction = view?.findInteraction else { return }
        if replacing {
            interaction.presentFindNavigator(showingReplace: true)
        } else {
            interaction.presentFindNavigator(showingReplace: false)
        }
    }

    func select(_ range: NSRange) {
        guard let view, range.location + range.length <= (view.text as NSString).length else { return }
        view.selectedRange = range
        view.scrollRangeToVisible(range)
    }

    func undo() { view?.undoManager?.undo() }
    func redo() { view?.undoManager?.redo() }
    func focus() { view?.becomeFirstResponder() }
    func endEditing() { view?.resignFirstResponder() }
}

/// The code editor (SPEC §22.2): monospaced text that follows the system's
/// text size, syntax colouring, line numbers, the system's find and
/// replace, undo, and a row of extra keys above the keyboard.
///
/// SPEC §22.2 names Runestone as the component. This is a text view of the
/// system's with pattern-based colouring, standing in until Runestone and
/// its tree-sitter grammars are brought in as a dependency; the editor's
/// model and screens do not depend on which it is.
struct CodeTextView: UIViewRepresentable {
    @Binding var text: String
    var isEditable: Bool
    var language: SyntaxLanguage
    var showsLineNumbers: Bool
    let controller: CodeTextController

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> CodeView {
        let view = CodeView(highlighter: SyntaxHighlighter(language: language))
        view.delegate = context.coordinator
        view.text = text
        view.isEditable = isEditable
        view.showsLineNumbers = showsLineNumbers
        view.inputAccessoryView = KeyRow(target: view)
        view.textChanged()
        controller.view = view
        return view
    }

    func updateUIView(_ view: CodeView, context: Context) {
        context.coordinator.parent = self
        if view.text != text {
            // A change from outside: a revert, another page, a reload.
            view.text = text
            view.textChanged()
        }
        if view.isEditable != isEditable {
            view.isEditable = isEditable
            if isEditable { view.becomeFirstResponder() } else { view.resignFirstResponder() }
        }
        view.showsLineNumbers = showsLineNumbers
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: CodeTextView

        init(_ parent: CodeTextView) {
            self.parent = parent
        }

        func textViewDidChange(_ textView: UITextView) {
            parent.text = textView.text
            (textView as? CodeView)?.textChanged()
        }
    }
}

/// The text view itself: TextKit 1, so the gutter can ask where each line
/// was laid out.
final class CodeView: UITextView {
    private let highlighter: SyntaxHighlighter
    private let gutter = LineGutter()
    private var lineStarts: [Int] = [0]
    private var colouring: Task<Void, Never>?

    var showsLineNumbers = true {
        didSet { if showsLineNumbers != oldValue { layoutGutter() } }
    }

    private var codeFont: UIFont {
        UIFontMetrics(forTextStyle: .body).scaledFont(for: .monospacedSystemFont(ofSize: 14, weight: .regular))
    }

    init(highlighter: SyntaxHighlighter) {
        self.highlighter = highlighter
        super.init(frame: .zero, textContainer: nil)
        // Forces TextKit 1: the gutter reads line fragments from the layout manager.
        _ = layoutManager
        font = codeFont
        adjustsFontForContentSizeCategory = true
        autocapitalizationType = .none
        autocorrectionType = .no
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        spellCheckingType = .no
        keyboardDismissMode = .interactive
        alwaysBounceVertical = true
        isFindInteractionEnabled = true
        backgroundColor = .systemBackground
        accessibilityIdentifier = "editor.text"
        gutter.owner = self
        addSubview(gutter)
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (view: CodeView, _) in
            view.font = view.codeFont
            view.recolour()
            view.layoutGutter()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    /// Call after the text changes: finds the lines again and, once typing
    /// pauses, colours them.
    func textChanged() {
        var starts = [0]
        let whole = text as NSString
        var location = 0
        while location < whole.length {
            let found = whole.range(of: "\n", range: NSRange(location: location, length: whole.length - location))
            if found.location == NSNotFound { break }
            location = found.location + 1
            starts.append(location)
        }
        lineStarts = starts
        layoutGutter()
        colouring?.cancel()
        colouring = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(120))
            guard !Task.isCancelled else { return }
            self?.recolour()
        }
    }

    private func recolour() {
        // Text being composed (an input method's marked text) is left alone.
        guard markedTextRange == nil, !highlighter.isPlain else { return }
        let selected = selectedRange
        highlighter.apply(to: textStorage, font: codeFont)
        selectedRange = selected
        typingAttributes = [.font: codeFont, .foregroundColor: UIColor.label]
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        layoutGutter()
    }

    private func layoutGutter() {
        gutter.isHidden = !showsLineNumbers
        let digits = max(2, String(lineStarts.count).count)
        let width = showsLineNumbers ? ceil(CGFloat(digits) * codeFont.pointSize * 0.62) + 14 : 0
        textContainerInset = UIEdgeInsets(top: 10, left: width + 6, bottom: 24, right: 8)
        // The gutter floats over the left edge as the text scrolls under it.
        gutter.frame = CGRect(x: contentOffset.x, y: contentOffset.y, width: width, height: bounds.height)
        gutter.font = codeFont
        gutter.setNeedsDisplay()
    }

    /// The number of the line that starts at a character, or nil when the
    /// character is in the middle of a wrapped line.
    fileprivate func lineNumber(startingAt character: Int) -> Int? {
        var low = 0
        var high = lineStarts.count - 1
        while low <= high {
            let middle = (low + high) / 2
            if lineStarts[middle] == character { return middle + 1 }
            if lineStarts[middle] < character { low = middle + 1 } else { high = middle - 1 }
        }
        return nil
    }

    fileprivate var lineTotal: Int { lineStarts.count }
}

/// Line numbers, drawn beside the lines the layout manager has on screen.
private final class LineGutter: UIView {
    weak var owner: CodeView?
    var font = UIFont.monospacedSystemFont(ofSize: 14, weight: .regular)

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        isUserInteractionEnabled = false
        contentMode = .redraw
        // The numbers are a visual aid; VoiceOver reads the text itself.
        isAccessibilityElement = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    override func draw(_ rect: CGRect) {
        guard let owner else { return }
        UIColor.secondarySystemBackground.setFill()
        UIRectFill(bounds)
        let manager = owner.layoutManager
        let container = owner.textContainer
        let inset = owner.textContainerInset
        let offset = owner.contentOffset
        let small = UIFont.monospacedDigitSystemFont(ofSize: font.pointSize * 0.8, weight: .regular)
        let attributes: [NSAttributedString.Key: Any] = [.font: small, .foregroundColor: UIColor.secondaryLabel]
        let visible = CGRect(x: 0, y: offset.y - inset.top, width: container.size.width, height: bounds.height)
        let glyphs = manager.glyphRange(forBoundingRect: visible, in: container)
        func number(_ line: Int, at y: CGFloat, height: CGFloat) {
            let text = String(line) as NSString
            let size = text.size(withAttributes: attributes)
            text.draw(
                at: CGPoint(x: bounds.width - size.width - 6, y: y + (height - size.height) / 2),
                withAttributes: attributes)
        }
        manager.enumerateLineFragments(forGlyphRange: glyphs) { fragment, _, _, range, _ in
            let character = manager.characterIndexForGlyph(at: range.location)
            if let line = owner.lineNumber(startingAt: character) {
                number(line, at: fragment.minY + inset.top - offset.y, height: fragment.height)
            }
        }
        // The empty last line after a final newline has its own fragment.
        let extra = manager.extraLineFragmentRect
        if extra.height > 0 {
            number(owner.lineTotal, at: extra.minY + inset.top - offset.y, height: extra.height)
        }
    }
}

/// A row of keys above the keyboard for what code needs and a phone's
/// keyboard buries (SPEC §22.2).
private final class KeyRow: UIToolbar {
    private weak var target: UITextView?

    init(target: UITextView) {
        self.target = target
        super.init(frame: CGRect(x: 0, y: 0, width: 320, height: 44))
        var items: [UIBarButtonItem] = []
        let tab = UIBarButtonItem(
            image: UIImage(systemName: "arrow.right.to.line"),
            primaryAction: UIAction { [weak self] _ in self?.insert("\t") })
        tab.accessibilityLabel = String(localized: "Tab")
        items.append(tab)
        for key in ["{", "}", "[", "]", "(", ")", "\"", "=", "/", "<", ">"] {
            let item = UIBarButtonItem(title: key, primaryAction: UIAction { [weak self] _ in self?.insert(key) })
            items.append(item)
        }
        items.append(.flexibleSpace())
        let hide = UIBarButtonItem(
            image: UIImage(systemName: "keyboard.chevron.compact.down"),
            primaryAction: UIAction { [weak self] _ in self?.target?.resignFirstResponder() })
        hide.accessibilityLabel = String(localized: "Hide Keyboard")
        items.append(hide)
        setItems(items, animated: false)
        sizeToFit()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    private func insert(_ text: String) {
        target?.insertText(text)
    }
}

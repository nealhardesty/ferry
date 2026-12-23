import Runestone
import SwiftUI
import UIKit

/// Lets the editor's toolbar reach the text view: find, go to a place,
/// undo and redo.
@MainActor
final class CodeTextController {
    fileprivate weak var view: EditorTextView?

    func find(replacing: Bool) {
        view?.findInteraction?.presentFindNavigator(showingReplace: replacing)
    }

    func select(_ range: NSRange) {
        guard let view, range.location + range.length <= (view.text as NSString).length else { return }
        view.selectedRange = range
        view.scrollRangeToVisible(range)
    }

    func undo() { view?.undoManager?.undo() }
    func redo() { view?.undoManager?.redo() }
    func focus() { _ = view?.becomeFirstResponder() }
    func endEditing() { _ = view?.resignFirstResponder() }
}

/// The code editor (SPEC §22.2): Runestone, which parses the text with
/// tree-sitter. Monospaced text at the system's text size, syntax
/// colouring, line numbers, the bracket that answers the one at the caret,
/// the system's find and replace, soft wrap, undo, and a row of extra keys
/// above the keyboard.
///
/// The editor's model and screens know none of this: they hand over a
/// string and are told when it changes.
struct CodeTextView: UIViewRepresentable {
    @Binding var text: String
    var isEditable: Bool
    var language: SyntaxLanguage
    var showsLineNumbers: Bool
    var wrapsLines = true
    let controller: CodeTextController

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> EditorTextView {
        let view = EditorTextView()
        view.editorDelegate = context.coordinator
        view.text = text
        context.coordinator.synced = text
        view.isEditable = isEditable
        view.showLineNumbers = showsLineNumbers
        view.isLineWrappingEnabled = wrapsLines
        view.inputAccessoryView = KeyRow(target: view)
        context.coordinator.setLanguage(language, on: view)
        controller.view = view
        return view
    }

    func updateUIView(_ view: EditorTextView, context: Context) {
        let coordinator = context.coordinator
        coordinator.parent = self
        if coordinator.synced != text {
            // A change from outside: a revert, another page, a draft put
            // back, a reload. The parse is kept; the text is replaced.
            coordinator.synced = text
            view.text = text
        }
        if view.isEditable != isEditable {
            view.isEditable = isEditable
            if isEditable { _ = view.becomeFirstResponder() } else { _ = view.resignFirstResponder() }
        }
        if view.showLineNumbers != showsLineNumbers { view.showLineNumbers = showsLineNumbers }
        if view.isLineWrappingEnabled != wrapsLines { view.isLineWrappingEnabled = wrapsLines }
        if coordinator.language != language { coordinator.setLanguage(language, on: view) }
    }

    @MainActor
    final class Coordinator: NSObject, TextViewDelegate {
        var parent: CodeTextView
        /// The text the view and the binding last agreed on.
        var synced = ""
        private(set) var language: SyntaxLanguage?
        private let embedded = EmbeddedLanguages()

        init(_ parent: CodeTextView) {
            self.parent = parent
        }

        /// Parsing a large file takes a moment and happens off the main
        /// thread: the text shows at once, plain, and is coloured when the
        /// parse is back.
        func setLanguage(_ language: SyntaxLanguage, on view: EditorTextView) {
            self.language = language
            if let grammar = language.grammar {
                view.setLanguageMode(TreeSitterLanguageMode(language: grammar, languageProvider: embedded))
            } else {
                view.setLanguageMode(PlainTextLanguageMode())
            }
        }

        func textViewDidChange(_ textView: TextView) {
            let now = textView.text
            synced = now
            parent.text = now
        }

        func textViewDidChangeSelection(_ textView: TextView) {
            (textView as? EditorTextView)?.markBrackets()
        }
    }
}

/// Runestone's text view, set up the way Ferry's editor wants it.
final class EditorTextView: TextView {
    private static let bracketPrefix = "ferry.bracket."

    override init(frame: CGRect) {
        super.init(frame: frame)
        theme = EditorTheme()
        backgroundColor = .systemBackground
        autocapitalizationType = .none
        autocorrectionType = .no
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        spellCheckingType = .no
        keyboardDismissMode = .interactive
        alwaysBounceVertical = true
        isFindInteractionEnabled = true
        lineSelectionDisplayType = .line
        lineHeightMultiplier = 1.15
        gutterLeadingPadding = 6
        gutterTrailingPadding = 6
        textContainerInset = UIEdgeInsets(top: 10, left: 6, bottom: 24, right: 8)
        verticalOverscrollFactor = 0.25
        characterPairs = [
            EditorPair(leading: "(", trailing: ")"), EditorPair(leading: "[", trailing: "]"),
            EditorPair(leading: "{", trailing: "}"), EditorPair(leading: "\"", trailing: "\""),
        ]
        indentStrategy = .space(length: 4)
        // One element that says what it is and what it holds, so VoiceOver
        // and the interface tests find the text under one name.
        isAccessibilityElement = true
        accessibilityIdentifier = "editor.text"
        accessibilityLabel = String(localized: "Text")
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (view: EditorTextView, _) in
            // The text follows the system's text size (SPEC §22.7).
            view.theme = EditorTheme()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    /// What VoiceOver reads and the tests compare. Capped: a five-megabyte
    /// value handed over on every question would stall both.
    override var accessibilityValue: String? {
        get {
            let whole = text
            return whole.count > 20_000 ? String(whole.prefix(20_000)) : whole
        }
        set { _ = newValue }
    }

    /// The two traits by which the system knows a text view it did not
    /// make: "takes text", and "is being typed in". UIKit gives them to its
    /// own text views and has no public name for either; they are bits, not
    /// calls. With them the system takes this for the text field it is
    /// (an interface test sees a `TextField`), and VoiceOver has the
    /// `UITextInput` this view already is to move through the text by.
    private static let takesText = UIAccessibilityTraits(rawValue: 0x0004_0000)
    private static let isBeingEdited = UIAccessibilityTraits(rawValue: 0x0020_0000)

    override var accessibilityTraits: UIAccessibilityTraits {
        get {
            guard isEditable else { return .staticText }
            return isFirstResponder ? [Self.takesText, Self.isBeingEdited] : Self.takesText
        }
        set { _ = newValue }
    }

    /// Shows the bracket that answers the one beside the caret
    /// (`BracketMatch`). Find's own marks are left as they are.
    func markBrackets() {
        var kept = highlightedRanges.filter { !$0.id.hasPrefix(Self.bracketPrefix) }
        let selection = selectedRange
        if selection.length == 0, let pair = BracketMatch.ranges(in: text as NSString, caret: selection.location) {
            let colour = UIColor.tintColor.withAlphaComponent(0.28)
            kept.append(HighlightedRange(id: Self.bracketPrefix + "a", range: pair.0, color: colour, cornerRadius: 3))
            kept.append(HighlightedRange(id: Self.bracketPrefix + "b", range: pair.1, color: colour, cornerRadius: 3))
        }
        if kept.map(\.id) != highlightedRanges.map(\.id) || kept.map(\.range) != highlightedRanges.map(\.range) {
            highlightedRanges = kept
        }
    }
}

private struct EditorPair: CharacterPair {
    let leading: String
    let trailing: String
}

/// A row of keys above the keyboard for what code needs and a phone's
/// keyboard buries (SPEC §22.2): tab, indent and outdent, undo and redo,
/// and the brackets. There are more keys than a phone is wide, so the row
/// scrolls; the key that puts the keyboard away stays at its end.
private final class KeyRow: UIInputView {
    private weak var target: EditorTextView?

    init(target: EditorTextView) {
        self.target = target
        super.init(frame: CGRect(x: 0, y: 0, width: 320, height: 46), inputViewStyle: .keyboard)
        allowsSelfSizing = false
        autoresizingMask = .flexibleWidth

        let keys = UIStackView()
        keys.axis = .horizontal
        keys.spacing = 6
        keys.translatesAutoresizingMaskIntoConstraints = false
        keys.addArrangedSubview(symbol("arrow.right.to.line", "Tab") { $0.insertText("\t") })
        keys.addArrangedSubview(symbol("decrease.indent", "Outdent") { $0.shiftLeft() })
        keys.addArrangedSubview(symbol("increase.indent", "Indent") { $0.shiftRight() })
        keys.addArrangedSubview(symbol("arrow.uturn.backward", "Undo") { $0.undoManager?.undo() })
        keys.addArrangedSubview(symbol("arrow.uturn.forward", "Redo") { $0.undoManager?.redo() })
        for key in ["{", "}", "[", "]", "(", ")", "\"", "'", "=", "/", "<", ">", "_", "#", "|", "&"] {
            keys.addArrangedSubview(character(key))
        }

        let scroll = UIScrollView()
        scroll.showsHorizontalScrollIndicator = false
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(keys)
        let hide = symbol("keyboard.chevron.compact.down", "Hide Keyboard") { _ = $0.resignFirstResponder() }
        hide.translatesAutoresizingMaskIntoConstraints = false
        addSubview(scroll)
        addSubview(hide)
        NSLayoutConstraint.activate([
            scroll.leadingAnchor.constraint(equalTo: safeAreaLayoutGuide.leadingAnchor, constant: 6),
            scroll.topAnchor.constraint(equalTo: topAnchor),
            scroll.bottomAnchor.constraint(equalTo: bottomAnchor),
            scroll.trailingAnchor.constraint(equalTo: hide.leadingAnchor, constant: -6),
            hide.trailingAnchor.constraint(equalTo: safeAreaLayoutGuide.trailingAnchor, constant: -6),
            hide.centerYAnchor.constraint(equalTo: centerYAnchor),
            keys.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            keys.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor),
            keys.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            keys.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
            keys.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    private func key(_ configuration: UIButton.Configuration, _ action: @escaping (EditorTextView) -> Void) -> UIButton
    {
        var configuration = configuration
        configuration.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 10, bottom: 6, trailing: 10)
        configuration.baseForegroundColor = .label
        configuration.background.backgroundColor = .tertiarySystemFill
        configuration.background.cornerRadius = 7
        let button = UIButton(
            configuration: configuration,
            primaryAction: UIAction { [weak self] _ in
                if let target = self?.target { action(target) }
            })
        // Wide enough for a finger (SPEC §22.7).
        button.widthAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        return button
    }

    private func symbol(_ name: String, _ label: String.LocalizationValue, _ action: @escaping (EditorTextView) -> Void)
        -> UIButton
    {
        var configuration = UIButton.Configuration.plain()
        configuration.image = UIImage(systemName: name)
        let button = key(configuration, action)
        button.accessibilityLabel = String(localized: label)
        return button
    }

    private func character(_ text: String) -> UIButton {
        var configuration = UIButton.Configuration.plain()
        var title = AttributedString(text)
        title.font = .monospacedSystemFont(ofSize: 17, weight: .medium)
        configuration.attributedTitle = title
        return key(configuration) { $0.insertText(text) }
    }
}

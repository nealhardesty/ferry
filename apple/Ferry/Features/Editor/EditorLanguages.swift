import Runestone
import TreeSitterBashRunestone
import TreeSitterCPPRunestone
import TreeSitterCRunestone
import TreeSitterCSSRunestone
import TreeSitterGoRunestone
import TreeSitterHTMLRunestone
import TreeSitterJSONRunestone
import TreeSitterJavaRunestone
import TreeSitterJavaScriptRunestone
import TreeSitterMarkdownInlineRunestone
import TreeSitterMarkdownRunestone
import TreeSitterPythonRunestone
import TreeSitterRustRunestone
import TreeSitterSwiftRunestone
import TreeSitterTOMLRunestone
import TreeSitterTypeScriptRunestone
import TreeSitterYAMLRunestone
import UIKit

/// The languages the editor colours (SPEC §22.2). Each is parsed by its
/// tree-sitter grammar, so colouring follows the structure of the text and
/// not a guess at it: a keyword inside a string is a string.
///
/// **Adding a language** is one product in `project.yml`, one case here,
/// its extensions in `init(extension:)` and its grammar in `grammar`.
enum SyntaxLanguage: String, Sendable, CaseIterable {
    case plain
    case swift
    case rust
    case c
    case cpp
    case java
    case go
    case javascript
    case typescript
    case python
    case shell
    case json
    case yaml
    case toml
    case html
    case css
    case markdown

    /// By extension, without the dot, any case. A type with no grammar of
    /// its own takes the nearest one where the two read alike (Kotlin and C#
    /// as Java, SCSS as CSS, XML as HTML, an ini file as TOML), and is plain
    /// text where nothing is near (SQL, Ruby).
    init(extension ext: String) {
        switch ext.lowercased() {
        case "swift": self = .swift
        case "rs": self = .rust
        case "c", "h", "m": self = .c
        case "cpp", "hpp", "cc", "cxx", "hh", "hxx", "mm": self = .cpp
        case "java", "kt", "kts", "cs", "dart": self = .java
        case "go": self = .go
        case "js", "jsx", "mjs", "cjs": self = .javascript
        case "ts", "tsx", "mts": self = .typescript
        case "py", "pyi": self = .python
        case "sh", "bash", "zsh", "fish", "mk", "dockerfile", "gitignore", "ferryignore": self = .shell
        case "json", "jsonl", "geojson", "webmanifest": self = .json
        case "yaml", "yml": self = .yaml
        case "toml", "lock", "xcconfig", "ini", "cfg", "conf", "env", "properties": self = .toml
        case "html", "htm", "xhtml", "xml", "plist", "svg": self = .html
        case "css", "scss", "less": self = .css
        case "md", "markdown", "mdown": self = .markdown
        default: self = .plain
        }
    }

    /// The grammar, or `nil` for plain text.
    var grammar: TreeSitterLanguage? {
        switch self {
        case .plain: nil
        case .swift: .swift
        case .rust: .rust
        case .c: .c
        case .cpp: .cpp
        case .java: .java
        case .go: .go
        case .javascript: .javaScript
        case .typescript: .typeScript
        case .python: .python
        case .shell: .bash
        case .json: .json
        case .yaml: .yaml
        case .toml: .toml
        case .html: .html
        case .css: .css
        case .markdown: .markdown
        }
    }

    /// The name a language goes by where one is embedded in another: the
    /// word after the fence of a Markdown code block, `<script>` in HTML.
    init(embedded name: String) {
        switch name.lowercased() {
        case "markdown_inline": self = .markdown
        case "javascript", "js", "jsx": self = .javascript
        case "typescript", "ts", "tsx": self = .typescript
        case "python", "py": self = .python
        case "bash", "sh", "shell", "zsh", "console": self = .shell
        case "c": self = .c
        case "cpp", "c++", "objc": self = .cpp
        case "yml": self = .yaml
        case "xml", "svg": self = .html
        case "kotlin", "csharp": self = .java
        case let other: self = SyntaxLanguage(rawValue: other) ?? SyntaxLanguage(extension: other)
        }
    }
}

/// Hands the editor the grammar of a language embedded in another: code
/// blocks in Markdown, scripts and styles in HTML.
final class EmbeddedLanguages: TreeSitterLanguageProvider {
    func treeSitterLanguage(named languageName: String) -> TreeSitterLanguage? {
        // Markdown is two grammars: blocks, and the text inside them.
        if languageName == "markdown_inline" { return .markdownInline }
        return SyntaxLanguage(embedded: languageName).grammar
    }
}

/// What a run of text is, as the editor colours it.
enum SyntaxToken: Sendable, CaseIterable {
    case comment
    case string
    case number
    case keyword
    case type
    case function
    case property
    case heading
    case emphasis
    case link
    case punctuation

    /// The token for one of the names the grammars' queries give a run of
    /// text: `keyword.function`, `string.special`, `text.title`. The first
    /// part decides; a longer name that needs its own answer is listed.
    init?(highlightName name: String) {
        switch name {
        case "text.title", "markup.heading": self = .heading
        case "text.emphasis", "text.strong", "markup.italic", "markup.bold": self = .emphasis
        case "text.uri", "text.reference", "markup.link", "string.special.url": self = .link
        case "text.literal", "markup.raw": self = .string
        case "punctuation.special": self = .keyword
        default:
            switch name.split(separator: ".").first.map(String.init) ?? "" {
            case "comment": self = .comment
            case "string", "character", "escape": self = .string
            case "number", "float", "boolean", "constant": self = .number
            case "keyword", "include", "conditional", "repeat", "exception", "label", "storageclass", "tag":
                self = .keyword
            case "type", "constructor", "namespace", "module": self = .type
            case "function", "method": self = .function
            case "property", "attribute", "field", "parameter": self = .property
            case "punctuation", "operator", "delimiter": self = .punctuation
            default: return nil
            }
        }
    }

    /// Colours with enough contrast on the system background in both
    /// appearances. A token is never told by colour alone in a way that
    /// matters: the text itself is the information.
    var colour: UIColor {
        switch self {
        case .comment: .secondaryLabel
        case .string: UIColor(light: 0xB3261E, dark: 0xFF8A80)
        case .number: UIColor(light: 0x9A4A00, dark: 0xFFB866)
        case .keyword: UIColor(light: 0x8A2BB5, dark: 0xD9A6FF)
        case .type: UIColor(light: 0x0B6E75, dark: 0x7FDDE4)
        case .function: UIColor(light: 0x1F56C4, dark: 0x8FB8FF)
        case .property: UIColor(light: 0x3F5A00, dark: 0xBFE07A)
        case .heading: .label
        case .emphasis: .label
        case .link: UIColor(light: 0x1F56C4, dark: 0x8FB8FF)
        case .punctuation: .secondaryLabel
        }
    }

    var traits: FontTraits {
        switch self {
        case .keyword, .heading: .bold
        case .emphasis, .comment: .italic
        default: []
        }
    }
}

extension UIColor {
    /// A colour for each appearance, as `0xRRGGBB`.
    convenience init(light: UInt32, dark: UInt32) {
        self.init { traits in
            let hex = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(
                red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
        }
    }
}

/// How the editor looks: the system's monospaced face at the user's text
/// size, the system's colours for the page, `SyntaxToken`'s for the text.
final class EditorTheme: Theme {
    let font: UIFont
    let lineNumberFont: UIFont
    let textColor = UIColor.label
    let gutterBackgroundColor = UIColor.secondarySystemBackground
    let gutterHairlineColor = UIColor.separator
    let lineNumberColor = UIColor.secondaryLabel
    let selectedLineBackgroundColor = UIColor.label.withAlphaComponent(0.05)
    let selectedLinesLineNumberColor = UIColor.label
    let selectedLinesGutterBackgroundColor = UIColor.secondarySystemBackground
    let invisibleCharactersColor = UIColor.tertiaryLabel
    let pageGuideHairlineColor = UIColor.separator
    let pageGuideBackgroundColor = UIColor.secondarySystemBackground
    let markedTextBackgroundColor = UIColor.label.withAlphaComponent(0.12)

    init(font: UIFont = EditorTheme.scaledFont()) {
        self.font = font
        lineNumberFont = .monospacedDigitSystemFont(ofSize: font.pointSize * 0.8, weight: .regular)
    }

    /// Monospaced, and as large as the user's text size asks (SPEC §22.7).
    static func scaledFont() -> UIFont {
        UIFontMetrics(forTextStyle: .body).scaledFont(for: .monospacedSystemFont(ofSize: 14, weight: .regular))
    }

    func textColor(for highlightName: String) -> UIColor? {
        SyntaxToken(highlightName: highlightName)?.colour
    }

    func fontTraits(for highlightName: String) -> FontTraits {
        SyntaxToken(highlightName: highlightName)?.traits ?? []
    }

    func highlightedRange(forFoundTextRange foundTextRange: NSRange, ofStyle style: UITextSearchFoundTextStyle)
        -> HighlightedRange?
    {
        switch style {
        case .found:
            HighlightedRange(range: foundTextRange, color: .systemYellow.withAlphaComponent(0.35), cornerRadius: 2)
        case .highlighted:
            HighlightedRange(range: foundTextRange, color: .systemOrange.withAlphaComponent(0.6), cornerRadius: 2)
        case .normal:
            nil
        @unknown default:
            nil
        }
    }
}

/// Finding the bracket that answers the one beside the caret.
enum BracketMatch {
    private static let pairs: [(open: unichar, close: unichar)] = [
        (0x28, 0x29), (0x5B, 0x5D), (0x7B, 0x7D),
    ]
    /// How far it looks: far enough for any function, not the whole of a
    /// five-megabyte file on every move of the caret.
    static let reach = 50_000

    /// The two brackets, when the caret is just after or just before one
    /// and its partner is found. Nesting is counted; what is inside strings
    /// and comments is not told apart, which is right nearly always and
    /// costs nothing.
    static func ranges(in text: NSString, caret: Int) -> (NSRange, NSRange)? {
        for at in [caret - 1, caret] where at >= 0 && at < text.length {
            let character = text.character(at: at)
            if let pair = pairs.first(where: { $0.open == character }) {
                if let other = scan(text, from: at, step: 1, own: pair.open, other: pair.close) {
                    return (NSRange(location: at, length: 1), NSRange(location: other, length: 1))
                }
            } else if let pair = pairs.first(where: { $0.close == character }) {
                if let other = scan(text, from: at, step: -1, own: pair.close, other: pair.open) {
                    return (NSRange(location: other, length: 1), NSRange(location: at, length: 1))
                }
            }
        }
        return nil
    }

    private static func scan(_ text: NSString, from start: Int, step: Int, own: unichar, other: unichar) -> Int? {
        var depth = 0
        var at = start
        var looked = 0
        while at >= 0, at < text.length, looked < reach {
            let character = text.character(at: at)
            if character == own {
                depth += 1
            } else if character == other {
                depth -= 1
                if depth == 0 { return at }
            }
            at += step
            looked += 1
        }
        return nil
    }
}

import UIKit

/// The languages the editor colours. Colouring is by pattern, not by
/// parsing: comments, strings, numbers, keywords and types, which is what
/// makes a file readable at a glance.
enum SyntaxLanguage: String, Sendable {
    case plain
    case swift
    case rust
    case cFamily
    case script
    case python
    case shell
    case json
    case yaml
    case toml
    case markup
    case css
    case markdown
    case sql

    init(extension ext: String) {
        switch ext.lowercased() {
        case "swift": self = .swift
        case "rs": self = .rust
        case "c", "h", "cpp", "hpp", "cc", "m", "mm", "java", "kt", "kts", "go", "dart", "cs": self = .cFamily
        case "js", "jsx", "ts", "tsx", "mjs": self = .script
        case "py", "rb": self = .python
        case "sh", "bash", "zsh", "fish", "mk", "dockerfile", "gitignore", "env", "conf", "ini", "cfg": self = .shell
        case "json": self = .json
        case "yaml", "yml": self = .yaml
        case "toml", "lock", "xcconfig": self = .toml
        case "html", "htm", "xml", "plist", "svg": self = .markup
        case "css", "scss", "less": self = .css
        case "md", "markdown", "mdown": self = .markdown
        case "sql": self = .sql
        default: self = .plain
        }
    }
}

/// What a run of text is.
enum SyntaxToken: Sendable, CaseIterable {
    case comment
    case string
    case number
    case keyword
    case type
    case heading
    case emphasis

    /// Colours with enough contrast on the system background in both
    /// appearances. The token is never told by colour alone in a way that
    /// matters: the text itself is the information.
    var colour: UIColor {
        switch self {
        case .comment: .secondaryLabel
        case .string: .systemRed
        case .number: .systemOrange
        case .keyword: .systemPurple
        case .type: .systemTeal
        case .heading: .systemBlue
        case .emphasis: .systemIndigo
        }
    }
}

struct SyntaxHighlighter: Sendable {
    /// Above this many UTF-16 units a file is shown plain: colouring the
    /// whole of a large file after every keystroke would make typing lag.
    static let limit = 300_000

    private struct Rule: @unchecked Sendable {
        let token: SyntaxToken
        let pattern: NSRegularExpression
    }

    private let rules: [Rule]

    init(language: SyntaxLanguage) {
        var rules: [Rule] = []
        func add(_ token: SyntaxToken, _ pattern: String, _ options: NSRegularExpression.Options = []) {
            if let made = try? NSRegularExpression(pattern: pattern, options: options) {
                rules.append(Rule(token: token, pattern: made))
            }
        }
        func words(_ list: String) -> String {
            "\\b(?:" + list.split(separator: " ").joined(separator: "|") + ")\\b"
        }
        let number = "\\b(?:0x[0-9A-Fa-f_]+|\\d[\\d_]*(?:\\.\\d+)?(?:[eE][+-]?\\d+)?)\\b"
        let doubleQuoted = "\"(?:\\\\.|[^\"\\\\\\n])*\""
        let singleQuoted = "'(?:\\\\.|[^'\\\\\\n])*'"
        let capitalised = "\\b[A-Z][A-Za-z0-9_]*\\b"
        let slashComments = "//[^\\n]*|/\\*[\\s\\S]*?\\*/"
        // Later rules win, so the order is: numbers, words, then strings
        // and comments over whatever they contain.
        switch language {
        case .plain:
            break
        case .swift:
            add(.number, number)
            add(.type, capitalised)
            add(
                .keyword,
                words(
                    "actor any as associatedtype async await break case catch class continue default defer do else "
                        + "enum extension fallthrough false fileprivate final for func guard if import in indirect init "
                        + "inout internal is let mutating nil nonisolated private protocol public repeat rethrows "
                        + "return self Self some static struct subscript super switch throw throws true try typealias "
                        + "var weak where while"))
            add(.string, doubleQuoted)
            add(.comment, slashComments)
        case .rust:
            add(.number, number)
            add(.type, capitalised)
            add(
                .keyword,
                words(
                    "as async await break const continue crate dyn else enum extern false fn for if impl in let loop "
                        + "match mod move mut pub ref return self Self static struct super trait true type unsafe use "
                        + "where while"))
            add(.string, doubleQuoted)
            add(.comment, slashComments)
        case .cFamily:
            add(.number, number)
            add(.type, capitalised)
            add(
                .keyword,
                words(
                    "auto bool break case catch char class const continue default do double else enum extern false "
                        + "final float for func fun go if import int interface long namespace new null nullptr package "
                        + "private protected public return short signed sizeof static struct switch this throw true try "
                        + "typedef unsigned val var void while"))
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.comment, slashComments)
        case .script:
            add(.number, number)
            add(.type, capitalised)
            add(
                .keyword,
                words(
                    "async await break case catch class const continue default delete do else export extends false "
                        + "finally for from function if import in instanceof interface let new null of return static "
                        + "super switch this throw true try type typeof undefined var void while yield"))
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.string, "`(?:\\\\.|[^`\\\\])*`")
            add(.comment, slashComments)
        case .python:
            add(.number, number)
            add(.type, capitalised)
            add(
                .keyword,
                words(
                    "and as assert async await begin break class continue def del do elif else elsif end except False "
                        + "finally for from global if import in is lambda module None nil nonlocal not or pass raise "
                        + "require return self then True try unless while with yield"))
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.comment, "#[^\\n]*")
        case .shell:
            add(.number, number)
            add(.keyword, words("case do done elif else esac export fi for function if in local return then while"))
            add(.type, "\\$\\{?[A-Za-z_][A-Za-z0-9_]*\\}?")
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.comment, "(?m)(?:^|\\s)#[^\\n]*")
        case .json:
            add(.number, "-?" + number)
            add(.keyword, words("true false null"))
            add(.string, doubleQuoted)
            add(.type, doubleQuoted + "(?=\\s*:)")
        case .yaml:
            add(.number, number)
            add(.keyword, words("true false null yes no on off"))
            add(.type, "(?m)^\\s*-?\\s*[A-Za-z0-9_.\\-]+(?=\\s*:)")
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.comment, "(?m)(?:^|\\s)#[^\\n]*")
        case .toml:
            add(.number, number)
            add(.keyword, words("true false"))
            add(.type, "(?m)^\\s*[A-Za-z0-9_.\\-]+(?=\\s*=)")
            add(.heading, "(?m)^\\s*\\[[^\\]\\n]*\\]+")
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.comment, "(?m)(?:^|\\s)(?:#|//)[^\\n]*")
        case .markup:
            add(.keyword, "</?[A-Za-z][A-Za-z0-9:.\\-]*|/?>")
            add(.type, "\\b[A-Za-z_:][A-Za-z0-9_:.\\-]*(?==)")
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.comment, "<!--[\\s\\S]*?-->")
        case .css:
            add(.number, "#[0-9A-Fa-f]{3,8}\\b|" + number + "(?:px|em|rem|%|vh|vw|s|ms|deg)?")
            add(.type, "(?m)[A-Za-z\\-]+(?=\\s*:)")
            add(.keyword, "(?m)^[^{}\\n]+(?=\\{)|@[A-Za-z\\-]+")
            add(.string, doubleQuoted)
            add(.string, singleQuoted)
            add(.comment, "/\\*[\\s\\S]*?\\*/")
        case .markdown:
            add(.emphasis, "\\*\\*[^*\\n]+\\*\\*|\\*[^*\\n]+\\*|_[^_\\n]+_")
            add(.type, "\\[[^\\]\\n]*\\]\\([^)\\n]*\\)")
            add(.keyword, "(?m)^\\s*(?:[-*+]|\\d+\\.)\\s")
            add(.comment, "(?m)^>[^\\n]*")
            add(.string, "`[^`\\n]+`|(?m)^```[\\s\\S]*?^```")
            add(.heading, "(?m)^#{1,6}\\s[^\\n]*")
        case .sql:
            add(.number, number)
            add(
                .keyword,
                words(
                    "select from where insert into values update set delete create table index view drop alter add "
                        + "join left right inner outer on group by order having limit offset union all and or not null "
                        + "is in as distinct primary key foreign references default"),
                [.caseInsensitive])
            add(.string, singleQuoted)
            add(.comment, "--[^\\n]*|/\\*[\\s\\S]*?\\*/")
        }
        self.rules = rules
    }

    var isPlain: Bool { rules.isEmpty }

    /// The runs to colour, in the order to apply them.
    func tokens(in text: String) -> [(range: NSRange, token: SyntaxToken)] {
        let whole = NSRange(location: 0, length: (text as NSString).length)
        guard whole.length <= Self.limit else { return [] }
        var found: [(NSRange, SyntaxToken)] = []
        for rule in rules {
            rule.pattern.enumerateMatches(in: text, range: whole) { match, _, _ in
                if let match { found.append((match.range, rule.token)) }
            }
        }
        return found
    }

    /// Colours a text storage in place.
    @MainActor
    func apply(to storage: NSTextStorage, font: UIFont) {
        let whole = NSRange(location: 0, length: storage.length)
        storage.beginEditing()
        storage.setAttributes([.font: font, .foregroundColor: UIColor.label], range: whole)
        for (range, token) in tokens(in: storage.string) {
            storage.addAttribute(.foregroundColor, value: token.colour, range: range)
            if token == .heading, let bold = font.fontDescriptor.withSymbolicTraits(.traitBold) {
                storage.addAttribute(.font, value: UIFont(descriptor: bold, size: font.pointSize), range: range)
            }
        }
        storage.endEditing()
    }
}

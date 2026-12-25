import Foundation

/// What a block quote in a page is for.
enum HandbookCalloutKind: Equatable, Sendable {
    /// Begins `**Note:**`.
    case note
    /// Begins `**Caution:**`.
    case caution
    /// Anything else.
    case quote
}

/// One block of a page, top to bottom.
enum HandbookBlock: Equatable, Sendable {
    case heading(level: Int, text: String)
    case paragraph(String)
    case bullets([String])
    case numbered([String])
    case callout(kind: HandbookCalloutKind, text: String)
    case table(header: [String], rows: [[String]])
    case rule
    case code(String)
}

/// The handbook's Markdown: the small part of the language its pages use,
/// read into blocks the app draws with its own views, so that a page
/// follows the text size and the colours of everything around it.
///
/// Headings, paragraphs, `-` lists, `1.` lists, `>` quotes, pipe tables,
/// `---` rules and fenced code. Text inside a block keeps its inline marks
/// (bold, italic, code, links); `inline(_:)` styles them.
enum HandbookMarkdown {
    static func blocks(_ markdown: String) -> [HandbookBlock] {
        let lines = markdown.components(separatedBy: .newlines)
        var blocks: [HandbookBlock] = []
        var index = 0

        while index < lines.count {
            let line = lines[index]
            let trimmed = line.trimmingCharacters(in: .whitespaces)

            if trimmed.isEmpty {
                index += 1
            } else if trimmed.hasPrefix("```") {
                var code: [String] = []
                index += 1
                while index < lines.count,
                    !lines[index].trimmingCharacters(in: .whitespaces).hasPrefix("```")
                {
                    code.append(lines[index])
                    index += 1
                }
                index += 1
                blocks.append(.code(code.joined(separator: "\n")))
            } else if let heading = heading(trimmed) {
                blocks.append(heading)
                index += 1
            } else if isRule(trimmed) {
                blocks.append(.rule)
                index += 1
            } else if trimmed.hasPrefix(">") {
                var parts: [String] = []
                while index < lines.count {
                    let next = lines[index].trimmingCharacters(in: .whitespaces)
                    guard next.hasPrefix(">") else { break }
                    parts.append(String(next.dropFirst()).trimmingCharacters(in: .whitespaces))
                    index += 1
                }
                blocks.append(callout(parts.filter { !$0.isEmpty }.joined(separator: " ")))
            } else if trimmed.hasPrefix("|") {
                var rows: [[String]] = []
                while index < lines.count {
                    let next = lines[index].trimmingCharacters(in: .whitespaces)
                    guard next.hasPrefix("|") else { break }
                    if !isTableDivider(next) { rows.append(cells(next)) }
                    index += 1
                }
                if let header = rows.first {
                    blocks.append(.table(header: header, rows: Array(rows.dropFirst())))
                }
            } else if bullet(trimmed) != nil {
                let items = list(lines, from: &index, item: bullet)
                blocks.append(.bullets(items))
            } else if number(trimmed) != nil {
                let items = list(lines, from: &index, item: number)
                blocks.append(.numbered(items))
            } else {
                var parts: [String] = []
                while index < lines.count {
                    let next = lines[index].trimmingCharacters(in: .whitespaces)
                    guard !next.isEmpty, !startsBlock(next) else { break }
                    parts.append(next)
                    index += 1
                }
                blocks.append(.paragraph(parts.joined(separator: " ")))
            }
        }
        return blocks
    }

    /// Text with its inline marks applied. Text that does not parse is
    /// shown as it was written.
    static func inline(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace)
        if let styled = try? AttributedString(markdown: text, options: options) {
            return styled
        }
        return AttributedString(text)
    }

    // MARK: Lines

    private static func heading(_ line: String) -> HandbookBlock? {
        for (prefix, level) in [("### ", 3), ("## ", 2), ("# ", 1)] where line.hasPrefix(prefix) {
            let text = String(line.dropFirst(prefix.count)).trimmingCharacters(in: .whitespaces)
            return .heading(level: level, text: text)
        }
        return nil
    }

    private static func isRule(_ line: String) -> Bool {
        line.count >= 3 && line.allSatisfy { $0 == "-" }
    }

    private static func isTableDivider(_ line: String) -> Bool {
        line.contains("-") && line.allSatisfy { $0 == "|" || $0 == "-" || $0 == ":" || $0 == " " }
    }

    private static func cells(_ line: String) -> [String] {
        var text = line
        if text.hasPrefix("|") { text.removeFirst() }
        if text.hasSuffix("|") { text.removeLast() }
        return text.components(separatedBy: "|").map { $0.trimmingCharacters(in: .whitespaces) }
    }

    /// The text of a `- ` item, or nil when the line is not one.
    private static func bullet(_ line: String) -> String? {
        guard line.hasPrefix("- ") else { return nil }
        return String(line.dropFirst(2)).trimmingCharacters(in: .whitespaces)
    }

    /// The text of a `1. ` item, or nil when the line is not one.
    private static func number(_ line: String) -> String? {
        let digits = line.prefix { $0.isASCII && $0.isNumber }
        guard !digits.isEmpty, digits.count <= 3 else { return nil }
        let rest = line.dropFirst(digits.count)
        guard rest.hasPrefix(". ") else { return nil }
        return String(rest.dropFirst(2)).trimmingCharacters(in: .whitespaces)
    }

    private static func startsBlock(_ line: String) -> Bool {
        line.hasPrefix("```") || line.hasPrefix(">") || line.hasPrefix("|") || heading(line) != nil
            || isRule(line) || bullet(line) != nil || number(line) != nil
    }

    /// Reads a list. A line that is not an item, and not the start of
    /// something else, carries on the item before it.
    private static func list(
        _ lines: [String], from index: inout Int, item: (String) -> String?
    ) -> [String] {
        var items: [String] = []
        while index < lines.count {
            let next = lines[index].trimmingCharacters(in: .whitespaces)
            if let text = item(next) {
                items.append(text)
            } else if !next.isEmpty, !startsBlock(next), let last = items.popLast() {
                items.append(last + " " + next)
            } else {
                break
            }
            index += 1
        }
        return items
    }

    private static func callout(_ text: String) -> HandbookBlock {
        let kinds: [(String, HandbookCalloutKind)] = [("**Note:**", .note), ("**Caution:**", .caution)]
        for (prefix, kind) in kinds where text.hasPrefix(prefix) {
            let rest = String(text.dropFirst(prefix.count)).trimmingCharacters(in: .whitespaces)
            return .callout(kind: kind, text: rest)
        }
        return .callout(kind: .quote, text: text)
    }
}

import Foundation

/// Markdown to HTML, for the Markdown viewer.
///
/// SPEC §22.1 has the core render Markdown, so both platforms show the
/// same thing; the core does not export that yet (ARCHITECTURE §9.7). This
/// stands in for it: the common subset, with every piece of text escaped,
/// so nothing in a file can become markup or script.
enum MarkdownHTML {
    static func page(_ markdown: String, title: String) -> String {
        """
        <!doctype html>
        <html>
        <head>
        <meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:">
        <title>\(escape(title))</title>
        <style>
        :root { color-scheme: light dark; }
        body { font: -apple-system-body; line-height: 1.5; margin: 1.2em; word-wrap: break-word; }
        h1, h2, h3, h4 { line-height: 1.2; margin: 1.2em 0 0.4em; }
        h1 { font: -apple-system-title1; font-weight: 700; }
        h2 { font: -apple-system-title2; font-weight: 700; }
        h3 { font: -apple-system-title3; font-weight: 600; }
        code, pre { font-family: ui-monospace, Menlo, monospace; font-size: 0.9em; }
        code { background: rgba(127, 127, 127, 0.16); padding: 0.1em 0.3em; border-radius: 4px; }
        pre { background: rgba(127, 127, 127, 0.12); padding: 0.9em; border-radius: 10px; overflow-x: auto; }
        pre code { background: none; padding: 0; }
        blockquote { margin: 0.8em 0; padding: 0.1em 1em; border-left: 3px solid rgba(127, 127, 127, 0.5); opacity: 0.85; }
        a { color: -apple-system-blue; }
        hr { border: none; border-top: 1px solid rgba(127, 127, 127, 0.4); margin: 1.5em 0; }
        table { border-collapse: collapse; }
        td, th { border: 1px solid rgba(127, 127, 127, 0.4); padding: 0.3em 0.7em; }
        </style>
        </head>
        <body>
        \(body(markdown))
        </body>
        </html>
        """
    }

    static func escape(_ text: String) -> String {
        text.replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
            .replacingOccurrences(of: "\"", with: "&quot;")
    }

    /// The blocks of a document: headings, lists, quotes, fenced code,
    /// rules and paragraphs.
    static func body(_ markdown: String) -> String {
        var out: [String] = []
        var paragraph: [String] = []
        var list: (tag: String, items: [String])?
        var quote: [String] = []
        var fence: [String]?

        func flushParagraph() {
            if !paragraph.isEmpty {
                out.append("<p>" + inline(paragraph.joined(separator: " ")) + "</p>")
                paragraph = []
            }
        }
        func flushList() {
            if let open = list {
                out.append(
                    "<\(open.tag)>" + open.items.map { "<li>" + inline($0) + "</li>" }.joined() + "</\(open.tag)>")
                list = nil
            }
        }
        func flushQuote() {
            if !quote.isEmpty {
                out.append("<blockquote><p>" + inline(quote.joined(separator: " ")) + "</p></blockquote>")
                quote = []
            }
        }
        func flushAll() {
            flushParagraph()
            flushList()
            flushQuote()
        }

        for raw in markdown.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n") {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if var lines = fence {
                if line.hasPrefix("```") {
                    out.append("<pre><code>" + escape(lines.joined(separator: "\n")) + "</code></pre>")
                    fence = nil
                } else {
                    lines.append(raw)
                    fence = lines
                }
                continue
            }
            if line.hasPrefix("```") {
                flushAll()
                fence = []
            } else if line.isEmpty {
                flushAll()
            } else if let heading = heading(line) {
                flushAll()
                out.append("<h\(heading.level)>" + inline(heading.text) + "</h\(heading.level)>")
            } else if line.count >= 3, Set(line).isSubset(of: ["-", " "]) || Set(line).isSubset(of: ["*", " "]),
                line.filter({ $0 != " " }).count >= 3
            {
                flushAll()
                out.append("<hr>")
            } else if line.hasPrefix(">") {
                flushParagraph()
                flushList()
                quote.append(String(line.dropFirst()).trimmingCharacters(in: .whitespaces))
            } else if let item = listItem(line) {
                flushParagraph()
                flushQuote()
                if list?.tag != item.tag { flushList() }
                list = (item.tag, (list?.items ?? []) + [item.text])
            } else {
                flushList()
                flushQuote()
                paragraph.append(line)
            }
        }
        if let lines = fence { out.append("<pre><code>" + escape(lines.joined(separator: "\n")) + "</code></pre>") }
        flushAll()
        return out.joined(separator: "\n")
    }

    private static func heading(_ line: String) -> (level: Int, text: String)? {
        let hashes = line.prefix { $0 == "#" }.count
        guard (1...6).contains(hashes), line.dropFirst(hashes).first == " " else { return nil }
        return (hashes, String(line.dropFirst(hashes + 1)))
    }

    private static func listItem(_ line: String) -> (tag: String, text: String)? {
        for marker in ["- ", "* ", "+ "] where line.hasPrefix(marker) {
            return ("ul", String(line.dropFirst(2)))
        }
        let digits = line.prefix { $0.isNumber }.count
        if digits > 0, line.dropFirst(digits).hasPrefix(". ") {
            return ("ol", String(line.dropFirst(digits + 2)))
        }
        return nil
    }

    /// Emphasis, code and links inside a line. The text is escaped first,
    /// so only the tags written here can appear.
    static func inline(_ text: String) -> String {
        var html = escape(text)
        func replace(_ pattern: String, _ template: String) {
            guard let regex = try? NSRegularExpression(pattern: pattern) else { return }
            html = regex.stringByReplacingMatches(
                in: html, range: NSRange(location: 0, length: (html as NSString).length), withTemplate: template)
        }
        replace("`([^`]+)`", "<code>$1</code>")
        replace("\\*\\*([^*]+)\\*\\*", "<strong>$1</strong>")
        replace("(?<![*\\w])\\*([^*]+)\\*(?![*\\w])", "<em>$1</em>")
        replace("(?<![_\\w])_([^_]+)_(?![_\\w])", "<em>$1</em>")
        // Only http, https and mailto links become links.
        replace("\\[([^\\]]+)\\]\\(((?:https?://|mailto:)[^)\\s]+)\\)", "<a href=\"$2\">$1</a>")
        return html
    }
}

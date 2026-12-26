import Foundation

/// The handbook (SPEC §22.5): short pages bundled with the app, searchable
/// and readable offline. Each is a Markdown file named `handbook-<id>.md`
/// in `Features/Handbook/Pages`, which the build copies into the bundle.
///
/// Nothing here touches the core.
struct HandbookLibrary: Sendable {
    /// The file name's prefix. Resources land at the top of the bundle,
    /// so the prefix is what says a file is a page.
    static let filePrefix = "handbook-"

    /// The pages bundled with the app.
    static let shared = HandbookLibrary(bundle: .main, pad: DeviceFolderName.isPad)

    /// Every page, in the order of `HandbookTopic`.
    let pages: [HandbookPage]

    /// A library of the pages given, for previews and tests.
    init(pages: [HandbookPage]) {
        self.pages = Self.ordered(pages)
    }

    /// The pages in a bundle. A file that cannot be read is left out.
    /// `pad`: the pages are written with the iPhone's name for Ferry's own
    /// folder, and an iPad reads its own (`DeviceFolderName`).
    init(bundle: Bundle, pad: Bool = false) {
        let files = bundle.urls(forResourcesWithExtension: "md", subdirectory: nil) ?? []
        var pages: [HandbookPage] = []
        for file in files {
            let stem = file.deletingPathExtension().lastPathComponent
            guard stem.hasPrefix(Self.filePrefix) else { continue }
            guard let text = try? String(contentsOf: file, encoding: .utf8) else { continue }
            pages.append(
                HandbookPage(
                    id: String(stem.dropFirst(Self.filePrefix.count)),
                    markdown: DeviceFolderName.fitted(text, pad: pad)))
        }
        self.pages = Self.ordered(pages)
    }

    func page(id: String) -> HandbookPage? {
        pages.first { $0.id == id }
    }

    func page(_ topic: HandbookTopic) -> HandbookPage? {
        page(id: topic.rawValue)
    }

    /// The pages that mention `query`, those with it in the title first.
    /// Upper and lower case, and accents, make no difference.
    func search(_ query: String) -> [HandbookHit] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else { return [] }
        var inTitle: [HandbookHit] = []
        var inBody: [HandbookHit] = []
        for page in pages {
            let snippet = Self.snippet(in: page, for: query)
            if Self.find(query, in: page.title) != nil {
                inTitle.append(HandbookHit(page: page, snippet: snippet))
            } else if let snippet {
                inBody.append(HandbookHit(page: page, snippet: snippet))
            }
        }
        return inTitle + inBody
    }

    // MARK: Helpers

    private static func ordered(_ pages: [HandbookPage]) -> [HandbookPage] {
        let order = HandbookTopic.allCases.map(\.rawValue)
        return pages.sorted { first, second in
            let a = order.firstIndex(of: first.id) ?? order.count
            let b = order.firstIndex(of: second.id) ?? order.count
            if a != b { return a < b }
            return first.title.localizedStandardCompare(second.title) == .orderedAscending
        }
    }

    private static func find(_ query: String, in text: String) -> Range<String.Index>? {
        text.range(of: query, options: [.caseInsensitive, .diacriticInsensitive])
    }

    /// The first line of the page that holds the match, cut to a length
    /// that fits under a title.
    private static func snippet(in page: HandbookPage, for query: String) -> String? {
        let lines = [page.summary] + page.body.components(separatedBy: .newlines)
        for raw in lines {
            let line = plain(raw)
            guard let match = find(query, in: line) else { continue }
            let before = 48
            let length = 140
            let offset = line.distance(from: line.startIndex, to: match.lowerBound)
            let start = line.index(line.startIndex, offsetBy: max(0, offset - before))
            let end = line.index(start, offsetBy: length, limitedBy: line.endIndex) ?? line.endIndex
            var text = String(line[start..<end]).trimmingCharacters(in: .whitespaces)
            if start > line.startIndex { text = "…" + text }
            if end < line.endIndex { text += "…" }
            return text
        }
        return nil
    }

    /// A line of Markdown as a person would read it aloud: without the
    /// marks that only shape it.
    static func plain(_ line: String) -> String {
        var text = line.trimmingCharacters(in: .whitespaces)
        for prefix in ["### ", "## ", "# ", "> ", "- "] where text.hasPrefix(prefix) {
            text = String(text.dropFirst(prefix.count))
        }
        text = text.replacingOccurrences(of: "**", with: "")
        text = text.replacingOccurrences(of: "`", with: "")
        text = text.replacingOccurrences(of: "|", with: " ")
        text = text.replacingOccurrences(of: "*", with: "")
        while text.contains("  ") {
            text = text.replacingOccurrences(of: "  ", with: " ")
        }
        return text.trimmingCharacters(in: .whitespaces)
    }
}

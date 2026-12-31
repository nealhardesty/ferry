import Foundation
import Observation
import PDFKit

/// One place where the words stand: a part of the page's text, or of what
/// was read in its picture.
struct PDFFound {
    let page: PDFPage
    let box: CGRect
    /// `nil` in a picture.
    let selection: PDFSelection?
}

/// Looking for words in a document (SPEC §22.10), a page at a time, so that
/// a long one stays in hand while it is looked through.
@MainActor
@Observable
final class PDFSearch {
    /// More than this are not collected: the words are too common to help.
    static let most = 500

    var text = "" { didSet { if text != oldValue { begin() } } }
    private(set) var found: [PDFFound] = []
    /// The one the person is at, from 0.
    private(set) var at: Int?
    private(set) var isLooking = false
    private(set) var stoppedShort = false

    @ObservationIgnored private var looking: Task<Void, Never>?
    @ObservationIgnored var document: () -> PDFDocument? = { nil }
    /// What was read in the picture of a page.
    @ObservationIgnored var scan: (Int) async -> [PDFLine]? = { _ in nil }
    @ObservationIgnored var startPage: () -> Int = { 0 }
    /// Shows what was found and goes to one of them.
    @ObservationIgnored var show: ([PDFFound], PDFFound?) -> Void = { _, _ in }

    /// Every way the words may stand in the text: in capitals or not, with
    /// or without accents, and over the end of a line.
    nonisolated static func pattern(_ text: String) -> NSRegularExpression? {
        let words = text.split(whereSeparator: \.isWhitespace)
            .map { NSRegularExpression.escapedPattern(for: plain(String($0))) }
        guard !words.isEmpty else { return nil }
        return try? NSRegularExpression(pattern: words.joined(separator: #"\s+"#), options: [.caseInsensitive])
    }

    /// Without its accents, each letter still in its place: where that
    /// cannot be done the text is left as it is.
    nonisolated static func plain(_ text: String) -> String {
        let folded = text.folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
        return (folded as NSString).length == (text as NSString).length ? folded : text
    }

    nonisolated static func matches(of pattern: NSRegularExpression, in text: String) -> [NSRange] {
        let plain = plain(text)
        return pattern.matches(in: plain, range: NSRange(location: 0, length: (plain as NSString).length)).map(\.range)
    }

    /// More words have come since: looks through all of it again.
    func again() { if !text.isEmpty { begin() } }

    private func begin() {
        looking?.cancel()
        found = []
        at = nil
        stoppedShort = false
        show([], nil)
        guard let pattern = Self.pattern(text), let document = document() else {
            isLooking = false
            return
        }
        isLooking = true
        let start = startPage()
        looking = Task {
            // While the next letter is being typed.
            try? await Task.sleep(for: .milliseconds(300))
            for index in 0..<document.pageCount {
                guard !Task.isCancelled else { return }
                if let page = document.page(at: index) {
                    let here: [PDFFound]
                    let read = await scan(index)
                    // Another word was typed, or the search closed, meanwhile.
                    guard !Task.isCancelled else { return }
                    if let lines = read {
                        let text = lines.map(\.text).joined(separator: "\n")
                        here = Self.matches(of: pattern, in: text).compactMap { range in
                            lines.lazy.compactMap { PDFLayout.part(range, of: $0) }.first
                                .map { PDFFound(page: page, box: $0, selection: nil) }
                        }
                    } else {
                        here = Self.matches(of: pattern, in: page.string ?? "").compactMap { range in
                            page.selection(for: range)
                                .map { PDFFound(page: page, box: $0.bounds(for: page), selection: $0) }
                        }
                    }
                    if !here.isEmpty {
                        found += here.prefix(Self.most - found.count)
                        // The first one from where the person is.
                        if at == nil, index >= start { go(to: found.count - min(here.count, found.count)) }
                    }
                }
                if found.count >= Self.most {
                    stoppedShort = true
                    break
                }
                await Task.yield()
            }
            guard !Task.isCancelled else { return }
            isLooking = false
            if at == nil, !found.isEmpty { go(to: 0) } else { show(found, nil) }
        }
    }

    func next() { if let at, !found.isEmpty { go(to: (at + 1) % found.count) } }
    func previous() { if let at, !found.isEmpty { go(to: (at + found.count - 1) % found.count) } }

    private func go(to index: Int) {
        guard found.indices.contains(index) else { return }
        at = index
        show(found, found[index])
    }

    func end() {
        looking?.cancel()
        isLooking = false
        text = ""
        found = []
        at = nil
        show([], nil)
    }
}

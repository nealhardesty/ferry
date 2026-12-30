import Foundation
import NaturalLanguage
import PDFKit

/// What a page says, put together again from its lines: paragraphs that
/// can be set in any size, and sentences that can be read aloud (SPEC
/// §22.10).
struct PDFPageText: Equatable, Sendable {
    struct Block: Equatable, Sendable, Identifiable {
        enum Kind: Sendable { case heading, body }
        /// Its place on the page, from 0.
        let id: Int
        let kind: Kind
        let text: String
        /// Which characters of the page each part of the text is made of, so
        /// that a sentence can be shown on the page itself.
        let pieces: [Piece]
    }

    struct Piece: Equatable, Sendable {
        /// Where it begins in the block, in UTF-16 units.
        let start: Int
        /// What it is of the page's own string.
        let page: NSRange
    }

    struct Sentence: Equatable, Sendable {
        let page: Int
        let block: Int
        /// In the block's text, in UTF-16 units.
        let range: NSRange
        let text: String
    }

    let page: Int
    let blocks: [Block]
    var isEmpty: Bool { blocks.isEmpty }

    /// Mostly in letters that run from right to left. PDFKit gives those in
    /// the order they are drawn in and not the one they are read in (tried
    /// on macOS 27.3): better none than words turned round.
    var isDoubtful: Bool {
        var (left, right) = (0, 0)
        for scalar in blocks.lazy.flatMap(\.text.unicodeScalars).prefix(4000) where scalar.properties.isAlphabetic {
            switch scalar.value {
            case 0x0590...0x08FF, 0xFB1D...0xFDFF, 0xFE70...0xFEFF: right += 1
            default: left += 1
            }
        }
        return right > 0 && right * 2 > left
    }

    var sentences: [Sentence] {
        blocks.flatMap { block -> [Sentence] in
            let tokenizer = NLTokenizer(unit: .sentence)
            tokenizer.string = block.text
            return tokenizer.tokens(for: block.text.startIndex..<block.text.endIndex).compactMap { range in
                let text = block.text[range].trimmingCharacters(in: .whitespacesAndNewlines)
                guard text.contains(where: { $0.isLetter || $0.isNumber }) else { return nil }
                return Sentence(page: page, block: block.id, range: NSRange(range, in: block.text), text: text)
            }
        }
    }

    /// The parts of the page's string that a part of a block stands for.
    static func onPage(_ range: NSRange, of block: Block) -> [NSRange] {
        block.pieces.compactMap { piece in
            let there = NSRange(location: piece.start, length: piece.page.length)
            guard let both = there.intersection(range), both.length > 0 else { return nil }
            return NSRange(location: piece.page.location + both.location - piece.start, length: both.length)
        }
    }
}

/// One printed line.
struct PDFLine: Equatable, Sendable {
    var text: String
    var box: CGRect
    var range: NSRange
}

enum PDFLayout {
    /// Lines to paragraphs. A line goes on where the one before it ended if
    /// it follows closely, is as tall, and the one before was full.
    static func blocks(_ lines: [PDFLine], page: CGRect) -> [PDFPageText.Block] {
        let lines = withoutPageNumber(lines, page: page)
        guard !lines.isEmpty else { return [] }
        let heights = lines.map(\.box.height).sorted()
        let usual = max(heights[heights.count / 2], 1)
        var made: [PDFPageText.Block] = []
        var text = ""
        var pieces: [PDFPageText.Piece] = []
        var isHeading = false
        var last: PDFLine?

        func close() {
            let isBlank = text.allSatisfy(\.isWhitespace)
            if !isBlank {
                made.append(.init(id: made.count, kind: isHeading ? .heading : .body, text: text, pieces: pieces))
            }
            text = ""
            pieces = []
        }

        for line in lines {
            let isTall = line.box.height > usual * 1.25 && line.text.count < 120
            if let before = last, goesOn(from: before, to: line, among: lines, usual: usual), isTall == isHeading {
                // A word that was parted at the end of the line.
                if text.hasSuffix("-"), let first = line.text.first, first.isLowercase,
                    text.dropLast().last?.isLetter == true
                {
                    text.removeLast()
                    if let piece = pieces.popLast(), piece.page.length > 1 {
                        pieces.append(
                            .init(
                                start: piece.start,
                                page: NSRange(location: piece.page.location, length: piece.page.length - 1)))
                    }
                } else if text.last?.isWhitespace == false, !isWrittenTogether(text.last, line.text.first) {
                    text += " "
                }
            } else {
                close()
                isHeading = isTall
            }
            pieces.append(.init(start: text.utf16.count, page: line.range))
            text += line.text
            last = line
        }
        close()
        return made
    }

    private static func goesOn(from before: PDFLine, to line: PDFLine, among lines: [PDFLine], usual: CGFloat) -> Bool {
        let gap = before.box.minY - line.box.maxY
        // Beside it or above it: another column, or another part.
        guard gap > -usual * 0.6, gap < usual * 0.75 else { return false }
        guard abs(before.box.height - line.box.height) < usual * 0.35 else { return false }
        // The lines that stand over each other are one column.
        let column = lines.filter { $0.box.minX < before.box.maxX && $0.box.maxX > before.box.minX }
        let right = column.map(\.box.maxX).max() ?? before.box.maxX
        let left = column.map(\.box.minX).min() ?? before.box.minX
        let width = max(right - left, 1)
        // Full to the edge the next line would have had to go past; from
        // right to left it is the other one.
        let isFull = before.box.width > width * 0.72
        // Set in: a paragraph begins.
        let isSetIn = line.box.minX - before.box.minX > usual * 0.7 && line.box.maxX > before.box.maxX - usual
        return isFull && !isSetIn
    }

    /// The column a point is in: the lines that stand over each other there,
    /// each about as far from the next as in any text.
    static func column(at point: CGPoint, of lines: [PDFLine]) -> CGRect? {
        guard
            let first = lines.firstIndex(where: {
                $0.box.insetBy(dx: -4, dy: -$0.box.height * 0.5).contains(point) && $0.text.count > 8
            })
        else { return nil }
        var box = lines[first].box
        var rest = lines
        rest.remove(at: first)
        var isGrowing = true
        while isGrowing {
            isGrowing = false
            rest.removeAll { line in
                let near = max(line.box.minY - box.maxY, box.minY - line.box.maxY) < line.box.height * 1.2
                let common = min(line.box.maxX, box.maxX) - max(line.box.minX, box.minX)
                // One that goes over two columns, a heading, is not of them.
                guard near, common > 0, line.box.width < box.width * 1.35 || box.width < line.box.height * 12 else {
                    return false
                }
                box = box.union(line.box)
                isGrowing = true
                return true
            }
        }
        return box
    }

    /// Chinese and Japanese have no space between the lines either.
    private static func isWrittenTogether(_ one: Character?, _ two: Character?) -> Bool {
        func isSuch(_ character: Character?) -> Bool {
            guard let value = character?.unicodeScalars.first?.value else { return false }
            return (0x3000...0x9FFF).contains(value) || (0xF900...0xFAFF).contains(value)
                || (0xFF00...0xFFEF).contains(value)
        }
        return isSuch(one) && isSuch(two)
    }

    /// The number at the head or the foot is the page's, not the text's.
    private static func withoutPageNumber(_ lines: [PDFLine], page: CGRect) -> [PDFLine] {
        lines.filter { line in
            let text = line.text.trimmingCharacters(in: .whitespaces)
            guard !text.isEmpty else { return false }
            let isAtEdge = line.box.midY < page.minY + page.height * 0.1 || line.box.midY > page.maxY - page.height * 0.1
            return !(isAtEdge && text.count <= 5 && text.allSatisfy(\.isNumber))
        }
    }
}

/// Reads the words of a document's pages away from the main thread, from a
/// copy of its own.
actor PDFWords {
    private let document: PDFDocument
    private var kept: [Int: PDFPageText] = [:]
    private var order: [Int] = []
    private static let most = 60

    init?(_ content: OpenedFile.Content, password: String?) {
        let found: PDFDocument? =
            switch content {
            case .file(let url): PDFDocument(url: url)
            case .memory(let data): PDFDocument(data: data)
            }
        guard let found else { return nil }
        if found.isLocked, !found.unlock(withPassword: password ?? "") { return nil }
        document = found
    }

    func text(of index: Int) -> PDFPageText {
        if let found = kept[index] { return found }
        let made = PDFPageText(
            page: index,
            blocks: document.page(at: index).map {
                PDFLayout.blocks(Self.lines(of: $0), page: $0.bounds(for: .cropBox))
            } ?? [])
        kept[index] = made
        order.append(index)
        if order.count > Self.most { kept[order.removeFirst()] = nil }
        return made
    }

    /// A document of its own with some of the pages: written by the system,
    /// from this copy, which the reader does not cut or color.
    func document(of pages: [Int]) -> Data? {
        let made = PDFDocument()
        for index in pages {
            guard let page = document.page(at: index)?.copy() as? PDFPage else { return nil }
            made.insert(page, at: made.pageCount)
        }
        return made.pageCount == 0 ? nil : made.dataRepresentation()
    }

    static func lines(of page: PDFPage) -> [PDFLine] {
        guard let whole = page.selection(for: NSRange(location: 0, length: page.numberOfCharacters)) else { return [] }
        return whole.selectionsByLine().compactMap { line in
            guard let text = line.string?.replacingOccurrences(of: "\n", with: " "),
                line.numberOfTextRanges(on: page) > 0
            else { return nil }
            return PDFLine(text: text, box: line.bounds(for: page), range: line.range(at: 0, on: page))
        }
    }
}

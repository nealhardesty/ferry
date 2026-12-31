import CoreGraphics
import FerryCore
import Foundation
import PDFKit
import Testing

@testable import Ferry

@Suite("Reading a PDF: its words")
struct PDFWordsTests {
    private let page = CGRect(x: 0, y: 0, width: 400, height: 600)

    /// Lines of a column, from the top down, 12 high and 14 apart.
    private func lines(_ texts: [(String, CGFloat)], x: CGFloat = 40, top: CGFloat = 500, height: CGFloat = 12)
        -> [PDFLine]
    {
        var start = 0
        return texts.enumerated().map { index, one in
            defer { start += one.0.utf16.count + 1 }
            return PDFLine(
                text: one.0, box: CGRect(x: x, y: top - CGFloat(index) * 14, width: one.1, height: height),
                range: NSRange(location: start, length: one.0.utf16.count))
        }
    }

    @Test("Lines become paragraphs, and a word parted at the end of a line is whole again")
    func paragraphs() {
        let made = PDFLayout.blocks(
            lines([("The harbour-", 200), ("master wrote. A", 200), ("letter.", 60), ("Next to it", 200)]), page: page)
        #expect(made.map(\.text) == ["The harbourmaster wrote. A letter.", "Next to it"])
    }

    @Test("A short line that ends in a comma goes on with a small letter, and no other short line does")
    func midSentence() {
        let made = PDFLayout.blocks(
            lines([
                ("It leaves when the tide is", 200), ("under two metres,", 90), ("and from the west otherwise", 200),
                ("apples", 40), ("pears,", 40), ("Plums", 200),
            ]), page: page)
        #expect(
            made.map(\.text) == [
                "It leaves when the tide is under two metres, and from the west otherwise apples", "pears,", "Plums",
            ])
    }

    @Test("A heading is one by its height, and the page's number is not text")
    func headings() {
        let head = lines([("On Crossing", 200)], top: 540, height: 20)
        let foot = lines([("17", 12)], x: 190, top: 20)
        let made = PDFLayout.blocks(
            head + lines([("It begins", 200), ("here", 40), ("and there", 90)]) + foot, page: page)
        #expect(made.map(\.kind) == [.heading, .body, .body])
        #expect(!made.contains { $0.text == "17" })
    }

    @Test("A sentence knows where it stands on the page")
    func sentences() throws {
        let made = PDFPageText(
            page: 0, blocks: PDFLayout.blocks(lines([("One is here. Two be-", 200), ("gins now.", 80)]), page: page))
        let sentences = made.sentences
        #expect(sentences.map(\.text) == ["One is here.", "Two begins now."])
        let places = PDFPageText.onPage(try #require(sentences.last).range, of: made.blocks[0])
        // "Two be" on the first line, without its hyphen, and all of the second.
        #expect(places == [NSRange(location: 13, length: 6), NSRange(location: 21, length: 9)])
    }

    @Test("Letters from right to left are not shown in the order PDFKit gives them")
    func doubtful() {
        #expect(PDFPageText.runsLeft("شلوم وحن 12 abc"))
        #expect(!PDFPageText.runsLeft("The word شلوم among many others in English"))
        let blocks = [PDFPageText.Block(id: 0, kind: .body, text: "ركابلا وحن", pieces: [])]
        #expect(PDFPageText(page: 0, blocks: blocks).isDoubtful)
        #expect(!PDFPageText(page: 0, blocks: blocks, isScan: true).isDoubtful)
    }

    @Test("Two taps fill the width with the column, and not with the one beside it")
    func columns() throws {
        let left = lines([("left column one", 150), ("left column two", 150)])
        let right = lines([("right column one", 150), ("right column two", 150)], x: 210)
        let box = try #require(PDFLayout.column(at: CGPoint(x: 100, y: 490), of: left + right))
        #expect(box.minX == 40 && box.maxX == 190 && box.height == 26)
        #expect(PDFLayout.column(at: CGPoint(x: 100, y: 100), of: left + right) == nil)
    }

    @Test("A line read in a picture lies where it is seen, however the page is turned", arguments: [0, 90, 180, 270])
    func turned(rotation: Int) {
        let line = PDFScanLine(text: "x", x: 0.1, y: 0.7, width: 0.5, height: 0.1)
        let box = CGRect(x: 10, y: 20, width: 400, height: 600)
        let there = PDFLayout.upright(line.box(rotation: rotation, page: box), rotation: rotation, page: box)
        let shown = rotation % 180 == 0 ? CGSize(width: 400, height: 600) : CGSize(width: 600, height: 400)
        #expect(abs(there.minX - 0.1 * shown.width) < 0.01 && abs(there.minY - 0.7 * shown.height) < 0.01)
        #expect(abs(there.width - 0.5 * shown.width) < 0.01 && abs(there.height - 0.1 * shown.height) < 0.01)
    }

    @Test("Pages by their numbers")
    func ranges() {
        #expect(PDFPageRange.pages("3, 8-10", count: 20) == [2, 7, 8, 9])
        #expect(PDFPageRange.pages("5–6,5", count: 20) == [4, 5])
        for wrong in ["", "0", "21", "8-3", "a", "3-", "1-2-3"] {
            #expect(PDFPageRange.pages(wrong, count: 20) == nil, "\(wrong)")
        }
    }

    @Test("Some pages become a document of their own, whose links lead to its own pages")
    func newDocument() async throws {
        let words = try #require(PDFWords(.memory(PreviewPDF.book(pages: 30)), password: nil))
        let made = try #require(await words.document(of: [21, 0]).flatMap { PDFDocument(data: $0) })
        #expect(made.pageCount == 2)
        #expect(made.page(at: 0)?.string?.contains("Chapter 3") == true)
        let link = made.page(at: 1)?.annotations.compactMap {
            $0.destination ?? ($0.action as? PDFActionGoTo)?.destination
        }
        #expect(link?.first?.page === made.page(at: 0))
        // Without its page, the link is gone: it would lead to a wrong one.
        let alone = try #require(await words.document(of: [0]).flatMap { PDFDocument(data: $0) })
        #expect(alone.page(at: 0)?.annotations.allSatisfy { $0.destination == nil } == true)
    }

    @Test("A page that is a picture has no words until they are read, and then has")
    func pictures() async throws {
        let data = PreviewPDF.scanned(PreviewPDF.book(pages: 3))
        let words = try #require(PDFWords(.memory(data), password: nil))
        let images = try #require(PDFImages(.memory(data), password: nil))
        #expect(await words.pagesWithoutText() == [0, 1, 2])
        #expect(await words.text(of: 1).isEmpty)
        let picture = try #require(await images.large(of: 1, side: 2400))
        guard let lines = await PDFScans.lines(in: picture), !lines.isEmpty else {
            withKnownIssue("this simulator recognizes no text") { Issue.record("nothing was recognized") }
            return
        }
        await words.take(scanned: [1: lines])
        #expect(await words.pagesWithoutText() == [0, 2])
        #expect(await words.text(of: 1).blocks.contains { $0.text.contains("Chapter 1") })
    }

    @Test("What was read is kept for the file as it is, and not for another version")
    func kept() async throws {
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let url = PDFScanStore.url(ItemPlace(locationId: 1, path: "Secret plans.pdf"), in: folder)
        #expect(!url.lastPathComponent.contains("Secret"))
        let lines = [3: [PDFScanLine(text: "a", x: 0, y: 0, width: 1, height: 1)]]
        await PDFScanStore.write(lines, to: url, stamp: "one")
        #expect(await PDFScanStore.read(url, stamp: "one") == lines)
        #expect(await PDFScanStore.read(url, stamp: "two") == nil)
    }
}

@MainActor
@Suite("Reading a PDF: through the book", .serialized)
struct PDFThroughTests {
    private func item(_ name: String, location: Int64 = 1) -> BrowseItem {
        BrowseItem(
            locationId: location, path: name, name: name, kind: .file, size: 1, modifiedMs: nil, version: nil,
            storeId: nil, hidden: false, readOnly: false, extension: "pdf", mark: nil, source: nil)
    }

    private func open(_ item: BrowseItem, _ core: PreviewCore?, isPrivate: Bool = false, pages: Int = 40) async
        -> PDFReader
    {
        let reader = PDFReader(item: item, core: core, keepsBookmarks: !isPrivate)
        reader.canvas.frame = CGRect(x: 0, y: 0, width: 700, height: 500)
        reader.canvas.layoutIfNeeded()
        await reader.open(.memory(PreviewPDF.book(pages: pages)), seen: FileStamp(item))
        reader.beginReading()
        return reader
    }

    @Test("The line through the book goes from the first page to the last, and back in a book from right to left")
    func scrubber() {
        #expect(PDFScrubber.page(at: 0, count: 240, isTurned: false) == 0)
        #expect(PDFScrubber.page(at: 1, count: 240, isTurned: false) == 239)
        #expect(PDFScrubber.page(at: 0, count: 240, isTurned: true) == 239)
        #expect(PDFScrubber.page(at: 7, count: 240, isTurned: false) == 239)
        #expect(PDFScrubber.page(at: 0.5, count: 1, isTurned: false) == 0)
        for page in [0, 1, 119, 239] {
            for turned in [true, false] {
                let part = PDFScrubber.part(of: page, count: 240, isTurned: turned)
                #expect(PDFScrubber.page(at: part, count: 240, isTurned: turned) == page)
            }
        }
    }

    @Test("What is under way is listed with its page, and nothing of a vault is")
    func underWay() async throws {
        let core = BrowseFixture.core()
        let reader = await open(item("Books/One.pdf"), core)
        reader.go(to: 9)
        await reader.isRemembered()
        reader.endReading()
        let secret = await open(item("Two.pdf", location: 7), core, isPrivate: true)
        secret.go(to: 9)
        await secret.isRemembered()
        secret.endReading()
        let listed = try await core.readingUnderWay(limit: 6)
        #expect(listed.map(\.path) == ["Books/One.pdf"])
        #expect(listed.first?.page == 9 && listed.first?.pages == 40)
        let picture = ReadingPictures.url(ItemPlace(locationId: 1, path: "Books/One.pdf"))
        for _ in 0..<100 where !FileManager.default.fileExists(atPath: picture.path) {
            try await Task.sleep(for: .milliseconds(50))
        }
        #expect(FileManager.default.fileExists(atPath: picture.path))
        let none = ReadingPictures.url(ItemPlace(locationId: 7, path: "Two.pdf"))
        #expect(!FileManager.default.fileExists(atPath: none.path), "a picture of a file in a vault")
        await ReadingPictures.forget(but: [])
        #expect(!FileManager.default.fileExists(atPath: picture.path))
    }

    @Test("Time left is told with a table of contents and enough to go by")
    func left() async throws {
        let core = BrowseFixture.core()
        let reader = await open(item("Books/Slow.pdf"), core)
        reader.go(to: 1)
        #expect(reader.minutesInChapter == nil, "a guess")
        for _ in 0..<5 { _ = try await core.readingPace(locationId: 1, path: "Books/Slow.pdf", ms: 60_000, pages: 1) }
        reader.endReading()
        reader.beginReading()
        for _ in 0..<40 where reader.pageMs == nil { try await Task.sleep(for: .milliseconds(25)) }
        // Pages 2 to 11 are its first chapter, a minute each.
        #expect(reader.minutesInChapter == 10)
        #expect(PDFReader.minutes(pages: 1, each: 5_000) == 1)
        reader.endReading()
    }

    @Test("As text the reader is at the same page, and that is remembered")
    func asText() async throws {
        let core = BrowseFixture.core()
        let reader = await open(item("Books/Text.pdf"), core)
        reader.go(to: 12)
        reader.setAsText(true)
        #expect(reader.page == 12 && reader.shownPages == [12])
        reader.turn(true)
        #expect(reader.page == 13)
        await reader.isRemembered()
        #expect(try await core.readingPlace(locationId: 1, path: "Books/Text.pdf").asText)
        reader.setAsText(false)
        #expect(reader.page == 13)
        reader.endReading()
    }

    @Test("A locked vault takes the words with it")
    func locked() async {
        let reader = await open(item("Two.pdf", location: 7), BrowseFixture.core(), isPrivate: true)
        #expect(await reader.text(of: 3)?.isEmpty == false)
        reader.speech.start(at: 3)
        reader.forgetWords()
        #expect(await reader.text(of: 3) == nil)
        #expect(reader.speech.state == .off && reader.speech.current == nil)
        reader.endReading()
    }

    @Test("Read Aloud and the player give way to each other, and leaving the document ends it")
    func speech() async throws {
        let reader = await open(item("Books/Aloud.pdf"), BrowseFixture.core())
        reader.speech.start(at: 11)
        for _ in 0..<200 where reader.speech.current == nil { try await Task.sleep(for: .milliseconds(25)) }
        #expect(reader.speech.current?.page == 11)
        #expect(!ScreenAwake.isHeld(by: reader), "the screen may go off while it is read aloud")
        NotificationCenter.default.post(name: .ferryPlayerStarted, object: nil)
        for _ in 0..<40 where reader.speech.state == .speaking { try await Task.sleep(for: .milliseconds(25)) }
        #expect(reader.speech.state == .paused)
        let before = reader.speech.current
        reader.speech.skip(true)
        #expect(reader.speech.current != before)
        reader.endReading()
        #expect(reader.speech.state == .off)
    }

    @Test("Paused before the first word, it still begins where it was asked to")
    func pausedEarly() async throws {
        let reader = await open(item("Books/Early.pdf"), BrowseFixture.core())
        reader.speech.start(at: 11)
        reader.speech.pause()
        try await Task.sleep(for: .milliseconds(200))
        #expect(reader.speech.current == nil && reader.speech.state == .paused)
        reader.speech.resume()
        for _ in 0..<200 where reader.speech.current == nil { try await Task.sleep(for: .milliseconds(25)) }
        #expect(reader.speech.current?.page == 11)
        reader.endReading()
    }

    private func waitForWords(_ speech: PDFSpeech) async throws {
        for _ in 0..<200 where speech.current == nil { try await Task.sleep(for: .milliseconds(25)) }
        #expect(speech.current != nil)
    }

    @Test("A sentence back from the first words, with only pictures before them, is no end")
    func backFromTheFirst() async throws {
        let reader = await open(item("Books/Cover.pdf"), BrowseFixture.core())
        let words = reader.speech.text
        reader.speech.text = { $0 < 11 ? nil : await words($0) }
        reader.speech.start(at: 11)
        try await waitForWords(reader.speech)
        reader.speech.pause()
        let first = reader.speech.current
        reader.speech.skip(false)
        try await Task.sleep(for: .milliseconds(200))
        #expect(reader.speech.state == .paused && reader.speech.current == first)
        reader.speech.resume()
        #expect(reader.speech.state == .speaking)
        reader.endReading()
    }

    @Test("A sentence back while the next page is on its way stays on this one")
    func backFromTheNext() async throws {
        let reader = await open(item("Books/Turn.pdf"), BrowseFixture.core())
        let words = reader.speech.text
        reader.speech.text = { page in
            // A page that takes its time, whoever has stopped waiting.
            if page == 12 { await Task.detached { try? await Task.sleep(for: .milliseconds(300)) }.value }
            return await words(page)
        }
        reader.speech.start(at: 11)
        try await waitForWords(reader.speech)
        reader.speech.pause()
        let all = try #require(await words(11)).sentences
        try #require(all.count > 1)
        for _ in all { reader.speech.skip(true) }
        reader.speech.skip(false)
        try await Task.sleep(for: .milliseconds(600))
        #expect(reader.speech.current?.page == 11)
        reader.endReading()
    }

    @Test("A search that was closed adds nothing any more")
    func closedSearch() async throws {
        let reader = await open(item("Books/Closed.pdf"), BrowseFixture.core())
        reader.search.scan = { _ in
            await Task.detached { try? await Task.sleep(for: .milliseconds(500)) }.value
            return nil
        }
        reader.search.text = "the"
        // In the middle of a page.
        try await Task.sleep(for: .milliseconds(500))
        reader.search.end()
        try await Task.sleep(for: .milliseconds(700))
        #expect(reader.search.found.isEmpty && reader.search.at == nil)
        reader.endReading()
    }

    @Test("It scrolls by itself as fast as was chosen, and not in leaps after a pause")
    func selfScroll() {
        #expect(PDFSelfScroll.step(speed: 100, height: 600, seconds: 0.05) == 3)
        #expect(PDFSelfScroll.step(speed: 100, height: 600, seconds: 30) == 6)
    }

    @Test("The edges are a thumb wide, and leave the middle")
    func edges() {
        #expect(PDFCanvas.edge(at: 10, width: 400) == true)
        #expect(PDFCanvas.edge(at: 390, width: 400) == false)
        #expect(PDFCanvas.edge(at: 200, width: 400) == nil)
        #expect(PDFCanvas.edge(at: 200, width: 1200) == nil)
    }
}

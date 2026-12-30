import CoreGraphics
import FerryCore
import Foundation
import PDFKit
import Testing

@testable import Ferry

@Suite("Reading a PDF: how the pages stand")
struct PDFSpreadTests {
    @Test("Two pages are 1 and 2, or 2 and 3 after a title page that is alone")
    func pairs() {
        #expect(PDFSpread.pages(with: 1, of: 9, in: .double, two: true) == [0, 1])
        #expect(PDFSpread.pages(with: 8, of: 9, in: .double, two: true) == [8])
        #expect(PDFSpread.pages(with: 0, of: 9, in: .doubleTitle, two: true) == [0])
        #expect(PDFSpread.pages(with: 2, of: 9, in: .doubleTitle, two: true) == [1, 2])
        #expect(PDFSpread.pages(with: 9, of: 10, in: .doubleTitle, two: true) == [9])
        #expect(PDFSpread.pages(with: 2, of: 9, in: .doubleTitle, two: false) == [2])
        #expect(PDFSpread.pages(with: 2, of: 9, in: .continuous, two: false) == [2])
    }

    @Test("A step goes to what stands next, and nowhere at the ends")
    func steps() {
        #expect(PDFSpread.step(true, from: 0, of: 9, in: .doubleTitle, two: true) == 1)
        #expect(PDFSpread.step(true, from: 2, of: 9, in: .doubleTitle, two: true) == 3)
        #expect(PDFSpread.step(false, from: 3, of: 9, in: .doubleTitle, two: true) == 1)
        #expect(PDFSpread.step(false, from: 2, of: 9, in: .doubleTitle, two: true) == 0)
        #expect(PDFSpread.step(false, from: 0, of: 9, in: .double, two: true) == nil)
        #expect(PDFSpread.step(true, from: 8, of: 9, in: .double, two: true) == nil)
        #expect(PDFSpread.step(true, from: 8, of: 9, in: .single, two: false) == nil)
        #expect(PDFSpread.step(true, from: 3, of: 9, in: .single, two: false) == 4)
    }

    @Test(
        "Two stand together where they can be read",
        arguments: [
            // An upright phone, the same on its side, an iPad both ways, and
            // half of an upright phone.
            (CGSize(width: 402, height: 700), false), (CGSize(width: 750, height: 330), true),
            (CGSize(width: 834, height: 1100), true), (CGSize(width: 1194, height: 750), true),
            (CGSize(width: 402, height: 280), true), (CGSize(width: 500, height: 1000), false),
        ])
    func room(size: CGSize, two: Bool) {
        #expect(PDFSpread.fitsTwo(page: CGSize(width: 595, height: 842), room: size) == two)
    }
}

@MainActor
@Suite("Reading a PDF: what is remembered")
struct PDFReaderTests {
    private func item(_ name: String, location: Int64 = 1) -> BrowseItem {
        BrowseItem(
            locationId: location, path: name, name: name, kind: .file, size: 1, modifiedMs: nil, version: nil,
            storeId: nil, hidden: false, readOnly: false, extension: "pdf", mark: nil, source: nil)
    }

    private func open(_ item: BrowseItem, _ core: PreviewCore?, pages: Int = 20) async -> PDFReader {
        let reader = PDFReader(item: item, core: core)
        reader.canvas.frame = CGRect(x: 0, y: 0, width: 700, height: 500)
        reader.canvas.layoutIfNeeded()
        await reader.open(.memory(PreviewPDF.book(pages: pages)))
        reader.beginReading()
        return reader
    }

    @Test("A file opens as it was left; a new one takes the layout chosen last")
    func remembered() async throws {
        let core = PreviewCore()
        let first = await open(item("a.pdf"), core)
        #expect(first.layout == .continuous && first.page == 0)
        first.choose(.double)
        first.go(to: 6)
        #expect(first.page == 6 && first.showsTwo)
        await first.isRemembered()

        let again = await open(item("a.pdf"), core)
        #expect(again.layout == .double && again.page == 6)
        let new = await open(item("b.pdf"), core)
        #expect(new.layout == .double && new.page == 0)

        // Shorter than it was: at its last page.
        let shorter = await open(item("a.pdf"), core, pages: 3)
        #expect(shorter.page == 2)
    }

    @Test("Of an entry of a zip nothing is remembered")
    func entries() async throws {
        let core = PreviewCore()
        let reader = await open(item("a.pdf"), nil)
        reader.choose(.single)
        reader.go(to: 3)
        #expect(try await core.readingPlace(locationId: 1, path: "a.pdf").page == 0)
    }

    @Test("What cannot be read says so")
    func damaged() async {
        let reader = PDFReader(item: item("a.pdf"))
        await reader.open(.memory(PreviewPDF.data(named: "Damaged.pdf")))
        #expect(reader.state == .unreadable)
    }

    @Test("Right to left, and the cut of the margins, are kept for the file and not for the next")
    func ways() async throws {
        let core = PreviewCore()
        let first = await open(item("a.pdf"), core)
        first.setRightToLeft(true)
        first.setTrimsMargins(true)
        await first.isRemembered()
        let again = await open(item("a.pdf"), core)
        #expect(again.isRightToLeft && again.trimsMargins)
        let other = await open(item("b.pdf"), core)
        #expect(!other.isRightToLeft && !other.trimsMargins)
    }

    @Test("A bookmark set in one pane is there in the other; in a vault there is none")
    func bookmarks() async throws {
        let core = PreviewCore()
        let (one, two) = (await open(item("a.pdf"), core), await open(item("a.pdf"), core))
        one.setBookmark(true, on: 3)
        for _ in 0..<100 where two.bookmarks.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        #expect(one.bookmarks == [3] && two.bookmarks == [3])

        let hidden = PDFReader(item: item("a.pdf"), core: core, keepsBookmarks: false)
        await hidden.open(.memory(PreviewPDF.book(pages: 5)))
        #expect(!hidden.canBookmark && hidden.bookmarks.isEmpty)
    }

    @Test("A document with a password opens with it alone")
    func passwords() async {
        let reader = PDFReader(item: item("a.pdf"))
        await reader.open(.memory(PreviewPDF.data(named: "Locked.pdf")))
        #expect(reader.state == .locked(wrong: false))
        await reader.unlock("no")
        #expect(reader.state == .locked(wrong: true))
        await reader.unlock("harbour")
        #expect(reader.state == .ready && reader.count == 8)
        #expect(await reader.images?.picture(of: 0, side: 100) != nil)
    }

    @Test("A pane that changes its size step by step leaves the scroll where it was")
    func resized() async throws {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 850)
        window.isHidden = false
        let reader = PDFReader(item: item("a.pdf"), core: PreviewCore())
        // Clear of the clock and of the bar at the foot.
        reader.canvas.frame = CGRect(x: 0, y: 100, width: 400, height: 700)
        window.addSubview(reader.canvas)
        window.layoutIfNeeded()
        await reader.open(.memory(PreviewPDF.book(pages: 20)))
        reader.beginReading()
        try await Task.sleep(for: .milliseconds(600))
        let page = try #require(reader.document?.page(at: 0))
        let top = { reader.canvas.pdf.convert(page.bounds(for: .cropBox), from: page).minY }
        let before = top()
        for height in stride(from: 700, through: 300, by: -50) {
            reader.canvas.frame.size.height = CGFloat(height)
            reader.canvas.layoutIfNeeded()
            #expect(abs(top() - before) < 12, "at \(height) the page went from \(before) to \(top())")
            try await Task.sleep(for: .milliseconds(16))
        }
        try await Task.sleep(for: .milliseconds(600))
        #expect(abs(top() - before) < 12, "the page went from \(before) to \(top())")
        #expect(reader.page == 0)
        // In the midst of a page, and wider: the same line stays at the top.
        reader.canvas.pdf.scrollViews.first?.contentOffset.y += 1500
        try await Task.sleep(for: .milliseconds(200))
        let place = try #require(reader.canvas.place)
        reader.canvas.frame.size = CGSize(width: 520, height: 400)
        reader.canvas.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(600))
        let after = try #require(reader.canvas.place)
        #expect(after.page === place.page && abs(after.point.y - place.point.y) < 6)
    }

    enum Act: String, CaseIterable, Sendable { case size, layout, jump, dark, direction }

    /// What a restless hand does: while a page still turns, the device is
    /// turned, another layout is chosen, a page is jumped to. The system's
    /// page turner ended the app there (SPEC §27, 2026-12-30).
    @Test(
        "What happens while a page turns is done when it has landed", arguments: Act.allCases,
        [ReadingLayout.single, .double, .doubleTitle])
    func restless(act: Act, layout: ReadingLayout) async throws {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 800, height: 700)
        window.isHidden = false
        defer { window.isHidden = true }
        let reader = PDFReader(item: item("a.pdf"), core: PreviewCore())
        reader.canvas.frame = window.bounds
        window.addSubview(reader.canvas)
        await reader.open(.memory(PreviewPDF.book(pages: 60)))
        reader.beginReading()
        reader.choose(layout)
        reader.go(to: 6)
        try await Task.sleep(for: .milliseconds(600))
        for wait in [30, 60, 90, 120, 150] {
            reader.choose(layout)
            try await Task.sleep(for: .milliseconds(400))
            let turner = try #require(PageTurn.turner(in: reader.canvas))
            let turn = try #require(PageTurn(turner))
            try await Task.sleep(for: .milliseconds(wait))
            switch act {
            case .size:
                let isWide = reader.canvas.bounds.width > 500
                reader.canvas.frame.size = isWide ? CGSize(width: 400, height: 760) : CGSize(width: 800, height: 700)
            case .layout: reader.choose(layout == .single ? .double : .single)
            case .jump: reader.go(to: 20 + wait / 5)
            case .dark: reader.setDark(!reader.isDark)
            case .direction: reader.setRightToLeft(!reader.isRightToLeft)
            }
            reader.canvas.layoutIfNeeded()
            // Of a new size the turner makes something itself: only Ferry's
            // own part has to wait.
            if act != .size { #expect(try await turn.landsUndisturbed() == true, "\(wait)") }
            try await Task.sleep(for: .milliseconds(900))
            let shown = try #require(reader.canvas.pdf.currentPage.flatMap { reader.document?.index(for: $0) })
            #expect(reader.shownPages.contains(shown), "\(wait): \(reader.shownPages) is said, \(shown) is shown")
            if act == .jump { #expect(reader.shownPages.contains(20 + wait / 5), "\(wait): at \(reader.shownPages)") }
        }
        reader.endReading()
    }

    @Test("Another version of the file is shown at the same page")
    func replaced() async {
        let reader = await open(item("a.pdf"), PreviewCore())
        reader.go(to: 8)
        await reader.replace(with: .memory(PreviewPDF.book(pages: 30)))
        #expect(reader.page == 8 && reader.count == 30)
        await reader.replace(with: .memory(PreviewPDF.book(pages: 5)))
        #expect(reader.page == 4)
    }

    @Test("The screen is held on while a document is read, and not after")
    func awake() async {
        let reader = await open(item("a.pdf"), PreviewCore())
        #expect(ScreenAwake.isHeld(by: reader) && UIApplication.shared.isIdleTimerDisabled)
        reader.endReading()
        #expect(!ScreenAwake.isHeld(by: reader))
    }

    @Test("A long document's pictures are not all kept, and the file is never written")
    func bounded() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).pdf")
        defer { try? FileManager.default.removeItem(at: url) }
        let made = PreviewPDF.book(pages: 600)
        try made.write(to: url)
        let reader = PDFReader(item: item("a.pdf"), core: PreviewCore())
        reader.canvas.frame = CGRect(x: 0, y: 0, width: 700, height: 500)
        reader.canvas.layoutIfNeeded()
        let before = Self.footprint()
        await reader.open(.file(url))
        reader.choose(.doubleTitle)
        reader.setTrimsMargins(true)
        reader.setDark(true)
        reader.setBookmark(true, on: 12)
        for page in 0..<600 { _ = await reader.images?.picture(of: page, side: 300) }
        for page in stride(from: 0, to: 600, by: 25) {
            reader.go(to: page)
            try await Task.sleep(for: .milliseconds(60))
        }
        let grown = Self.footprint() - before
        print("PDF of 600 pages: \(grown / 1_048_576) MB more")
        #expect(grown < 250 * 1_048_576)
        #expect(try Data(contentsOf: url) == made)
        reader.setDark(false)
    }

    private static func footprint() -> Int {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let result = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        return result == KERN_SUCCESS ? Int(info.phys_footprint) : 0
    }
}

@Suite("Reading a PDF: margins, search, contents")
struct PDFPartsTests {
    @Test("What is on a page is found, whatever the shade of its paper")
    func filled() {
        // Grey paper, with a dark block and a speck near the edge.
        func pixel(_ x: Int, _ y: Int) -> UInt8 {
            if (20..<60).contains(x), (30..<70).contains(y) { return 20 }
            return x == 95 && y == 50 ? 0 : 230
        }
        #expect(PDFTrim.filled(width: 100, height: 100, at: pixel) == CGRect(x: 20, y: 30, width: 76, height: 40))
        #expect(PDFTrim.filled(width: 100, height: 100, at: { _, _ in 230 }) == nil)
    }

    @Test("The pages are cut alike, and never into anything")
    func cut() {
        let page = CGRect(x: 0, y: 0, width: 400, height: 600)
        let usual = CGRect(x: 100, y: 100, width: 200, height: 400)
        // A short page as the full ones.
        #expect(
            PDFTrim.box(page: page, filled: CGRect(x: 120, y: 400, width: 50, height: 50), usual: usual)
                == CGRect(x: 90, y: 90, width: 220, height: 420))
        // One with a note in the margin only up to it; an empty one alike.
        #expect(PDFTrim.box(page: page, filled: CGRect(x: 5, y: 200, width: 250, height: 9), usual: usual).minX == 0)
        #expect(PDFTrim.box(page: page, filled: nil, usual: usual) == CGRect(x: 90, y: 90, width: 220, height: 420))
        #expect(PDFTrim.box(page: page, filled: nil, usual: nil) == page)
        #expect(PDFTrim.box(page: page, filled: CGRect(x: 200, y: 300, width: 1, height: 1), usual: nil) == page)
    }

    @Test("Words are found in capitals or not, with accents or not, over the end of a line")
    func words() throws {
        let text = "The Ångström\nunit, a.b"
        #expect(PDFSearch.matches(of: try #require(PDFSearch.pattern("angstrom UNIT")), in: text).count == 1)
        #expect(PDFSearch.matches(of: try #require(PDFSearch.pattern("a.b")), in: "aXb a.b").count == 1)
        #expect(PDFSearch.pattern("  ") == nil)
    }

    @MainActor
    @Test("The contents of a document are a list, in order")
    func chapters() throws {
        let document = try #require(PDFDocument(data: PreviewPDF.book(pages: 40)))
        let chapters = PDFChapter.list(document)
        #expect(chapters.map(\.title) == ["Chapter 1", "Chapter 2", "Chapter 3", "Chapter 4"])
        #expect(chapters.map(\.page) == [1, 11, 21, 31])
    }
}

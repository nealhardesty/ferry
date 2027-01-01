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

    @Test("Spreads are counted so that each page is in one", arguments: [ReadingLayout.single, .double, .doubleTitle])
    func places(layout: ReadingLayout) {
        for two in [true, false] {
            var next = 0
            for place in 0...PDFSpread.place(of: 8, in: layout, two: two) {
                let first = PDFSpread.firstPage(at: place, in: layout, two: two)
                let pages = PDFSpread.pages(with: first, of: 9, in: layout, two: two)
                #expect(first == next && pages.allSatisfy { PDFSpread.place(of: $0, in: layout, two: two) == place })
                next += pages.count
            }
            #expect(next == 9)
        }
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

    /// A reader on a window, where a row of pages comes to rest as it does on
    /// the screen.
    private func onScreen(
        _ data: Data, _ layout: ReadingLayout, size: CGSize = CGSize(width: 800, height: 700)
    ) async throws -> (PDFReader, UIWindow) {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: size)
        window.isHidden = false
        let reader = PDFReader(item: item("a.pdf"), core: PreviewCore())
        reader.canvas.frame = window.bounds
        window.addSubview(reader.canvas)
        window.layoutIfNeeded()
        await reader.open(.memory(data))
        reader.beginReading()
        reader.choose(layout)
        try await Task.sleep(for: .milliseconds(250))
        return (reader, window)
    }

    /// What is on the screen, and that the reader says the same.
    private func agree(_ reader: PDFReader, _ what: String) throws {
        let document = try #require(reader.document)
        let shown = reader.canvas.pdf.visiblePages.compactMap(\.number).sorted()
        // Zoomed in, one of two may be out of sight.
        let isAll = shown == reader.shownPages || (reader.canvas.zoom > 1 && Set(shown).isSubset(of: reader.shownPages))
        #expect(isAll && !shown.isEmpty, "\(what): \(reader.shownPages) is said, \(shown) is shown")
        let row = try #require(reader.canvas.row)
        #expect(row.scroll.isOnPage, "\(what): the pages stand askew")
        for case let sheet as PDFSheet in row.standing {
            #expect(sheet.original === document)
            #expect(sheet.currentPage.map { sheet.has($0) } == true, "\(what): a view is at a page of another")
        }
        #expect(row.standing.count <= 3, "\(what): \(row.standing.count) views")
        // Each view has a copy for itself (SPEC §27, 2026-12-31).
        let own = row.standing.compactMap { ($0 as? PDFSheet)?.document }.map(ObjectIdentifier.init)
        #expect(Set(own + [ObjectIdentifier(document)]).count == row.standing.count + 1, "\(what): a shared document")
    }

    @Test("A view never gets the same copy of a document twice, whatever is asked to be drawn again")
    func copies() async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 8), .continuous)
        defer {
            ReadingOptions.shared.choose(.white)
            window.isHidden = true
        }
        // Held here, or the next one may be made where the last one was.
        var seen: [PDFDocument] = [try #require(reader.document)]
        func look(_ what: Comment) {
            let views = (reader.canvas.row?.standing ?? [reader.canvas.scrolling]).compactMap { $0 as? PDFSheet }
            for copy in views.compactMap(\.document) {
                #expect(!seen.contains { $0 === copy }, what)
                #expect((copy as? PDFShownDocument)?.paper == (reader.document as? PDFShownDocument)?.paper, what)
                seen.append(copy)
            }
            #expect(!views.isEmpty && views.allSatisfy { $0.original === reader.document }, what)
        }
        look("the scroll")
        ReadingOptions.shared.choose(.black)
        try await Task.sleep(for: .milliseconds(250))
        look("the scroll on black")
        reader.choose(.single)
        try await Task.sleep(for: .milliseconds(250))
        look("single pages")
        ReadingOptions.shared.choose(.sepia)
        try await Task.sleep(for: .milliseconds(250))
        look("single pages on sepia")
        reader.choose(.continuous)
        try await Task.sleep(for: .milliseconds(250))
        look("the scroll again")
    }

    @Test(
        "The pages on screen are cut, and whole again, as those of the document are",
        arguments: [ReadingLayout.single, .continuous])
    func cut(layout: ReadingLayout) async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 8), layout)
        defer { window.isHidden = true }
        let page = try #require(reader.document?.page(at: 0))
        let whole = page.bounds(for: .cropBox)
        let shown = { reader.canvas.pdf.document?.page(at: 0)?.bounds(for: .cropBox) }
        reader.setTrimsMargins(true)
        for _ in 0..<200 where page.bounds(for: .cropBox) == whole { try await Task.sleep(for: .milliseconds(20)) }
        #expect(page.bounds(for: .cropBox) != whole)
        #expect(shown() == page.bounds(for: .cropBox))
        reader.setTrimsMargins(false)
        #expect(page.bounds(for: .cropBox) == whole && shown() == whole)
    }

    /// PDFKit laid a view out once more, a moment after its pages were cut,
    /// and ended the app where it had gone by then (SPEC §27, 2027-01-01).
    @Test(
        "A file may be closed in the moment in which its pages are cut, or whole again",
        arguments: [ReadingLayout.single, .double, .continuous])
    func closedWhileCut(layout: ReadingLayout) async throws {
        let data = PreviewPDF.book(pages: 8)
        for number in 0..<24 {
            let (reader, window) = try await onScreen(data, layout)
            let page = try #require(reader.document?.page(at: 0))
            let whole = page.bounds(for: .cropBox)
            reader.setTrimsMargins(true)
            for _ in 0..<400 where page.bounds(for: .cropBox) == whole { try await Task.sleep(for: .milliseconds(5)) }
            if number.isMultiple(of: 2) { reader.setTrimsMargins(false) }
            if number.isMultiple(of: 3) { reader.endReading() }
            if !number.isMultiple(of: 4) { reader.canvas.removeFromSuperview() }
            window.isHidden = true
        }
        try await Task.sleep(for: .milliseconds(500))
    }

    @Test("In a scroll what is found is marked on the pages in sight")
    func markedInScroll() async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 60), .continuous)
        defer { window.isHidden = true }
        reader.isFinding = true
        reader.search.text = "tickets"
        for _ in 0..<200 where reader.search.isLooking || reader.search.found.isEmpty {
            try await Task.sleep(for: .milliseconds(20))
        }
        for _ in 0..<4 {
            reader.search.next()
            try await Task.sleep(for: .milliseconds(600))
            let current = try #require(reader.search.at.map { reader.search.found[$0] })
            let lit = reader.canvas.scrolling.highlightedSelections ?? []
            let now = lit.filter { $0.color == .systemOrange }
            #expect(now.count == 1 && now.first?.pages.first?.number == current.page.number)
            #expect(lit.allSatisfy { $0.pages.allSatisfy { $0.document === reader.canvas.scrolling.document } })
        }
        reader.endFinding()
        #expect(reader.canvas.scrolling.highlightedSelections == nil)
    }

    enum Act: String, CaseIterable, Sendable { case size, layout, jump, dark, direction, trim, key }

    /// What a restless hand does: while a page still turns, the device is
    /// turned, another layout is chosen, a page is jumped to. The system's
    /// page turner ended the app there (SPEC §27, 2026-12-30).
    @Test(
        "Whatever happens while a page turns, what is said is what is shown", arguments: Act.allCases,
        [ReadingLayout.single, .double, .doubleTitle])
    func restless(act: Act, layout: ReadingLayout) async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 60), layout)
        defer { window.isHidden = true }
        reader.go(to: 6)
        for part in [0.1, 0.4, 0.6, 0.9] {
            reader.choose(layout)
            try await Task.sleep(for: .milliseconds(200))
            let scroll = try #require(reader.canvas.row).scroll
            try await PageSwipe.move(scroll, to: part)
            switch act {
            case .size:
                let isWide = reader.canvas.bounds.width > 500
                reader.canvas.frame.size = isWide ? CGSize(width: 400, height: 760) : CGSize(width: 800, height: 700)
            case .layout: reader.choose(layout == .single ? .double : .single)
            case .jump: reader.go(to: 20 + Int(part * 10))
            case .dark: ReadingOptions.shared.choose(reader.paper == .black ? .white : .black)
            case .direction: reader.setRightToLeft(!reader.isRightToLeft)
            case .trim: reader.setTrimsMargins(!reader.trimsMargins)
            case .key: reader.turn(true)
            }
            reader.canvas.layoutIfNeeded()
            if act == .size { try agree(reader, "\(act) at \(part), at once") }
            try await Task.sleep(for: .milliseconds(700))
            // A hosted Mac may still be turning the page then.
            for _ in 0..<50 {
                guard reader.canvas.zoom <= 1,
                    reader.canvas.pdf.visiblePages.compactMap(\.number).sorted() != reader.shownPages
                else { break }
                try await Task.sleep(for: .milliseconds(100))
            }
            try agree(reader, "\(act) at \(part)")
            if act == .jump { #expect(reader.shownPages.contains(20 + Int(part * 10))) }
        }
        ReadingOptions.shared.choose(.white)
        reader.endReading()
    }

    @Test("Swipes go from spread to spread, and end at the last", arguments: [false, true])
    func swiped(isRightToLeft: Bool) async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 8), .doubleTitle)
        defer { window.isHidden = true }
        reader.setRightToLeft(isRightToLeft)
        try await Task.sleep(for: .milliseconds(250))
        let scroll = try #require(reader.canvas.row).scroll
        for pages in [[1, 2], [3, 4], [5, 6], [7]] {
            try await PageSwipe.move(scroll, to: isRightToLeft ? -1 : 1)
            try await Task.sleep(for: .milliseconds(250))
            #expect(reader.shownPages == pages)
            try agree(reader, "\(pages)")
        }
        reader.turn(true)
        #expect(reader.shownPages == [7])
        // One right after the other, faster than they come to rest.
        for _ in 0..<3 { try await PageSwipe.move(scroll, to: isRightToLeft ? 1 : -1) }
        try await Task.sleep(for: .milliseconds(250))
        #expect(reader.shownPages == [1, 2])
    }

    /// The view that was tapped goes to the link's page by itself, though the
    /// page is another's.
    @Test("A link turns the row, and the view that had it stays", arguments: [ReadingLayout.single, .double])
    func linked(layout: ReadingLayout) async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 60), layout)
        defer { window.isHidden = true }
        let document = try #require(reader.document)
        let title = try #require(document.page(at: 0))
        let places = title.annotations.compactMap { $0.destination ?? ($0.action as? PDFActionGoTo)?.destination }
        let target = try #require(places.first)
        let index = document.index(for: try #require(target.page))
        #expect(index == 21)
        let ways: [(String, (PDFSheet) -> Void)] = [
            ("the link", { $0.go(to: target) }),
            ("a page", { $0.go(to: document.page(at: 21)!) }),
            ("a selection", { $0.go(to: document.page(at: 21)!.selection(for: NSRange(location: 0, length: 3))!) }),
            ("the last page", { $0.goToLastPage(nil) }),
            ("the next page", { $0.goToNextPage(nil) }),
        ]
        for (name, go) in ways {
            let sheet = reader.canvas.pdf
            go(sheet)
            try await Task.sleep(for: .milliseconds(500))
            #expect(reader.page > 0, "\(name) led nowhere")
            if name != "the last page", name != "the next page" { #expect(reader.shownPages.contains(21)) }
            try agree(reader, name)
            if abs(reader.page) > 2 {
                #expect(reader.cameFrom == 0, "\(name)")
                reader.goBack()
            } else {
                reader.go(to: 0)
            }
            try await Task.sleep(for: .milliseconds(250))
            #expect(reader.page == 0)
            try agree(reader, "back from \(name)")
        }
    }

    @Test("What is selected goes with its page, and what is found is marked on its own page alone")
    func marked() async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 60), .single)
        defer { window.isHidden = true }
        let first = reader.canvas.pdf
        first.setCurrentSelection(
            first.document?.page(at: 0)?.selection(for: NSRange(location: 0, length: 5)), animate: false)
        #expect(first.currentSelection != nil)
        try await PageSwipe.move(try #require(reader.canvas.row).scroll)
        try await Task.sleep(for: .milliseconds(250))
        #expect(reader.page == 1 && first.currentSelection == nil && reader.canvas.pdf.currentSelection == nil)

        reader.isFinding = true
        reader.search.text = "tickets"
        for _ in 0..<200 where reader.search.isLooking || reader.search.found.isEmpty {
            try await Task.sleep(for: .milliseconds(20))
        }
        for _ in 0..<4 {
            reader.search.next()
            try await Task.sleep(for: .milliseconds(200))
            try agree(reader, "a found word")
            let at = try #require(reader.search.at)
            let current = try #require(reader.search.found[at].selection)
            let page = try #require(current.pages.first)
            let now = reader.canvas.pdf.highlightedSelections?.first { $0.color == .systemOrange }
            let there = try #require(now?.pages.first)
            #expect(there.number == page.number && now?.range(at: 0, on: there) == current.range(at: 0, on: page))
            var marked = 0
            for case let sheet as PDFSheet in try #require(reader.canvas.row).standing {
                let marks = sheet.highlightedSelections ?? []
                #expect(marks.allSatisfy { $0.pages.allSatisfy(sheet.has) })
                marked += marks.count { $0.color == .systemOrange }
            }
            #expect(marked == 1)
        }
        reader.endFinding()
        #expect(reader.canvas.pdf.highlightedSelections == nil)
    }

    @Test("Every view has the document that was unlocked")
    func unlocked() async throws {
        let (reader, window) = try await onScreen(PreviewPDF.data(named: "Locked.pdf"), .single)
        defer { window.isHidden = true }
        #expect(reader.canvas.row == nil)
        await reader.unlock("harbour")
        reader.canvas.setNeedsLayout()
        try await Task.sleep(for: .milliseconds(300))
        try agree(reader, "unlocked")
        #expect(reader.canvas.row?.standing.count == 2 && reader.document?.isLocked == false)
    }

    private final class Held {
        weak var reader: PDFReader?
        weak var document: PDFDocument?
        weak var copy: PDFDocument?
        weak var sheet: PDFSheet?
        weak var row: PageRow?
    }

    @Test("A scan has words to select, and only a page without text is looked at for them", .timeLimit(.minutes(3)))
    func readsPictures() async throws {
        let scan = PreviewPDF.scanned(PreviewPDF.book(pages: 4))
        for layout in [ReadingLayout.single, .continuous] {
            let (reader, window) = try await onScreen(scan, layout)
            defer { window.isHidden = true }
            #expect(reader.canvas.pdf.readsPictures)
            // The same without it: what stops PDFKit's reading still does.
            // Opened anew, for copies of one document may share the words.
            let other = PDFSheet(readsPictures: false)
            other.frame = window.bounds
            window.insertSubview(other, at: 0)
            other.take(PDFDocument(data: scan))
            await BrowseFixture.eventually("the scan has no words", within: .seconds(60)) {
                (reader.canvas.pdf.currentPage?.string ?? "").count > 20
            }
            try await Task.sleep(for: .seconds(2))
            let unread = try #require(other.document?.page(at: 0))
            #expect(unread.numberOfCharacters == 0)
            other.take(nil)
        }
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 4), .single)
        defer { window.isHidden = true }
        let sheets = try #require(reader.canvas.row).standing.compactMap { $0 as? PDFSheet }
        #expect(!sheets.isEmpty && sheets.allSatisfy { !$0.readsPictures })
    }

    @Test("However many scans are shown at once, only so many are read", .timeLimit(.minutes(5)))
    func readsSoMany() async throws {
        let (reader, window) = try await onScreen(PreviewPDF.scanned(PreviewPDF.book(pages: 2)), .single)
        defer { window.isHidden = true }
        var made: [PDFSheet] = []
        for _ in 0..<PDFSheet.mostRead * 4 {
            let sheet = PDFSheet(readsPictures: true)
            sheet.frame = window.bounds
            window.insertSubview(sheet, at: 0)
            sheet.take(reader.document)
            made.append(sheet)
            #expect(PDFSheet.readNow <= PDFSheet.mostRead)
        }
        #expect(made.contains { !$0.readsPictures })
        try await Task.sleep(for: .milliseconds(500))
        for sheet in made {
            sheet.take(nil)
            sheet.removeFromSuperview()
        }
        made = []
        // None waits for good, and the next scan is read again.
        let clock = ContinuousClock.now
        while PDFSheet.readNow > 3, ContinuousClock.now - clock < .seconds(120) {
            try await Task.sleep(for: .milliseconds(100))
        }
        print("The scans were let go of after \(ContinuousClock.now - clock)")
        #expect(PDFSheet.readNow <= 3)
    }

    /// PDFKit's own view, shown and put away.
    private func plain(_ data: Data) async throws -> PDFDocument? {
        let document = PDFDocument(data: data)
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 760)
        let view = PDFView(frame: window.bounds)
        view.document = document
        window.addSubview(view)
        window.isHidden = false
        try await Task.sleep(for: .milliseconds(300))
        view.removeFromSuperview()
        window.isHidden = true
        return document
    }

    @Test(
        "Of thirty files opened one after the other, none is held when it is closed", .timeLimit(.minutes(10)))
    func forgotten() async throws {
        let data = PreviewPDF.book(pages: 30)
        var held: [Held] = []
        for number in 0..<30 {
            let one = Held()
            let (reader, window) = try await onScreen(data, ReadingLayout.offered[number % 4])
            reader.setTrimsMargins(number.isMultiple(of: 3))
            reader.search.text = number.isMultiple(of: 2) ? "tickets" : ""
            try await Task.sleep(for: .milliseconds(60))
            (one.reader, one.document, one.sheet, one.row) = (
                reader, reader.document, reader.canvas.pdf, reader.canvas.row
            )
            one.copy = reader.canvas.pdf.document
            reader.endReading()
            reader.canvas.removeFromSuperview()
            window.isHidden = true
            held.append(one)
        }
        let left = {
            held.count { $0.reader != nil || $0.document != nil || $0.copy != nil || $0.sheet != nil || $0.row != nil }
        }
        // PDFKit works at each page it has shown for the better part of a
        // second, one after the other, and holds them until then: those of
        // the tests before this one first. So a view with nothing of
        // Ferry's is shown last, and until that one is let go, PDFKit has
        // not come to the end. What is held long after it is held by Ferry.
        weak let last = try await plain(data)
        let clock = ContinuousClock.now
        var (fewest, since) = (left(), clock)
        while fewest > 0, last != nil || ContinuousClock.now - since < .seconds(150) {
            try await Task.sleep(for: .milliseconds(100))
            let now = left()
            if now < fewest || last != nil { (fewest, since) = (now, .now) }
        }
        print("Thirty files let go of after \(ContinuousClock.now - clock)")
        #expect(
            left() == 0,
            "readers \(held.count { $0.reader != nil }), documents \(held.count { $0.document != nil }), views \(held.count { $0.sheet != nil }), rows \(held.count { $0.row != nil })"
        )
    }

    @Test("Pages turned quickly do not pile up")
    func piled() async throws {
        let (reader, window) = try await onScreen(PreviewPDF.book(pages: 90), .single)
        defer { window.isHidden = true }
        let made = NSHashTable<PDFSheet>.weakObjects()
        let before = Self.footprint()
        var most = 0
        for _ in 0..<80 {
            reader.turn(true)
            try await Task.sleep(for: .milliseconds(120))
            for case let sheet as PDFSheet in reader.canvas.row?.standing ?? [] { made.add(sheet) }
            most = max(most, made.allObjects.count)
        }
        print("80 pages turned: at most \(most) views, \((Self.footprint() - before) / 1_048_576) MB more")
        #expect(most <= 6)
        try await Task.sleep(for: .milliseconds(600))
        try agree(reader, "after 80 pages")
    }

    @Test("Two taps fill the width with the column", arguments: [ReadingLayout.single, .continuous])
    func column(layout: ReadingLayout) async throws {
        let (reader, window) = try await onScreen(
            PreviewPDF.book(pages: 6), layout, size: CGSize(width: 400, height: 640))
        defer { window.isHidden = true }
        reader.go(to: 1)
        try await Task.sleep(for: .milliseconds(400))
        let view = reader.canvas.pdf
        let page = try #require(reader.document?.page(at: 1))
        let lines = PDFWords.lines(of: page)
        let line = try #require(lines.first { $0.text.contains("west pier") })
        let column = try #require(PDFLayout.column(at: CGPoint(x: line.box.midX, y: line.box.midY), of: lines))
        let point = view.convert(CGPoint(x: line.box.midX, y: line.box.midY), from: page)
        #expect(reader.canvas.wantsColumn?(point) == true)
        reader.canvas.fitColumn?(point)
        // Longer than the wait for a zoom that springs back.
        try await Task.sleep(for: .milliseconds(700))
        let seen = view.convert(column, from: page)
        #expect(seen.width > view.bounds.width * 0.9, "\(seen) in \(view.bounds)")
        #expect(seen.minX > -1 && seen.maxX < view.bounds.width + 1, "\(seen) in \(view.bounds)")
        #expect(view.bounds.contains(view.convert(CGPoint(x: line.box.midX, y: line.box.midY), from: page)))
        #expect(reader.canvas.wantsColumn?(point) == false, "the next two taps show the page whole")
    }

    @Test("A place that is found on a page zoomed in is brought into view, and the zoom stays")
    func foundWhileZoomed() async throws {
        let (reader, window) = try await onScreen(
            PreviewPDF.book(pages: 6), .single, size: CGSize(width: 400, height: 640))
        defer { window.isHidden = true }
        reader.go(to: 1)
        reader.zoom(by: 3)
        try await Task.sleep(for: .milliseconds(400))
        let view = reader.canvas.pdf
        let page = try #require(reader.document?.page(at: 1))
        let scale = view.scaleFactor
        #expect(scale > view.scaleFactorForSizeToFit * 2.9)
        for line in [PDFWords.lines(of: page).last, PDFWords.lines(of: page).first].compactMap(\.self) {
            view.go(to: line.box, on: page)
            try await Task.sleep(for: .milliseconds(100))
            #expect(view.scaleFactor == scale)
            #expect(view.convert(line.box, from: page).intersects(view.bounds), "\(line.text)")
            let word = try #require(page.selection(for: NSRange(location: line.range.location, length: 1)))
            view.go(to: word)
            #expect(view.scaleFactor == scale)
            #expect(view.bounds.contains(view.convert(word.bounds(for: page), from: page)), "\(line.text)")
        }
    }

    @Test("The search goes through pages zoomed in, and the zoom stays")
    func searchWhileZoomed() async throws {
        let (reader, window) = try await onScreen(
            PreviewPDF.book(pages: 6), .single, size: CGSize(width: 400, height: 640))
        defer { window.isHidden = true }
        reader.zoom(by: 3)
        reader.isFinding = true
        reader.search.text = "tickets"
        for _ in 0..<200 where reader.search.isLooking || reader.search.found.isEmpty {
            try await Task.sleep(for: .milliseconds(20))
        }
        #expect(reader.search.found.count == 10)
        for step in 0..<10 {
            // A page is turned with a slide.
            try await Task.sleep(for: .milliseconds(900))
            let at = try #require(reader.search.at)
            let current = try #require(reader.search.found[at].selection)
            let page = try #require(current.pages.first)
            let view = reader.canvas.pdf
            #expect(abs(view.scaleFactor / view.scaleFactorForSizeToFit - 3) < 0.01, "at the hit \(at), step \(step)")
            #expect(view.bounds.contains(view.convert(current.bounds(for: page), from: page)), "the hit \(step)")
            reader.search.next()
        }
    }

    @Test("Large scans, three spreads zoomed in, stay within bounds")
    func scans() async throws {
        // Pages of 300 dots to the inch, no two alike.
        let made = Self.scans(pages: 14)
        let before = Self.footprint()
        let (reader, window) = try await onScreen(made, .double)
        defer { window.isHidden = true }
        reader.zoom(by: 4)
        var most = 0
        for _ in 0..<2 {
            for _ in 0..<6 {
                reader.turn(true)
                try await Task.sleep(for: .milliseconds(500))
                most = max(most, Self.footprint() - before)
            }
            reader.go(to: 0)
        }
        print("Scans of \(made.count / 1_048_576) MB, zoomed: at most \(most / 1_048_576) MB more")
        #expect(most < 500 * 1_048_576)
        try agree(reader, "zoomed scans")
    }

    private static func scans(pages: Int) -> Data {
        let box = CGRect(x: 0, y: 0, width: 595, height: 842)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsPDFRenderer(bounds: box).pdfData { context in
            for number in 0..<pages {
                autoreleasepool {
                    context.beginPage()
                    UIGraphicsImageRenderer(size: CGSize(width: 2480, height: 3508), format: format).image { image in
                        UIColor(white: 0.9, alpha: 1).setFill()
                        image.fill(CGRect(x: 0, y: 0, width: 2480, height: 3508))
                        for line in 0..<70 {
                            ("\(number).\(line) a scanned line of words" as NSString).draw(
                                at: CGPoint(x: 200 + (line * 37 + number) % 60, y: 100 + line * 47),
                                withAttributes: [.font: UIFont.systemFont(ofSize: 40)])
                        }
                    }.draw(in: box)
                }
            }
        }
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

    @Test("Every way to another page tells that the file is in use", arguments: [ReadingLayout.continuous, .double])
    func used(layout: ReadingLayout) async {
        let reader = await open(item("a.pdf"), PreviewCore())
        reader.choose(layout)
        var times = 0
        reader.used = { times += 1 }
        reader.go(to: 8)
        #expect(times > 0, "a jump")
        times = 0
        reader.turn(true)
        #expect(times > 0, "a page on, as by a key")
        times = 0
        reader.endReading()
        reader.go(to: 0)
        #expect(times == 0, "nobody reads it any more")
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
        ReadingOptions.shared.choose(.gray)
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
        ReadingOptions.shared.choose(.white)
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

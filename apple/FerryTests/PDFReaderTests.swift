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
}

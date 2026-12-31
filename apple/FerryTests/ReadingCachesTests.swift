import FerryCore
import PDFKit
import Testing
import UIKit

@testable import Ferry

/// What stays of a document that was read, and what goes with it (SPEC
/// §22.10).
@MainActor
@Suite("Reading a PDF: what is left behind", .serialized)
struct ReadingCachesTests {
    private func place(_ path: String, _ location: Int64 = 1) -> ItemPlace {
        ItemPlace(locationId: location, path: path)
    }

    private func read(_ page: UInt32) -> ReadingPlace {
        ReadingPlace(
            layout: .single, page: page, rightToLeft: false, trimMargins: false, asText: false, pages: 40,
            lastSeen: page)
    }

    private func open(
        _ path: String, _ core: PreviewCore, room: CGSize = CGSize(width: 700, height: 500)
    ) async -> PDFReader {
        let item = BrowseItem(
            locationId: 1, path: path, name: FileNames.name(of: path), kind: .file, size: 1, modifiedMs: nil,
            version: nil, storeId: nil, hidden: false, readOnly: false, extension: "pdf", mark: nil, source: nil)
        let reader = PDFReader(item: item, core: core)
        reader.canvas.frame = CGRect(origin: .zero, size: room)
        reader.canvas.layoutIfNeeded()
        await reader.open(.memory(PreviewPDF.book(pages: 40)))
        reader.beginReading()
        return reader
    }

    private func listed(_ core: PreviewCore) async throws -> [String] {
        try await core.readingUnderWay(limit: 6).map(\.path)
    }

    // MARK: The cache

    /// Two folders of its own, as the cache has them.
    private func folders() -> [URL] {
        let top = URL.temporaryDirectory.appending(path: UUID().uuidString)
        return ["text", "pictures"].map { top.appending(path: $0, directoryHint: .isDirectory) }
    }

    private func fill(_ folders: [URL], _ places: [ItemPlace]) async throws {
        let picture = try #require(PDFImages(.memory(PreviewPDF.book(pages: 1)), password: nil))
        let image = try #require(await picture.picture(of: 0, side: 40))
        let lines = [0: [PDFScanLine(text: "a", x: 0, y: 0, width: 1, height: 1)]]
        for place in places {
            await PDFScanStore.write(lines, to: PDFScanStore.url(place, in: folders[0]), stamp: "one")
            await ReadingPictures.keep(image, of: place, in: folders[1])
        }
    }

    private func isThere(_ place: ItemPlace, _ folders: [URL]) -> [Bool] {
        [PDFScanStore.url(place, in: folders[0]), ReadingPictures.url(place, in: folders[1])]
            .map { FileManager.default.fileExists(atPath: $0.path) }
    }

    @Test("Words and picture go when the core has no place for the document any more, and only then")
    func sweep() async throws {
        let core = BrowseFixture.core()
        let folders = folders()
        defer { try? FileManager.default.removeItem(at: folders[0].deletingLastPathComponent()) }
        let (kept, gone, moved) = (place("Timetable 2026.pdf"), place("Gone.pdf"), place("Into a vault.pdf"))
        try await core.setReadingPlace(locationId: 1, path: kept.path, place: read(5), chosen: false)
        try await fill(folders, [kept, gone, moved])
        #expect(isThere(gone, folders) == [true, true])
        await ReadingCaches.sweep(core, in: folders)
        #expect(isThere(kept, folders) == [true, true])
        #expect(isThere(gone, folders) == [false, false] && isThere(moved, folders) == [false, false])

        await ReadingCaches.forget(kept, in: folders)
        #expect(isThere(kept, folders) == [false, false])
    }

    @Test("With Recents switched off nothing of it stays")
    func recentsOff() async throws {
        let core = BrowseFixture.core()
        let folders = folders()
        defer { try? FileManager.default.removeItem(at: folders[0].deletingLastPathComponent()) }
        let read = place("Timetable 2026.pdf")
        try await core.setReadingPlace(locationId: 1, path: read.path, place: self.read(5), chosen: false)
        try await fill(folders, [read])
        try await core.setSetting(key: "recents.enabled", json: "false")
        await ReadingCaches.sweep(core, in: folders)
        #expect(isThere(read, folders) == [false, false])
    }

    @Test("It is swept after a move, a deletion, a location removed and Recents switched off")
    func events() {
        #expect(ReadingCaches.isAsked(by: .folderChanged(locationId: 1, path: "")))
        #expect(ReadingCaches.isAsked(by: .settingChanged(key: "recents.enabled")))
        #expect(!ReadingCaches.isAsked(by: .settingChanged(key: "reading.continue")))
    }

    // MARK: A file that goes while it is open

    @Test("Of a file that is gone nothing is written under its old path, though it is open")
    func gone() async throws {
        let core = BrowseFixture.core()
        let reader = await open("Moved away.pdf", core)
        reader.go(to: 9)
        await reader.isRemembered()
        #expect(try await listed(core) == ["Moved away.pdf"])
        await reader.lost(after: .zero)
        reader.go(to: 12)
        reader.setBookmark(true, on: 12)
        await reader.isRemembered()
        reader.endReading()
        try await Task.sleep(for: .milliseconds(200))
        #expect(try await listed(core).isEmpty)
        #expect(try await core.readingDocuments().isEmpty)
        #expect(try await core.readingBookmarks(locationId: 1, path: "Moved away.pdf").isEmpty)
    }

    @Test("One that was only away for a moment is remembered as before")
    func back() async throws {
        let core = BrowseFixture.core()
        let reader = await open("Timetable 2026.pdf", core)
        await reader.lost(after: .zero)
        #expect(!reader.isLost)
        reader.go(to: 9)
        await reader.isRemembered()
        #expect(try await listed(core) == ["Timetable 2026.pdf"])
        reader.endReading()
    }

    // MARK: The last page

    @Test("Two pages chosen and one shown: finished only with the last page")
    func oneOfTwo() async throws {
        let core = BrowseFixture.core()
        let reader = await open("Upright.pdf", core, room: CGSize(width: 300, height: 600))
        reader.choose(.double)
        #expect(!reader.showsTwo)
        reader.go(to: 38)
        await reader.isRemembered()
        #expect(try await listed(core) == ["Upright.pdf"])
        reader.go(to: 39)
        await reader.isRemembered()
        #expect(try await listed(core).isEmpty)
        reader.endReading()
    }

    @Test("Two side by side: the second is the last page")
    func two() async throws {
        let core = BrowseFixture.core()
        let reader = await open("Two.pdf", core)
        reader.choose(.double)
        #expect(reader.showsTwo)
        reader.go(to: 36)
        await reader.isRemembered()
        #expect(try await listed(core) == ["Two.pdf"])
        reader.go(to: 38)
        await reader.isRemembered()
        #expect(reader.page == 38)
        #expect(try await listed(core).isEmpty)
        reader.endReading()
    }

    @Test("A scroll that ends with several pages in sight is at its end")
    func scrolledToTheEnd() async throws {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.isHidden = false
        defer { window.isHidden = true }
        let core = BrowseFixture.core()
        // Three pages and more of this width are in sight at once.
        let reader = await open("Slides.pdf", core, room: CGSize(width: 200, height: 800))
        window.addSubview(reader.canvas)
        reader.go(to: 20)
        // A jump settles, in at most two seconds.
        try await Task.sleep(for: .milliseconds(2_500))
        await reader.isRemembered()
        #expect(try await listed(core) == ["Slides.pdf"])
        let scroll = try #require(reader.canvas.scrolling.scrollViews.first)
        let end = scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom
        scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: end), animated: false)
        try await Task.sleep(for: .seconds(1))
        reader.endReading()
        await reader.isRemembered()
        #expect(try await listed(core).isEmpty, "at page \(reader.page + 1) of 40")
    }
}

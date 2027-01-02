import FerryCore
import Foundation
import Testing

@testable import Ferry

// What phase 3 added that needs no new core call: the line comparison's
// arithmetic, the share inbox, the tree's rows, the slideshow's choice of
// files, the trash by day.

@Suite("Line comparison")
struct LineDiffTests {
    @Test("the same text on both sides is identical")
    func identical() {
        let comparison = LineDiff.compare(hub: "a\nb\n", target: "a\nb\n")
        #expect(comparison.isIdentical)
        #expect(comparison.onlyInHub == 0 && comparison.onlyInTarget == 0)
        #expect(comparison.lines.map(\.kind) == [.same, .same])
    }

    @Test("a changed line is one line on each side, numbered as in its file")
    func change() throws {
        let comparison = LineDiff.compare(hub: "one\ntwo\nthree", target: "one\nTWO\nthree\nfour")
        #expect(comparison.onlyInHub == 1)
        #expect(comparison.onlyInTarget == 2)
        let hub = try #require(comparison.lines.first { $0.kind == .onlyInHub })
        #expect(hub.text == "two" && hub.hubNumber == 2 && hub.targetNumber == nil)
        let four = try #require(comparison.lines.last)
        #expect(four.kind == .onlyInTarget && four.text == "four" && four.targetNumber == 4)
        // Line ends are not part of a line: CRLF and LF compare equal.
        #expect(LineDiff.compare(hub: "a\r\nb\r\n", target: "a\nb\n").isIdentical)
    }

    @Test("an empty side is all the other side's lines")
    func emptySide() {
        let comparison = LineDiff.compare(hub: "", target: "x\ny")
        #expect(comparison.onlyInTarget == 2 && comparison.onlyInHub == 0)
    }

    @Test("a version past the limit is compared by its beginning, and says so")
    func truncated() {
        let long = (0..<(LineDiff.lineLimit + 50)).map { "line \($0)" }.joined(separator: "\n")
        let comparison = LineDiff.compare(hub: long, target: long + "\nlast")
        #expect(comparison.truncated)
        #expect(comparison.lines.count <= LineDiff.lineLimit * 2)
    }

    @Test("long runs of same lines fold, keeping three each side of a change")
    func folding() {
        let same = (1...20).map { "s\($0)" }
        let hub = (same + ["old"] + same).joined(separator: "\n")
        let target = (same + ["new"] + same).joined(separator: "\n")
        let lines = LineDiff.compare(hub: hub, target: target).lines
        let rows = LineComparisonView.rows(lines)
        let folds = rows.compactMap { row -> Int? in
            if case .fold(_, let count) = row { return count }
            return nil
        }
        // 20 before with 3 kept, 20 after with 3 kept.
        #expect(folds == [17, 17])
        #expect(rows.count == 2 + 3 + 2 + 3)
        // Opened, a fold is its lines.
        let opened = LineComparisonView.rows(lines, unfolded: [0])
        #expect(opened.count == 20 + 2 + 3 + 1)
    }

    @Test("the stand-in compares a text conflict and refuses a picture")
    @MainActor
    func standIn() async throws {
        let core = BrowseFixture.core()
        let conflicts = try await core.conflicts(syncId: nil, openOnly: true, after: nil, limit: 50).conflicts
        let text = try #require(conflicts.first { $0.isComparableText }, "the sample conflicts hold a text file")
        let comparison = try await core.compareConflict(text)
        #expect(!comparison.isIdentical)
        if let other = conflicts.first(where: { !$0.isComparableText }) {
            await #expect(throws: FerryError.self) { _ = try await core.compareConflict(other) }
        }
    }
}

@Suite("Share inbox")
struct ShareInboxTests {
    private static func container() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(
            "inbox-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    @Test("a name from another app becomes one safe path component")
    func names() {
        #expect(ShareInbox.safeName("a/b:c.txt", fallback: "x") == "a-b-c.txt")
        #expect(ShareInbox.safeName("..hidden", fallback: "x") == "hidden")
        #expect(ShareInbox.safeName("  \n ", fallback: "Shared item") == "Shared item")
        #expect(ShareInbox.safeName(nil, fallback: "Shared item") == "Shared item")
        #expect(ShareInbox.safeName("../../etc/passwd", fallback: "x") == "-..-etc-passwd")
        let long = ShareInbox.safeName(String(repeating: "é", count: 300) + ".jpeg", fallback: "x")
        #expect(long.utf8.count <= 200 && long.hasSuffix(".jpeg"))
        let stamp = ShareInbox.stampedName(
            "Shared text", at: Date(timeIntervalSince1970: 1_798_209_120), timeZone: TimeZone(identifier: "UTC")!)
        #expect(stamp == "Shared text 2026-12-25 14.32")
    }

    @Test("a link is saved as a webloc that reads back")
    func webloc() throws {
        let data = ShareInbox.webloc(for: URL(string: "https://example.org/a?b=1")!)
        let plist = try PropertyListSerialization.propertyList(from: data, format: nil) as? [String: String]
        #expect(plist?["URL"] == "https://example.org/a?b=1")
    }

    @Test("a sealed parcel is read back whole; two files of one name both arrive")
    func roundTrip() throws {
        let container = try Self.container()
        var draft = try ShareInbox.begin(in: container)
        try draft.add(data: Data("one".utf8), named: "Note.txt")
        try draft.add(data: Data("two".utf8), named: "Note.txt")
        // Nothing is seen until it is sealed.
        #expect(ShareInbox.parcels(in: container).isEmpty)
        let destination = ShareInbox.Destination(locationId: 3, path: "Inbox/2026", label: "2026")
        _ = try ShareInbox.seal(draft, destination: destination, in: container)
        let parcels = ShareInbox.parcels(in: container)
        #expect(parcels.count == 1)
        let parcel = try #require(parcels.first)
        #expect(parcel.manifest.destination == destination)
        #expect(parcel.files.map(\.lastPathComponent) == ["Note.txt", "Note.txt"])
        #expect(try parcel.files.map { try String(contentsOf: $0, encoding: .utf8) } == ["one", "two"])
        ShareInbox.remove(parcel)
        #expect(ShareInbox.parcels(in: container).isEmpty)
    }

    @Test("an empty parcel is not kept, and a stale half-written one is cleared away")
    func leftovers() throws {
        let container = try Self.container()
        let empty = try ShareInbox.begin(in: container)
        #expect(try ShareInbox.seal(empty, destination: nil, in: container) == nil)
        #expect(!FileManager.default.fileExists(atPath: empty.folder.path))

        var half = try ShareInbox.begin(in: container)
        try half.add(data: Data("x".utf8), named: "x.txt")
        // An hour and a bit later it was plainly abandoned.
        #expect(ShareInbox.parcels(in: container, now: Date().addingTimeInterval(60)).isEmpty)
        #expect(FileManager.default.fileExists(atPath: half.folder.path))
        #expect(ShareInbox.parcels(in: container, now: Date().addingTimeInterval(3700)).isEmpty)
        #expect(!FileManager.default.fileExists(atPath: half.folder.path))
    }

    @Test("a manifest whose names climb out of the parcel is refused and removed")
    func hostileManifest() throws {
        let container = try Self.container()
        let id = UUID()
        let folder = ShareInbox.inbox(in: container).appendingPathComponent(id.uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let manifest = ShareInbox.Manifest(
            id: id, created: Date(), destination: nil, items: [ShareInbox.Item(slot: "..", name: "../../secret")])
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        try encoder.encode(manifest).write(to: folder.appendingPathComponent(ShareInbox.manifestName))
        #expect(ShareInbox.parcels(in: container).isEmpty)
        #expect(!FileManager.default.fileExists(atPath: folder.path))
    }

    @Test("the places offered round-trip, and none are offered once removed")
    func destinations() throws {
        let container = try Self.container()
        #expect(ShareInbox.readDestinations(in: container) == nil)
        let place = ShareInbox.Place(
            locationId: 1, path: "", name: "NAS", detail: nil, symbol: "server.rack", isFavourite: false)
        ShareInbox.writeDestinations(
            ShareInbox.Destinations(written: Date(timeIntervalSince1970: 1000), places: [place], last: nil),
            in: container)
        #expect(ShareInbox.readDestinations(in: container)?.places == [place])
        ShareInbox.writeDestinations(nil, in: container)
        #expect(ShareInbox.readDestinations(in: container) == nil)
    }

    @Test("the app files a parcel that says where, asks about one that does not, and forgets a discarded one")
    @MainActor
    func appSide() async throws {
        let container = try Self.container()
        let core = BrowseFixture.core()
        let locations = try await core.locations()
        let first = try #require(locations.first { $0.kind != .vault })

        var placed = try ShareInbox.begin(in: container)
        try placed.add(data: Data("to the place".utf8), named: "Placed by share.txt")
        _ = try ShareInbox.seal(
            placed, destination: ShareInbox.Destination(locationId: first.id, path: "", label: first.name),
            in: container, now: Date(timeIntervalSince1970: 100))
        var unplaced = try ShareInbox.begin(in: container)
        try unplaced.add(data: Data("ask me".utf8), named: "Unplaced.txt")
        _ = try ShareInbox.seal(unplaced, destination: nil, in: container, now: Date(timeIntervalSince1970: 200))
        // A place that no longer exists is asked about, never guessed.
        var gone = try ShareInbox.begin(in: container)
        try gone.add(data: Data("gone".utf8), named: "Gone.txt")
        _ = try ShareInbox.seal(
            gone, destination: ShareInbox.Destination(locationId: 9_999, path: "", label: "Old NAS"), in: container,
            now: Date(timeIntervalSince1970: 300))

        let model = ShareInboxModel(core: core, container: container)
        await model.collect(locations: locations)
        #expect(model.asking.map(\.files.first?.lastPathComponent) == ["Unplaced.txt", "Gone.txt"])
        #expect(model.notice?.contains(first.name) == true)
        await BrowseFixture.eventually("the shared file arrives in the place chosen") {
            core.world.state.withLock { $0.files[first.id]?["Placed by share.txt"] != nil }
        }

        let ask = try #require(model.current)
        model.later()
        #expect(model.current == nil)
        await model.choose(ItemPlace(locationId: first.id, path: ""), for: ask, named: first.name)
        #expect(model.asking.count == 1)
        let last = try #require(model.asking.first)
        model.discard(last)
        #expect(model.asking.isEmpty)
        #expect(ShareInbox.parcels(in: container).isEmpty)
    }

    @Test("a folder chosen before its location led elsewhere is asked about, and filed by nobody")
    @MainActor
    func ledElsewhere() async throws {
        let container = try Self.container()
        let core = BrowseFixture.core()
        let first = try #require(try await core.locations().first { $0.kind != .vault })
        let model = ShareInboxModel(core: core, container: container)
        model.publish(places: [first], favourites: [], names: { _ in "NAS" }, appLock: false)
        await BrowseFixture.eventually("the list is written") {
            ShareInbox.readDestinations(in: container) != nil
        }
        let offered = try #require(ShareInbox.readDestinations(in: container)?.places.first)
        #expect(offered.destination.place == first.placeNumber)
        var draft = try ShareInbox.begin(in: container)
        try draft.add(data: Data("mine".utf8), named: "Mine.txt")
        _ = try ShareInbox.seal(draft, destination: offered.destination, in: container)
        core.setup.change { state in
            for index in state.locations.indices where state.locations[index].id == first.id {
                state.locations[index].placeNumber += 1
            }
        }

        #expect(await ShareInboxFiler.fileDecided(core: core, container: container) == 0)
        await model.collect(locations: try await core.locations())
        let asked = try #require(model.current)
        #expect(model.problem[asked.id]?.code == LedElsewhere.code)
        #expect(asked.files.count == 1)
        #expect(core.world.state.withLock { $0.files[first.id]?["Mine.txt"] == nil })
        // Said again by a person, it goes there.
        await model.choose(ItemPlace(locationId: first.id, path: ""), for: asked, named: "NAS")
        #expect(model.asking.isEmpty && model.problem.isEmpty)
        #expect(ShareInbox.parcels(in: container).isEmpty)
    }

    @Test("places are offered to the extension only while App Lock is off, and never a vault")
    @MainActor
    func publishing() async throws {
        let container = try Self.container()
        let core = BrowseFixture.core()
        let locations = try await core.locations()
        let model = ShareInboxModel(core: core, container: container)
        model.publish(places: locations, favourites: [], names: { _ in "A place" }, appLock: false)
        await BrowseFixture.eventually("the list is written") {
            ShareInbox.readDestinations(in: container) != nil
        }
        let offered = try #require(ShareInbox.readDestinations(in: container))
        let vaults = Set(locations.filter { $0.kind == .vault }.map(\.id))
        #expect(!offered.places.isEmpty)
        #expect(offered.places.allSatisfy { !vaults.contains($0.locationId) })
        model.publish(places: locations, favourites: [], names: { _ in "A place" }, appLock: true)
        await BrowseFixture.eventually("the list is removed") {
            ShareInbox.readDestinations(in: container) == nil
        }
    }
}

@Suite("Tree and slideshow")
@MainActor
struct TreeAndSlideshowTests {
    @Test("a folder opens in place, its rows one level in, and closes again")
    func expand() async throws {
        let core = BrowseFixture.core()
        let folder = await BrowseFixture.folder(core, 1)
        let top = folder.items
        let first = try #require(top.first { $0.kind == .folder })
        let tree = FolderTreeModel(ref: folder.ref, core: core)
        #expect(tree.rows(top: top).count == top.count)
        await tree.expand(first)
        let rows = tree.rows(top: top)
        #expect(rows.count > top.count)
        let index = try #require(rows.firstIndex { $0.id == first.path })
        guard case .item(_, let depth, let expanded, _) = rows[index] else {
            Issue.record("the folder's row is not an item")
            return
        }
        #expect(depth == 0 && expanded)
        switch rows[index + 1] {
        case .item(let child, let depth, _, _):
            #expect(depth == 1 && FileNames.parent(of: child.path) == first.path)
        case .empty(let parent, let depth):
            #expect(depth == 1 && parent == first.path)
        default:
            Issue.record("the row under an open folder is neither a child nor 'empty'")
        }
        tree.collapse(first)
        #expect(tree.rows(top: top).count == top.count)
        tree.stop()
    }

    @Test("ten thousand rows are laid out in well under a frame's worth of work each")
    func manyRows() async throws {
        let core = BrowseFixture.core()
        let folder = await BrowseFixture.folder(core, 1)
        let sample = try #require(folder.items.first { $0.kind != .folder })
        let top = (0..<10_000).map { number in
            BrowseItem(
                locationId: sample.locationId, path: "file-\(number).txt", name: "file-\(number).txt",
                kind: sample.kind,
                size: sample.size, modifiedMs: sample.modifiedMs, version: sample.version, storeId: nil, hidden: false,
                readOnly: false, extension: "txt", mark: nil, source: nil, isFavourite: false, isFerryInternal: false,
                isDamaged: false, cloud: nil)
        }
        let tree = FolderTreeModel(ref: folder.ref, core: core)
        let clock = ContinuousClock()
        var count = 0
        let took = clock.measure { count = tree.rows(top: top).count }
        #expect(count == 10_000)
        // Generous: a slow CI machine, a debug build. It takes ~2 ms here.
        #expect(took < .milliseconds(500), "laying out 10,000 rows took \(took)")
    }

    @Test("a slideshow is a folder's pictures and films, and nothing else")
    func slideshowItems() async throws {
        let core = BrowseFixture.core()
        let folder = await BrowseFixture.folder(core, 1, "Photos")
        let shown = SlideshowItems.of(folder.items)
        #expect(!shown.isEmpty)
        #expect(shown.allSatisfy { [.image, .video].contains(FileKind($0)) })
        #expect(shown.allSatisfy { $0.kind != .folder && !$0.isDamaged })
        let documents = await BrowseFixture.folder(core, 1, "Documents")
        #expect(SlideshowItems.of(documents.items.filter { FileKind($0) == .pdf }).isEmpty)
        #expect(SlideshowPace.choices.contains(SlideshowPace.fallback))
    }
}

@Suite("Sync trash by day")
@MainActor
struct TrashDaysTests {
    @Test("entries group by the local day they were trashed, newest day first")
    func days() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "UTC"))
        let day: Int64 = 86_400_000
        func entry(_ id: Int64, _ ms: Int64, _ size: UInt64) -> TrashRecord {
            TrashRecord(
                id: id, pairId: 7, side: .target, originalPath: "f\(id).txt", trashPath: ".sync-trash/f\(id).txt",
                isFolder: false, size: size, trashedMs: ms, expiresMs: ms + 30 * day)
        }
        let entries = [entry(1, 10 * day + 5, 10), entry(2, 12 * day + 9, 20), entry(3, 10 * day + 900, 30)]
        let days = SyncTrashModel.days(pairId: 7, entries: entries, calendar: calendar)
        #expect(days.map { $0.entries.map(\.id) } == [[2], [3, 1]])
        #expect(days.map(\.bytes) == [20, 40])
    }
}

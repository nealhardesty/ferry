import FerryCore
import Foundation
import Testing

@testable import Ferry

/// Browse's models over the real core and a real folder on the device:
/// the pass that proves `LiveCore+Browse` means what the core means. It
/// needs nothing but the simulator: no server, no sign-in.
@Suite("Browse against the real core and a folder on the device", .serialized)
@MainActor
struct BrowseLiveTests {
    /// A folder of files in the app's temporary directory, as a location.
    private struct Place {
        let core: LiveCore
        let folder: URL
        let location: LocationRecord

        var ref: FolderRef { FolderRef(locationId: location.id, path: "", locationName: location.name) }

        func url(_ path: String) -> URL { folder.appending(path: path) }

        func text(_ path: String) -> String? {
            try? String(contentsOf: url(path), encoding: .utf8)
        }

        func exists(_ path: String) -> Bool {
            FileManager.default.fileExists(atPath: url(path).path(percentEncoded: false))
        }

        func remove() async {
            try? await core.removeLocation(id: location.id)
            try? FileManager.default.removeItem(at: folder)
        }
    }

    private func place() async throws -> Place {
        let core = LiveCore()
        try await core.start()
        let tag = UUID().uuidString.prefix(8)
        let folder = FileManager.default.temporaryDirectory.appending(path: "ferry-browse-\(tag)")
        let manager = FileManager.default
        try manager.createDirectory(at: folder.appending(path: "Notes"), withIntermediateDirectories: true)
        try Data("Rope\nTea\n".utf8).write(to: folder.appending(path: "Notes/Shopping.txt"))
        try Data("# Log\n".utf8).write(to: folder.appending(path: "Notes/Log.md"))
        try Data("top\n".utf8).write(to: folder.appending(path: "Readme.txt"))
        try Data("x=1\n".utf8).write(to: folder.appending(path: ".settings"))
        let location = try await core.addLocation(
            draft: LocationDraft(
                name: "Browse test \(tag)", connectionId: nil, path: folder.path(percentEncoded: false),
                bookmark: nil, createFolder: false, probe: false))
        return Place(core: core, folder: folder, location: location)
    }

    /// Waits for the queue to have nothing left to do.
    private func settled(_ core: LiveCore, _ id: Int64) async throws -> TransferRecord {
        let clock = ContinuousClock()
        let end = clock.now + .seconds(30)
        while clock.now < end {
            let all = try await core.transfers(after: nil, limit: 200).transfers
            if let record = all.first(where: { $0.id == id }), TransfersModel.isFinished(record.state) {
                return record
            }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw FerryError.Internal(
            detail: ErrorDetail(code: "test.timeout", retryable: false, path: nil, message: "job \(id) did not end"))
    }

    /// The iPad's sidebar never leaves the screen, so nothing but the
    /// core's word brings a new favorite into it.
    @Test("A favorite added or removed elsewhere shows in a sidebar that is already on screen")
    func favouritesReachTheSidebar() async throws {
        let place = try await place()
        let sidebar = BrowseHomeModel(core: place.core)
        await sidebar.appear()
        let id = place.location.id
        func listed() -> Bool { sidebar.favourites.contains { $0.locationId == id && $0.path == "Notes" } }
        #expect(!listed())

        _ = try await place.core.addFavourite(locationId: id, path: "Notes")
        await BrowseFixture.eventually("the new favorite is listed") { listed() }
        _ = try await place.core.removeFavourite(locationId: id, path: "Notes")
        await BrowseFixture.eventually("the removed favorite is gone") { !listed() }
        await place.remove()
    }

    @Test("A folder lists, sorts, hides, makes, renames and searches through the real core")
    func folder() async throws {
        let place = try await place()
        let model = FolderModel(ref: place.ref, core: place.core)
        await model.appear()
        #expect(model.phase == .loaded, "\(model.phase)")
        #expect(model.items.map(\.name) == ["Notes", ".settings", "Readme.txt"], "folders first, then by name")
        #expect(model.items.first { $0.name == ".settings" }?.hidden == true)
        #expect(model.canWrite)

        await model.setShowHidden(false)
        #expect(model.names == ["Notes", "Readme.txt"])
        #expect(model.hiddenCount == 1)
        await model.setShowHidden(true)

        #expect(await model.newFolder(named: "Drafts"))
        #expect(place.exists("Drafts"))
        let made = try #require(await model.newFile(named: "Plan.md", content: Data("# Plan\n".utf8)))
        #expect(place.text("Plan.md") == "# Plan\n")
        #expect(await model.newFile(named: "Readme.txt") == nil, "a name that is taken is refused")
        #expect(place.text("Readme.txt") == "top\n")
        model.problem = nil

        #expect(await model.rename(made, to: "Voyage.md"))
        #expect(place.exists("Voyage.md"))
        #expect(!place.exists("Plan.md"))
        #expect(model.names.contains("Voyage.md"))

        await model.setSort(.name)
        #expect(model.view.sort.descending, "choosing the same sort again reverses it")
        let again = FolderModel(ref: place.ref, core: place.core)
        await again.load(.cacheThenRefresh)
        #expect(again.view.sort.descending, "the folder remembers")

        let search = FolderSearchModel(ref: place.ref, core: place.core)
        search.debounce = .zero
        search.query = "shop"
        await search.finished()
        #expect(search.hits.map(\.path) == ["Notes/Shopping.txt"], "\(String(describing: search.failure))")

        model.disappear()
        await place.remove()
    }

    @Test("A device file opens where it is, saves back, and a change underneath is never overwritten unasked")
    func editing() async throws {
        let place = try await place()
        let item = try await BrowseLiveTests.item(place, "Notes/Shopping.txt")
        let file = try await place.core.openFile(item: item) { _ in }
        #expect(file.inPlace)
        #expect(
            file.url?.standardizedFileURL.path(percentEncoded: false)
                == place.url("Notes/Shopping.txt").standardizedFileURL.path(percentEncoded: false))

        let editor = EditorModel(file: file, core: place.core)
        editor.load()
        #expect(editor.text == "Rope\nTea\n")
        editor.text += "Lamp oil\n"
        #expect(await editor.save(), "\(editor.saveState)")
        #expect(place.text("Notes/Shopping.txt") == "Rope\nTea\nLamp oil\n")
        editor.text += "Wicks\n"
        #expect(await editor.save(), "a second save has the new version to check against: \(editor.saveState)")

        // Another app changes the file.
        try await Task.sleep(for: .milliseconds(1100))
        try Data("theirs, and longer than before\n".utf8).write(to: place.url("Notes/Shopping.txt"))
        editor.text += "mine\n"
        #expect(await editor.save() == false)
        #expect(editor.saveState == .changedUnderneath, "\(editor.saveState)")
        #expect(place.text("Notes/Shopping.txt") == "theirs, and longer than before\n")

        #expect(await editor.save(rule: .keepBoth), "\(editor.saveState)")
        let copy = try #require(editor.savedAs)
        #expect(copy.hasPrefix("Shopping (conflict, "), "\(copy)")
        #expect(place.text("Notes/Shopping.txt") == "theirs, and longer than before\n")
        #expect(place.text("Notes/\(copy)") == "Rope\nTea\nLamp oil\nWicks\nmine\n")
        await place.remove()
    }

    @Test("A location that leads to another folder is asked about, be its file the same in size and time")
    func anotherPlace() async throws {
        let place = try await place()
        let twin = place.folder.deletingLastPathComponent().appending(path: place.folder.lastPathComponent + "-twin")
        // A copy keeps the times: only the place tells the two apart.
        try FileManager.default.copyItem(at: place.folder, to: twin)
        let item = try await Self.item(place, "Notes/Shopping.txt")
        let opened = try await place.core.openFile(item: item) { _ in }
        #expect(opened.seen.place == place.location.placeNumber)
        let moved = try await place.core.updateLocationBookmark(
            id: place.location.id, bookmark: nil, path: twin.path(percentEncoded: false))
        #expect(moved.placeNumber == place.location.placeNumber + 1)
        await #expect(throws: FerryError.self) {
            _ = try await place.core.saveFile(opened, content: Data("mine\n".utf8), rule: .ifUnchanged)
        }
        let there = twin.appending(path: "Notes/Shopping.txt")
        #expect(try String(contentsOf: there, encoding: .utf8) == "Rope\nTea\n")
        let saved = try await place.core.saveFile(opened, content: Data("mine\n".utf8), rule: .overwrite)
        #expect(saved.seen.place == moved.placeNumber)
        _ = try await place.core.saveFile(saved, content: Data("more\n".utf8), rule: .ifUnchanged)
        #expect(try String(contentsOf: there, encoding: .utf8) == "more\n")
        await place.remove()
        try? FileManager.default.removeItem(at: twin)
    }

    @Test("Copy, a name clash, compress, look inside the zip, and delete all run through the queue")
    func queue() async throws {
        let place = try await place()
        let core = place.core
        let here = place.location.id
        let transfers = TransfersModel(core: core)
        transfers.start()

        _ = try await core.createFolder(locationId: here, path: "Backup")
        let copy = try await core.queueCopy(
            from: here, paths: ["Notes"], to: ItemPlace(locationId: here, path: "Backup"), clash: .ask)
        #expect(try await settled(core, copy.id).state == .done)
        #expect(place.text("Backup/Notes/Shopping.txt") == "Rope\nTea\n")

        // The same again: every name is taken, and the queue asks.
        try Data("newer\n".utf8).write(to: place.url("Notes/Shopping.txt"))
        let second = try await core.queueCopy(
            from: here, paths: ["Notes/Shopping.txt"], to: ItemPlace(locationId: here, path: "Backup/Notes"),
            clash: .ask)
        await BrowseFixture.eventually("the queue asks about the name", within: .seconds(20)) {
            transfers.questions.contains { $0.transferId == second.id }
        }
        let asking = try await core.transfers(after: nil, limit: 200).transfers.first { $0.id == second.id }
        let question = try #require(
            transfers.questions.first { $0.transferId == second.id },
            "the job is \(String(describing: asking?.state)), \(String(describing: asking?.phase))")
        await transfers.answer(question, .keepBoth, applyToRest: false)
        #expect(try await settled(core, second.id).state == .done)
        #expect(place.text("Backup/Notes/Shopping.txt") == "Rope\nTea\n", "the file that was there is untouched")
        let names = try FileManager.default.contentsOfDirectory(atPath: place.url("Backup/Notes").path)
        #expect(names.filter { $0.hasPrefix("Shopping") }.count == 2, "\(names)")

        let zip = try await core.queueCompress(locationId: here, paths: ["Notes"])
        #expect(try await settled(core, zip.id).state == .done)
        let made = try #require(
            try FileManager.default.contentsOfDirectory(atPath: place.folder.path).first { $0.hasSuffix(".zip") })
        let archive = ItemPlace(locationId: here, path: made)
        let top = try await core.listArchive(archive: archive, inner: "")
        #expect(top.entries.map(\.name) == ["Notes"], "\(top)")
        let inner = try await core.listArchive(archive: archive, inner: "Notes")
        #expect(inner.entries.map(\.name).sorted() == ["Log.md", "Shopping.txt"])
        let unpacked = try await core.openArchiveEntry(archive: archive, entry: "Notes/Log.md")
        #expect(try String(contentsOf: unpacked, encoding: .utf8) == "# Log\n")

        let delete = try await core.queueDelete(locationId: here, paths: ["Backup", made])
        #expect(try await settled(core, delete.id).state == .done)
        #expect(!place.exists("Backup"))
        #expect(!place.exists(made))
        #expect(place.exists("Notes/Log.md"))
        await place.remove()
    }

    private static func item(_ place: Place, _ path: String) async throws -> BrowseItem {
        let page = try await place.core.browse(
            request: BrowseRequest(
                locationId: place.location.id, path: FileNames.parent(of: path), sort: nil, showHidden: true,
                mode: .refresh, offset: 0, limit: 500))
        return try #require(page.items.first { $0.path == path })
    }
}

import FerryCore
import Foundation
import Testing

@testable import Ferry

/// Don't Sync This on a folder, over the real core and real files
/// (SPEC §6.14, §6.15): what one tap writes, what a run then does, and the
/// ways back.
@Suite("Skipping folders against the real core", .serialized)
@MainActor
struct SkipFolderLiveTests {
    @MainActor
    private final class World {
        let core = LiveCore()
        var root = URL(fileURLWithPath: "/")
        var syncs: [Int64] = []
        var locations: [Int64] = []

        func start() async throws {
            try await core.start()
            root = URL(fileURLWithPath: try await core.folders().documentsDir)
                .appendingPathComponent("ios-skip-\(UUID().uuidString.prefix(8))")
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        }

        func place(_ name: String) async throws -> LocationRecord {
            let location = try await core.addLocation(
                draft: LocationDraft(
                    name: "\(name) \(root.lastPathComponent)", connectionId: nil,
                    path: root.appendingPathComponent(name).path, bookmark: nil, createFolder: true, probe: true))
            locations.append(location.id)
            return location
        }

        func form(_ name: String, _ hub: LocationRecord, _ target: LocationRecord) async -> SyncFormModel {
            let form = SyncFormModel(core: core)
            form.name = "ios-skip \(name) \(root.lastPathComponent)"
            form.runsOnOpen = false
            form.runsOnChange = false
            await form.setHub(hub.id)
            await form.addTarget(target.id)
            return form
        }

        func save(_ form: SyncFormModel) async throws -> SyncOverview {
            let made = try #require(await form.save(), "\(String(describing: form.problem))")
            syncs.append(made.sync.id)
            return made
        }

        func write(_ path: String, _ text: String) throws {
            let url = root.appendingPathComponent(path)
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data(text.utf8).write(to: url)
        }

        func read(_ path: String) -> String? {
            (try? Data(contentsOf: root.appendingPathComponent(path))).map { String(decoding: $0, as: UTF8.self) }
        }

        func tidy() async {
            for sync in syncs { try? await core.removeSync(id: sync, emptyTrash: true) }
            for location in locations.reversed() { try? await core.removeLocation(id: location) }
            try? FileManager.default.removeItem(at: root)
        }
    }

    private func inAWorld(_ body: (World) async throws -> Void) async throws {
        let world = World()
        do {
            try await world.start()
            try await body(world)
        } catch {
            await world.tidy()
            throw error
        }
        await world.tidy()
    }

    @Test(
        "One tap puts the file in the folder on that side; Undo and deleting the file each sync it again",
        .timeLimit(.minutes(2)))
    func oneTap() async throws {
        try await inAWorld { world in
            let core = world.core
            let (from, to) = (try await world.place("From"), try await world.place("To"))
            try world.write("From/Films/a.txt", "a")
            try world.write("From/n.txt", "n")
            let sync = try await world.save(await world.form("tap", from, to))
            let session = SyncsSession(core: core)
            await session.start()
            _ = await session.run(sync.sync.id)
            #expect(world.read("To/Films/a.txt") == "a")

            // On the second folder's side: one tap, nothing asked.
            await SkipFolder.start(locationId: to.id, path: "Films", syncs: session, core: core)
            #expect(session.skipping == nil && session.excluding == nil && session.problem == nil)
            let notice = try #require(session.skipNotice)
            #expect(notice.canUndo)
            #expect(world.read("To/Films/.syncignore")?.hasSuffix("\n*\n") == true)
            #expect(world.read("From/Films/.syncignore") == nil)
            try world.write("From/Films/b.txt", "b")
            _ = await session.run(sync.sync.id)
            #expect(world.read("To/Films/b.txt") == nil && world.read("To/Films/a.txt") == "a")
            #expect(world.read("From/Films/.syncignore") == nil, "the file does not travel")
            let listed = NotSynced.rows(try await core.skippedFolders(syncId: sync.sync.id))
            #expect(listed.map(\.folder.path) == ["Films"] && listed.first?.pairId != nil)

            await SkipFolder.undo(notice.item, syncs: session, core: core)
            #expect(session.skipNotice == nil && session.problem == nil)
            #expect(world.read("To/Films/.syncignore") == nil)
            _ = await session.run(sync.sync.id)
            #expect(world.read("To/Films/b.txt") == "b")

            // In the first folder, and then the file is deleted by hand.
            await SkipFolder.start(locationId: from.id, path: "Films", syncs: session, core: core)
            #expect(world.read("From/Films/.syncignore") != nil)
            try world.write("From/Films/c.txt", "c")
            _ = await session.run(sync.sync.id)
            #expect(world.read("To/Films/c.txt") == nil)
            try FileManager.default.removeItem(at: world.root.appendingPathComponent("From/Films/.syncignore"))
            _ = await session.run(sync.sync.id)
            #expect(world.read("To/Films/c.txt") == "c")
            #expect(try await core.skippedFolders(syncId: sync.sync.id).isEmpty)
        }
    }

    @Test("The copies are removed on request, and Sync This Again brings them back", .timeLimit(.minutes(2)))
    func copies() async throws {
        try await inAWorld { world in
            let core = world.core
            let (from, to) = (try await world.place("From"), try await world.place("To"))
            try world.write("From/Films/a.txt", "a")
            let sync = try await world.save(await world.form("copies", from, to))
            let session = SyncsSession(core: core)
            await session.start()
            _ = await session.run(sync.sync.id)
            await SkipFolder.start(locationId: from.id, path: "Films", syncs: session, core: core)
            let item = try #require(session.skipNotice?.item)
            let done = try await core.removeSkippedCopies(
                syncId: sync.sync.id, pairId: item.memberships[0].pairId, path: item.memberships[0].path)
            #expect(done.removed == 1 && done.kept.isEmpty)
            #expect(world.read("To/Films/a.txt") == nil && world.read("From/Films/a.txt") == "a")

            // The row in the second folder is a placeholder now, and says so.
            let page = try await core.browse(
                request: BrowseRequest(
                    locationId: to.id, path: "", sort: nil, showHidden: nil, mode: .refresh, offset: 0, limit: 50))
            #expect(page.items.first { $0.name == "Films" }?.mark == .notOnThisDevice)

            let taken = await SyncEntry.syncAgain(
                locationId: to.id, path: "Films", isFolder: true, syncs: session, core: core)
            #expect(taken == 1 && session.problem == nil)
            _ = await session.run(sync.sync.id)
            #expect(world.read("To/Films/a.txt") == "a" && world.read("From/Films/a.txt") == "a")
        }
    }

    @Test("A folder in two syncs is asked about, and can be left out of one alone", .timeLimit(.minutes(2)))
    func twoSyncs() async throws {
        try await inAWorld { world in
            let core = world.core
            let from = try await world.place("From")
            let (one, two) = (try await world.place("One"), try await world.place("Two"))
            try world.write("From/Films/a.txt", "a")
            let first = try await world.save(await world.form("one", from, one))
            _ = try await world.save(await world.form("two", from, two))
            let session = SyncsSession(core: core)
            await session.start()
            await SkipFolder.start(locationId: from.id, path: "Films", syncs: session, core: core)
            let request = try #require(session.skipping)
            #expect(request.reason == .severalSyncs && request.memberships.count == 2)
            #expect(world.read("From/Films/.syncignore") == nil, "nothing is written before the answer")

            let alone = try #require(request.memberships.first { $0.id == first.sync.id })
            session.skipping = nil
            await SkipFolder.byList(locationId: from.id, path: "Films", membership: alone, syncs: session, core: core)
            #expect(world.read("From/Films/.syncignore") == nil)
            #expect(try await core.exclusions(syncId: first.sync.id).map(\.path) == ["Films"])

            // The answer no longer changes anything, so it is not asked.
            session.skipNotice = nil
            await SkipFolder.start(locationId: from.id, path: "Films", syncs: session, core: core)
            #expect(session.skipping == nil && session.skipNotice != nil)
            #expect(world.read("From/Films/.syncignore") != nil)
        }
    }

    @Test(
        "A new sync skips what was switched off before its first run; leaving New Sync leaves nothing",
        .timeLimit(.minutes(2)))
    func newSync() async throws {
        try await inAWorld { world in
            let core = world.core
            let (from, to) = (try await world.place("From"), try await world.place("To"))
            try world.write("From/Films/Old/a.txt", "a")
            try world.write("From/Notes/n.txt", "n")
            let form = await world.form("new", from, to)
            form.setSkipped("Films/Old", true)
            #expect(form.skippedAbove("Films/Old/1962") == "Films/Old")
            form.setSkipped("Films", true)
            #expect(form.skipped == ["Films"], "one file is enough")
            #expect(world.read("From/Films/.syncignore") == nil, "nothing is written while the form is up")

            let sync = try await world.save(form)
            #expect(world.read("From/Films/.syncignore") != nil)
            #expect(world.read("From/Films/Old/.syncignore") == nil)
            let session = SyncsSession(core: core)
            await session.start()
            _ = await session.run(sync.sync.id)
            #expect(world.read("To/Notes/n.txt") == "n")
            #expect(!FileManager.default.fileExists(atPath: world.root.appendingPathComponent("To/Films").path))
            #expect(try await core.alreadySkipped(locationId: from.id, folders: ["Films", "Notes"]) == ["Films"])

            // Another first folder forgets what was switched off in this one.
            let other = await world.form("other", from, to)
            other.setSkipped("Notes", true)
            await other.setHub(to.id)
            #expect(other.skipped.isEmpty)
        }
    }
}

/// The same over the stand-in core, for what real files on this device
/// cannot be: a place that only lets Ferry read.
@Suite("Skipping folders: what is asked")
@MainActor
struct SkipFolderModelTests {
    @Test("Where no file can be written, Ferry offers to remember the folder itself")
    func readOnly() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        core.syncWorld.state.withLock { $0.readOnly = [7] }
        await SkipFolder.start(locationId: 7, path: "Maps", syncs: session, core: core)
        #expect(session.problem == nil)
        let request = try #require(session.skipping)
        #expect(request.reason == .readOnly && request.memberships.map(\.sync.sync.id) == [5])
        session.skipping = nil
        await SkipFolder.byList(
            locationId: 7, path: "Maps", membership: request.memberships[0], syncs: session, core: core)
        #expect(session.skipNotice?.canUndo == true)
        #expect(try await core.exclusions(syncId: 5).map(\.path).sorted() == ["Films", "Maps"])
        let item = try #require(session.skipNotice?.item)
        await SkipFolder.undo(item, syncs: session, core: core)
        #expect(try await core.exclusions(syncId: 5).map(\.path) == ["Films"])
    }

    @Test("A file in the first folder is one row, however many places it counts for")
    func rows() {
        func skipped(_ pair: Int64, _ side: SyncSide, _ location: Int64, _ path: String) -> SkippedFolder {
            SkippedFolder(
                syncId: 1, pairId: pair, side: side, locationId: location, path: path, isGone: false, sinceMs: 0)
        }
        let rows = NotSynced.rows([
            skipped(11, .hub, 1, "Films"), skipped(12, .hub, 1, "Films"), skipped(12, .target, 3, "Books"),
        ])
        #expect(rows.map(\.folder.path) == ["Books", "Films"])
        #expect(rows.map(\.pairId) == [12, nil])
    }

    @Test("Sync This Again on a folder inside a skipped one names the folder above")
    func inside() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        try await core.skipFolder(syncId: 5, pairId: nil, path: "Maps")
        let taken = await SyncEntry.syncAgain(
            locationId: 7, path: "Maps/Old", isFolder: true, syncs: session, core: core)
        #expect(taken == 0)
        #expect(session.problem != nil)
        #expect(try await core.skippedFolders(syncId: 5).count == 1, "and changes nothing")
    }
}

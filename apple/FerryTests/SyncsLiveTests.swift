import FerryCore
import Foundation
import Testing

@testable import Ferry

/// The sync screens' models over the real core and real files: the pass
/// that proves the screens mean what the engine means. Everything happens in
/// folders this test makes in the app's own container, and is removed after.
@Suite("Syncs against the real core", .serialized)
@MainActor
struct SyncsLiveTests {
    /// What one test made, so it can be taken away whatever happened.
    @MainActor
    final class Made {
        let core: LiveCore
        let root: URL
        var syncs: [Int64] = []
        var vaults: [Int64] = []
        var locations: [Int64] = []

        init(core: LiveCore, root: URL) {
            self.core = core
            self.root = root
        }

        func tidy() async {
            for sync in syncs { try? await core.removeSync(id: sync, emptyTrash: true) }
            for vault in vaults { try? await core.removeVault(id: vault) }
            for location in locations.reversed() { try? await core.removeLocation(id: location) }
            try? FileManager.default.removeItem(at: root)
        }
    }

    private func made() async throws -> Made {
        let core = LiveCore()
        try await core.start()
        let documents = try await core.folders().documentsDir
        let root = URL(fileURLWithPath: documents).appendingPathComponent("ios-syncs-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        return Made(core: core, root: root)
    }

    private func folder(_ made: Made, _ name: String) async throws -> LocationRecord {
        let location = try await made.core.addLocation(
            draft: LocationDraft(
                name: "\(name) \(made.root.lastPathComponent)", connectionId: nil,
                path: made.root.appendingPathComponent(name).path, bookmark: nil, createFolder: true, probe: true))
        made.locations.append(location.id)
        return location
    }

    private func write(_ made: Made, _ folder: String, _ path: String, _ text: String) throws {
        let url = made.root.appendingPathComponent(folder).appendingPathComponent(path)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: url)
    }

    private func read(_ made: Made, _ folder: String, _ path: String) -> String? {
        let url = made.root.appendingPathComponent(folder).appendingPathComponent(path)
        return (try? Data(contentsOf: url)).map { String(decoding: $0, as: UTF8.self) }
    }

    private func status(_ session: SyncsSession, _ id: Int64) -> SyncStatus? {
        session.sync(id).map { session.status(of: $0) }
    }

    /// Previews a sync and approves what is shown, as the screen does.
    private func approve(_ made: Made, _ session: SyncsSession, _ syncId: Int64) async throws -> RunRecord {
        let plan = PlanPreviewModel(core: made.core, syncId: syncId)
        await plan.load()
        #expect(plan.phase == .loaded)
        await plan.approve(through: session)
        guard case .ran(let run) = plan.ending else {
            throw PreviewSyncs.error(.internal, "test.not-run", path: String(describing: plan.ending))
        }
        return run
    }

    @Test(
        "A location is removed with the sync just made on a folder inside it: nothing refuses, no file goes",
        .timeLimit(.minutes(2)))
    func removedWithAFreshSync() async throws {
        let made = try await made()
        let core = made.core
        do {
            let from = try await folder(made, "From")
            let holder = try await folder(made, "Holder")
            try write(made, "From", "a.txt", "a")
            // The sync's side is a folder inside Holder: a hidden location, seconds old.
            let side = try await core.addSyncFolder(locationId: holder.id, path: "Inside", createFolder: true)
            #expect(side.hidden)
            let sync = try await sync(made, "fresh", hub: from.id, target: side.id)
            let session = SyncsSession(core: core)
            await session.start()
            _ = try #require(await session.run(sync.sync.id))
            #expect(read(made, "Holder", "Inside/a.txt") == "a")

            let plan = try #require(
                RemovalPlan.make(
                    .location(holder.id), locations: try await core.locations(),
                    vaults: try await core.vaults().map(\.vault), syncs: try await core.syncs()))
            #expect(plan.syncs.map(\.id) == [sync.sync.id])
            #expect(plan.locations.map(\.id) == [holder.id], "the hidden folder is not removed by name")
            try await plan.carryOut(core: core, syncsSession: session)
            let left = try await core.locations()
            #expect(!left.contains { $0.id == holder.id || $0.id == side.id })
            #expect(left.contains { $0.id == from.id })
            #expect(try await !core.syncs().contains { $0.sync.id == sync.sync.id })
            #expect(read(made, "Holder", "Inside/a.txt") == "a", "the files stay")
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    @Test(
        "A hidden folder is moved into the Files app and back: the sync keeps what it knows and copies nothing",
        .timeLimit(.minutes(3)))
    func shownAndHidden() async throws {
        let made = try await made()
        let core = made.core
        let name = "ios-vis-\(made.root.lastPathComponent)"
        var paths: [String] = []
        do {
            let from = try await folder(made, "From")
            for index in 1...5 { try write(made, "From", "Notes/note \(index).txt", "note \(index)") }
            let hidden = try await SyncPlaces.privateLocation(named: name, among: [], core: core)
            made.locations.append(hidden.id)
            paths.append(hidden.path)
            let folders = try await core.folders()
            #expect(
                FolderVisibility.direction(
                    for: hidden, documents: folders.documentsDir, support: folders.supportDir) == .show)
            #expect(PlaceWhere.of(hidden) == .hidden)

            let session = SyncsSession(core: core)
            await session.start()
            let form = SyncFormModel(core: core)
            form.name = name
            await form.setHub(from.id)
            await form.addTarget(hidden.id)
            form.runsOnOpen = false
            let sync = try #require(await form.save(), "\(String(describing: form.problem))")
            made.syncs.append(sync.sync.id)
            await session.refresh()
            // An empty other side: the first run applies without asking.
            let first = try #require(await session.run(sync.sync.id))
            #expect(!first.needsApproval)
            #expect(first.run.counts.filesToTarget == 5)

            // Into the Files app.
            let shown = try await FolderVisibility.move(hidden, core: core)
            paths.append(shown.path)
            #expect(shown.id == hidden.id)
            #expect(shown.path == folders.documentsDir.trimmingSuffix("/") + "/" + name)
            #expect(!FileManager.default.fileExists(atPath: hidden.path))
            #expect(FileManager.default.fileExists(atPath: shown.path + "/Notes/note 3.txt"))
            #expect(!shown.name.contains("Hidden"))
            if case .files = PlaceWhere.of(shown) {} else { Issue.record("not in Files: \(PlaceWhere.of(shown))") }
            await session.refresh()
            #expect(session.sync(sync.sync.id)?.targets.allSatisfy { !$0.firstRun } == true)
            let after = try #require(await session.run(sync.sync.id))
            #expect(!after.needsApproval)
            #expect(after.run.counts.filesToTarget == 0 && after.run.counts.filesToHub == 0, "\(after.run)")
            #expect(after.run.counts.trashed == 0)
            // A change still crosses, to where the folder is now.
            try write(made, "From", "late.txt", "late")
            let late = try #require(await session.run(sync.sync.id))
            #expect(late.run.counts.filesToTarget == 1)
            #expect(FileManager.default.fileExists(atPath: shown.path + "/late.txt"))

            // And back to where only Ferry sees it.
            #expect(
                FolderVisibility.direction(
                    for: shown, documents: folders.documentsDir, support: folders.supportDir) == .hide)
            let back = try await FolderVisibility.move(shown, core: core)
            paths.append(back.path)
            #expect(PlaceWhere.of(back) == .hidden)
            #expect(FileManager.default.fileExists(atPath: back.path + "/late.txt"))
            let again = try #require(await session.run(sync.sync.id))
            #expect(!again.needsApproval)
            #expect(again.run.counts.filesToTarget == 0 && again.run.counts.filesToHub == 0)
        } catch {
            await made.tidy()
            for path in paths { try? FileManager.default.removeItem(atPath: path) }
            throw error
        }
        await made.tidy()
        for path in paths { try? FileManager.default.removeItem(atPath: path) }
    }

    @Test(
        "Two folders on the device, two-way: first run, changes each way, a deletion, the delete guard, and a conflict",
        .timeLimit(.minutes(3)))
    func twoWay() async throws {
        let made = try await made()
        do {
            try await twoWayBody(made)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    private func twoWayBody(_ made: Made) async throws {
        let core = made.core
        let left = try await folder(made, "Left")
        let right = try await folder(made, "Right")
        for index in 1...12 { try write(made, "Left", "Notes/note \(index).txt", "note \(index)") }
        try write(made, "Left", "Readme.md", "from the left")
        try write(made, "Right", "Elsewhere.txt", "from the right")

        let session = SyncsSession(core: core)
        await session.start()

        // New Sync, as the form saves it.
        let form = SyncFormModel(core: core)
        form.name = "ios-syncs two-way \(made.root.lastPathComponent)"
        await form.setHub(left.id)
        await form.addTarget(right.id)
        #expect(form.overlap == nil)
        form.runsOnOpen = false
        let sync = try #require(await form.save(), "\(String(describing: form.problem))")
        made.syncs.append(sync.sync.id)
        let pair = try #require(sync.targets.first).pairId
        await session.refresh()
        #expect(status(session, sync.sync.id) == .notRunYet)

        // Run Now on a first run stops, changes nothing, and asks.
        let stopped = try #require(await session.run(sync.sync.id))
        #expect(stopped.needsApproval)
        #expect(read(made, "Right", "Readme.md") == nil, "a stopped run changed nothing")
        #expect(status(session, sync.sync.id) == .needsApproval)

        // The preview: nothing deleted, every item with its reason.
        let plan = PlanPreviewModel(core: core, syncId: sync.sync.id)
        await plan.load()
        #expect(plan.firstRun)
        #expect(plan.guards.contains { ["first_run", "first_run_conflicts", "unrelated_folders"].contains($0.code) })
        let summary = try #require(plan.pairs.first?.summary)
        #expect(summary.copyToTarget == 13)
        #expect(summary.copyToHub == 1)
        #expect(summary.removesOnHub == 0 && summary.removesOnTarget == 0)
        #expect(plan.items.filter(\.isChange).allSatisfy { !$0.reasonCode.isEmpty })
        let names = SideNames(hub: "Left", target: "Right")
        for item in plan.items {
            #expect(
                SyncReason.words(code: item.reasonCode, fallback: "", names) != "",
                "no words for the engine's reason \(item.reasonCode)")
        }

        // Approve: the files arrive on both sides.
        await plan.approve(through: session)
        guard case .ran(let first) = plan.ending else {
            Issue.record(
                "the first run did not run: \(String(describing: plan.ending)) \(String(describing: plan.problem))")
            return
        }
        #expect(first.result == .done)
        #expect(first.counts.filesToTarget == 13)
        #expect(first.counts.filesToHub == 1)
        #expect(read(made, "Right", "Notes/note 3.txt") == "note 3")
        #expect(read(made, "Left", "Elsewhere.txt") == "from the right")
        #expect(status(session, sync.sync.id) == .upToDate)

        // A second run has nothing to do (promise P3), and needs no approval.
        let again = try #require(await session.run(sync.sync.id))
        #expect(!again.needsApproval)
        #expect(again.run.counts.filesToTarget == 0 && again.run.counts.filesToHub == 0)

        // A change each way, and a deletion that goes to trash.
        try await Task.sleep(for: .milliseconds(1100))
        try write(made, "Left", "Readme.md", "changed on the left, and longer")
        try write(made, "Right", "Notes/new on the right.txt", "new")
        try FileManager.default.removeItem(at: made.root.appendingPathComponent("Left/Notes/note 8.txt"))
        let third = try #require(await session.run(sync.sync.id))
        #expect(
            third.run.result == .done,
            "\(String(describing: third.run.detail)) \(String(describing: third.run.errorCode))")
        #expect(read(made, "Right", "Readme.md") == "changed on the left, and longer")
        #expect(read(made, "Left", "Notes/new on the right.txt") == "new")
        #expect(read(made, "Right", "Notes/note 8.txt") == nil)
        let trash = SyncTrashModel(core: core, syncId: sync.sync.id)
        await trash.load()
        #expect(trash.groups.first?.entries.contains { $0.originalPath == "Notes/note 8.txt" } == true)
        let items = RunDetailModel(core: core, runId: third.run.id)
        await items.load()
        #expect(items.items.count >= 3)

        // Put the deleted file back from trash: it returns to where it was.
        let entry = try #require(trash.groups.first?.entries.first { $0.originalPath == "Notes/note 8.txt" })
        await trash.restore(entry)
        #expect(trash.problem == nil)
        #expect(read(made, "Right", "Notes/note 8.txt") == "note 8")
        let afterRestore = try #require(await session.run(sync.sync.id))
        #expect(afterRestore.run.result == .done)
        #expect(read(made, "Left", "Notes/note 8.txt") == "note 8", "a restored file is a new file, and syncs back")

        // The delete guard (more than 25% of a side and more than 10 files):
        // most of one side goes; the run stops and asks.
        for index in 1...12 {
            try FileManager.default.removeItem(at: made.root.appendingPathComponent("Left/Notes/note \(index).txt"))
        }
        let held = try #require(await session.run(sync.sync.id))
        #expect(held.needsApproval)
        #expect(read(made, "Right", "Notes/note 1.txt") == "note 1", "nothing is removed before approval")
        let guarded = PlanPreviewModel(core: core, syncId: sync.sync.id)
        await guarded.load()
        let stop = try #require(guarded.guards.first { $0.code == "too_many_deletes" }, "\(guarded.guards.map(\.code))")
        let sentence = stop.sentence(names)
        #expect(sentence.contains("12"), "\(sentence)")
        #expect(sentence.contains("Right"), "\(sentence)")
        await guarded.approve(through: session)
        guard case .ran(let removed) = guarded.ending else {
            Issue.record("the guarded run was not approved: \(String(describing: guarded.ending))")
            return
        }
        #expect(removed.counts.trashed == 12)
        #expect(read(made, "Right", "Notes/note 1.txt") == nil)
        await trash.load()
        #expect(trash.summary.entries >= 12, "what the approved run removed is in trash")

        // Both sides change the same file: keep-both settles it by itself.
        try await Task.sleep(for: .milliseconds(1100))
        try write(made, "Left", "Readme.md", "the left's version")
        try write(made, "Right", "Readme.md", "the right's version, which is longer")
        let both = try #require(await session.run(sync.sync.id))
        #expect(both.run.counts.conflicts == 1)
        let inbox = ConflictsModel(core: core, syncId: sync.sync.id)
        await inbox.load()
        #expect(inbox.open.isEmpty, "keep-both leaves nothing to decide")
        let settled = try #require(inbox.settled.first)
        #expect(settled.kind == .bothChanged)
        #expect(settled.resolution == .keepBoth)
        let copy = try #require(settled.keptCopy)
        #expect(read(made, "Left", copy) != nil || read(made, "Right", copy) != nil)

        // Left out: a folder stops syncing, and comes back.
        let excluded = try await core.exclude(
            syncId: sync.sync.id, pairId: pair, path: "Notes", isFolder: true, removeCopies: false)
        #expect(excluded.exclusions.count == 1)
        try write(made, "Left", "Notes/left out.txt", "stays here")
        _ = try #require(await session.run(sync.sync.id))
        #expect(read(made, "Right", "Notes/left out.txt") == nil)
        try await core.include(exclusionId: try #require(excluded.exclusions.first?.id))
        _ = try #require(await session.run(sync.sync.id))
        #expect(read(made, "Right", "Notes/left out.txt") == "stays here")

        // History, newest first, each line in words.
        let runs = try await core.syncRuns(syncId: sync.sync.id, after: nil, limit: 50).runs
        #expect(runs.count >= 8)
        #expect(runs.allSatisfy { !$0.line(names).isEmpty })

        // Reset: the next run is a first run again, and deletes nothing.
        try await core.resetSync(id: sync.sync.id)
        await session.refresh()
        #expect(session.sync(sync.sync.id)?.targets.allSatisfy(\.firstRun) == true)
    }

    @Test(
        "A mirror: a file Ferry did not put in the copy waits in the inbox, and is settled there",
        .timeLimit(.minutes(2)))
    func mirrorConflict() async throws {
        let made = try await made()
        do {
            try await mirrorBody(made)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    private func mirrorBody(_ made: Made) async throws {
        let core = made.core
        let source = try await folder(made, "Source")
        let copy = try await folder(made, "Copy")
        try write(made, "Source", "a.txt", "a")
        try write(made, "Source", "b.txt", "b")
        let session = SyncsSession(core: core)
        await session.start()
        let form = SyncFormModel(core: core)
        form.name = "ios-syncs mirror \(made.root.lastPathComponent)"
        form.mode = .mirror
        form.runsOnOpen = false
        await form.setHub(source.id)
        await form.addTarget(copy.id)
        let sync = try #require(await form.save())
        made.syncs.append(sync.sync.id)
        let first = try await approve(made, session, sync.sync.id)
        #expect(first.counts.filesToTarget == 2)

        // A stranger in the mirror.
        try write(made, "Copy", "stray.txt", "not from the source")
        let run = try #require(await session.run(sync.sync.id))
        #expect(run.run.result == .doneWithIssues || run.run.counts.conflicts == 1, "\(run.run)")
        #expect(
            read(made, "Copy", "stray.txt") == "not from the source", "the mirror never removes what it did not write")
        await session.refresh()
        #expect(session.openConflicts >= 1)
        #expect(status(session, sync.sync.id) == .issues)

        let inbox = ConflictsModel(core: core, syncId: sync.sync.id)
        await inbox.load()
        let stray = try #require(inbox.open.first { $0.path == "stray.txt" })
        #expect(stray.kind == .unknownInMirror)
        #expect(stray.target.size == 19)
        #expect(!ConflictsModel.allows(.keepHub, for: stray) || stray.hub.size != nil)
        await inbox.resolve(stray, .keepTarget)
        #expect(inbox.problem == nil, "\(String(describing: inbox.problem))")
        #expect(inbox.open.isEmpty)
        #expect(inbox.settled.first?.resolution == .keepTarget)
        #expect(read(made, "Copy", "stray.txt") == "not from the source")
        await session.refresh()
        #expect(try await core.openConflictCount(syncId: sync.sync.id) == 0)
    }

    @Test(
        "A folder mirrored into a vault Ferry created: encrypted there, waiting while locked, running when unlocked",
        .timeLimit(.minutes(3)))
    func intoAVault() async throws {
        let made = try await made()
        do {
            try await vaultBody(made)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    private func vaultBody(_ made: Made) async throws {
        let core = made.core
        let papers = try await folder(made, "Papers")
        let storage = try await folder(made, "Storage")
        try write(made, "Papers", "Passport.txt", "a scan of a passport")
        try write(made, "Papers", "Tax/2025.txt", "figures")

        // The vault, made by the setup screens' own model.
        let setup = SetupSession(core: core, services: .preview())
        await setup.start()
        let password = "tide-pool-lantern-42"
        let create = CreateVaultModel(session: setup, locationId: storage.id)
        await create.prepare()
        create.name = "ios-syncs-vault-\(made.root.lastPathComponent.suffix(8))"
        create.password = password
        create.confirmation = password
        create.acknowledged = true
        await create.create()
        guard case .done(let vault) = create.stage else {
            Issue.record("the vault was not created: \(String(describing: create.problem))")
            return
        }
        made.vaults.append(vault.vault.id)
        made.locations.append(vault.vault.storageLocationId)
        let inside = try #require(vault.vault.locationId)

        let session = SyncsSession(core: core)
        await session.start()
        #expect(session.vault(inside: inside)?.vault.id == vault.vault.id)
        let form = SyncFormModel(core: core)
        form.name = "ios-syncs into a vault \(made.root.lastPathComponent)"
        form.mode = .mirror
        await form.setHub(papers.id)
        await form.addTarget(inside)
        #expect(form.overlap == nil, "\(String(describing: form.overlap))")
        let sync = try #require(await form.save(), "\(String(describing: form.problem))")
        made.syncs.append(sync.sync.id)
        await session.refresh()

        let first = try await approve(made, session, sync.sync.id)
        #expect(first.result == .done)
        #expect(first.counts.filesToTarget == 2)
        let plain = Data("a scan of a passport".utf8)
        #expect(try await core.readHead(locationId: inside, path: "Passport.txt", length: 64) == plain)

        // On disk there is only ciphertext: no name and no content in the clear.
        let stored = FileManager.default.enumerator(
            at: made.root.appendingPathComponent("Storage"), includingPropertiesForKeys: nil)
        var files = 0
        while let url = stored?.nextObject() as? URL {
            var isFolder: ObjCBool = false
            guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isFolder), !isFolder.boolValue else {
                continue
            }
            files += 1
            #expect(!url.lastPathComponent.contains("Passport"))
            if let data = try? Data(contentsOf: url) { #expect(data.range(of: plain) == nil) }
        }
        #expect(files >= 3, "the vault's own files and the two encrypted ones")

        // Locked: the sync waits. It is not a failure, and nothing is lost.
        #expect(try await core.lockVault(id: vault.vault.id))
        try write(made, "Papers", "Later.txt", "added while locked")
        await session.reloadPlaces()
        let waiting = try #require(await session.run(sync.sync.id))
        #expect(waiting.run.result == .waiting, "\(waiting.run)")
        #expect(SyncWaiting.code(in: waiting.run.detail) == "locked", "\(String(describing: waiting.run.detail))")
        let overview = try #require(session.sync(sync.sync.id))
        #expect(session.status(of: overview) == .waiting(waiting.run.detail))
        #expect(session.lockedVault(of: overview)?.vault.id == vault.vault.id)
        let lockedPlan = PlanPreviewModel(core: core, syncId: sync.sync.id)
        await lockedPlan.load()
        #expect(lockedPlan.allWaiting)

        // Unlocked: the session runs what was waiting for it, by itself.
        _ = try await core.unlockVault(id: vault.vault.id, password: password)
        for _ in 0..<200 {
            if let data = try? await core.readHead(locationId: inside, path: "Later.txt", length: 64), !data.isEmpty {
                break
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        #expect(
            try await core.readHead(locationId: inside, path: "Later.txt", length: 64)
                == Data("added while locked".utf8),
            "the sync that waited for the vault ran when it was unlocked")
    }

    /// Runs a test's body, and takes away what it made whatever happened.
    private func tidied(_ body: (Made) async throws -> Void) async throws {
        let made = try await made()
        do {
            try await body(made)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }

    /// A sync between two sides, as the form saves it. It does not run by
    /// itself: the test says when.
    private func sync(
        _ made: Made, _ name: String, hub: Int64, target: Int64, mode: SyncMode = .twoWay, review: Bool = false
    ) async throws
        -> SyncOverview
    {
        let form = SyncFormModel(core: made.core)
        form.reviewFirstRun = review
        form.name = "ios-syncs \(name) \(made.root.lastPathComponent)"
        form.mode = mode
        form.runsOnOpen = false
        await form.setHub(hub)
        await form.addTarget(target)
        #expect(form.overlap == nil, "\(String(describing: form.overlap))")
        let sync = try #require(await form.save(), "\(String(describing: form.problem))")
        made.syncs.append(sync.sync.id)
        return sync
    }

    @Test(
        "A folder inside a location is a side of a sync: hidden, named by its place, and only its files cross",
        .timeLimit(.minutes(2)))
    func folderSides() async throws {
        try await tidied { made in
            let core = made.core
            let base = try await folder(made, "Base")
            let dest = try await folder(made, "Dest")
            try write(made, "Base", "Photos/2026/a.txt", "a")
            try write(made, "Base", "Photos/2026/Trip/b.txt", "b")
            try write(made, "Base", "Other/c.txt", "c")

            // What to sync must be there.
            await #expect(throws: FerryError.self) {
                _ = try await SyncPlaces.location(for: "Photos/1999", in: base, role: .hub, core: core)
            }
            let from = try await SyncPlaces.location(for: "Photos/2026", in: base, role: .hub, core: core)
            #expect(from.hidden)
            #expect(from.parentLocationId == base.id)
            #expect(from.parentPath == "Photos/2026")
            #expect(try await SyncPlaces.location(for: "Photos/2026", in: base, role: .hub, core: core).id == from.id)
            // Where to is made when it is not there.
            let into = try await SyncPlaces.location(for: "Backups/Photos", in: dest, role: .target, core: core)
            #expect(into.hidden)
            var isFolder: ObjCBool = false
            #expect(
                FileManager.default.fileExists(
                    atPath: made.root.appendingPathComponent("Dest/Backups/Photos").path, isDirectory: &isFolder)
                    && isFolder.boolValue)

            let session = SyncsSession(core: core)
            await session.start()
            #expect(session.locations.contains { $0.id == from.id }, "the core lists hidden locations too")
            #expect(!session.places.contains { $0.hidden }, "no picker offers one")
            #expect(session.places.contains { $0.id == base.id })
            #expect(session.name(of: from.id) == "\(base.name) › Photos/2026")
            #expect(session.name(of: into.id) == "\(dest.name) › Backups/Photos")

            let sync = try await sync(made, "folder sides", hub: from.id, target: into.id)
            await session.refresh()
            let names = session.names(try #require(session.sync(sync.sync.id)))
            #expect(names == SideNames(hub: "\(base.name) › Photos/2026", target: "\(dest.name) › Backups/Photos"))

            let run = try await approve(made, session, sync.sync.id)
            #expect(run.result == .done)
            #expect(run.counts.filesToTarget == 2)
            #expect(read(made, "Dest", "Backups/Photos/a.txt") == "a")
            #expect(read(made, "Dest", "Backups/Photos/Trip/b.txt") == "b")
            #expect(read(made, "Dest", "Backups/Photos/Other/c.txt") == nil)
            #expect(read(made, "Dest", "Other/c.txt") == nil, "what is outside the folder stays where it is")

            // Back the other way, into the folder and nowhere else.
            try write(made, "Dest", "Backups/Photos/d.txt", "d")
            let second = try #require(await session.run(sync.sync.id))
            #expect(second.run.result == .done, "\(second.run)")
            #expect(read(made, "Base", "Photos/2026/d.txt") == "d")

            // Don't Sync This on a file browsed through the place.
            let found = SyncEntry.memberships(locationId: base.id, path: "Photos/2026/Trip/b.txt", syncs: session)
            #expect(found.map(\.path) == ["Trip/b.txt"])
            #expect(SyncEntry.memberships(locationId: base.id, path: "Other/c.txt", syncs: session).isEmpty)
        }
    }

    @Test(
        "A folder inside a vault is a side: encrypted there, and the sync waits for that vault while it is locked",
        .timeLimit(.minutes(3)))
    func folderInAVault() async throws {
        try await tidied { made in
            let core = made.core
            let papers = try await folder(made, "Papers")
            let storage = try await folder(made, "Storage")
            try write(made, "Papers", "Scans/passport.txt", "a scan of a passport")
            try write(made, "Papers", "Elsewhere.txt", "not for the vault")

            let setup = SetupSession(core: core, services: .preview())
            await setup.start()
            let password = "tide-pool-lantern-42"
            let create = CreateVaultModel(session: setup, locationId: storage.id)
            await create.prepare()
            create.name = "ios-syncs-vault-\(made.root.lastPathComponent.suffix(8))"
            create.password = password
            create.confirmation = password
            create.acknowledged = true
            await create.create()
            guard case .done(let vault) = create.stage else {
                Issue.record("the vault was not created: \(String(describing: create.problem))")
                return
            }
            made.vaults.append(vault.vault.id)
            made.locations.append(vault.vault.storageLocationId)
            let inside = try #require(vault.vault.locationId)

            let session = SyncsSession(core: core)
            await session.start()
            let vaultPlace = try #require(session.location(inside))
            let from = try await SyncPlaces.location(for: "Scans", in: papers, role: .hub, core: core)
            let into = try await SyncPlaces.location(for: "Kept/Scans", in: vaultPlace, role: .target, core: core)
            #expect(into.hidden)
            #expect(into.parentLocationId == inside)
            await session.reloadPlaces()
            #expect(session.name(of: into.id) == "\(vaultPlace.name) › Kept/Scans")
            #expect(session.vault(inside: into.id)?.vault.id == vault.vault.id, "a folder in a vault is in that vault")

            let sync = try await sync(made, "into a vault's folder", hub: from.id, target: into.id, mode: .mirror)
            await session.refresh()
            let first = try await approve(made, session, sync.sync.id)
            #expect(first.result == .done)
            #expect(first.counts.filesToTarget == 1)
            let plain = Data("a scan of a passport".utf8)
            #expect(try await core.readHead(locationId: inside, path: "Kept/Scans/passport.txt", length: 64) == plain)

            // On disk, ciphertext only.
            let stored = FileManager.default.enumerator(
                at: made.root.appendingPathComponent("Storage"), includingPropertiesForKeys: nil)
            while let url = stored?.nextObject() as? URL {
                #expect(!url.lastPathComponent.contains("passport"))
                #expect(!url.lastPathComponent.contains("Scans"))
                if let data = try? Data(contentsOf: url) { #expect(data.range(of: plain) == nil) }
            }

            // Locked: the sync waits, and the screens know which vault for.
            #expect(try await core.lockVault(id: vault.vault.id))
            await session.reloadPlaces()
            let waiting = try #require(await session.run(sync.sync.id))
            #expect(waiting.run.result == .waiting, "\(waiting.run)")
            let overview = try #require(session.sync(sync.sync.id))
            #expect(session.lockedVault(of: overview)?.vault.id == vault.vault.id)
        }
    }

    @Test(
        "What a stopped run recorded is read without a new run, and approving it is one run",
        .timeLimit(.minutes(2)))
    func pendingApproval() async throws {
        try await tidied { made in
            let core = made.core
            let left = try await folder(made, "Left")
            let right = try await folder(made, "Right")
            for index in 1...13 { try write(made, "Left", "file \(index).txt", "text \(index)") }
            let session = SyncsSession(core: core)
            await session.start()
            // "Review the first run before it applies" is on: without it a
            // first run into an empty folder applies at once (D-19).
            let sync = try await sync(made, "pending", hub: left.id, target: right.id, review: true)
            let id = sync.sync.id
            await session.refresh()
            func runs() async throws -> Int { try await core.syncRuns(syncId: id, after: nil, limit: 50).runs.count }

            #expect(try await core.pendingApprovalDetail(syncId: id) == nil, "nothing has stopped yet")

            // The first run stops and records why.
            let stopped = try #require(await session.run(id))
            #expect(stopped.needsApproval)
            let waiting = try #require(try await core.pendingApprovalDetail(syncId: id))
            #expect(waiting.run.id == stopped.run.id)
            #expect(waiting.guards.contains { $0.guard.code == "first_run" })
            #expect(waiting.guards.allSatisfy { $0.locationId == right.id })
            #expect(try await runs() == 1)

            let plan = PlanPreviewModel(core: core, syncId: id)
            await plan.load()
            #expect(plan.pending?.run.id == stopped.run.id)
            #expect(plan.stops == waiting.guards)
            #expect(try await runs() == 1, "looking at the plan starts no run")
            await plan.approve(through: session)
            guard case .ran(let first) = plan.ending else {
                Issue.record("the first run was not approved: \(String(describing: plan.ending))")
                return
            }
            #expect(first.counts.filesToTarget == 13)
            #expect(try await runs() == 2, "approving is one more run, not two")
            #expect(try await core.pendingApprovalDetail(syncId: id) == nil)
            #expect(try await core.syncRunPairs(runId: first.id).map(\.result) == [.done])

            // The delete guard: 12 of 13 gone on one side.
            for index in 1...12 {
                try FileManager.default.removeItem(at: made.root.appendingPathComponent("Left/file \(index).txt"))
            }
            let held = try #require(await session.run(id))
            #expect(held.needsApproval)
            let detail = try #require(try await core.pendingApprovalDetail(syncId: id))
            let stop = try #require(detail.guards.first { $0.guard.code == "too_many_deletes" })
            #expect(stop.guard.removes == 12)
            #expect(stop.guard.files == 13)
            #expect(try await core.syncRunPairs(runId: held.run.id).first?.result == .stoppedByGuard)
            #expect(read(made, "Right", "file 1.txt") == "text 1", "a stopped run changed nothing")

            await plan.load()
            #expect(plan.stops.contains { $0.guard.code == "too_many_deletes" && $0.guard.removes == 12 })
            let before = try await runs()
            await plan.approve(through: session)
            guard case .ran(let second) = plan.ending else {
                Issue.record("the guarded run was not approved: \(String(describing: plan.ending))")
                return
            }
            #expect(second.counts.trashed == 12)
            #expect(try await runs() == before + 1)
            #expect(read(made, "Right", "file 1.txt") == nil)
            #expect(read(made, "Right", "file 13.txt") == "text 13")
        }
    }

    @Test("A run the screens did not start shows as running and is cancelled from them", .timeLimit(.minutes(2)))
    func cancelAnothersRun() async throws {
        try await tidied { made in
            let core = made.core
            let from = try await folder(made, "From")
            let to = try await folder(made, "To")
            try write(made, "From", "first.txt", "first")
            let session = SyncsSession(core: core)
            await session.start()
            let sync = try await sync(made, "cancel", hub: from.id, target: to.id)
            let id = sync.sync.id
            await session.refresh()
            _ = try await approve(made, session, id)

            // Enough to copy that the run is still at it when it is stopped.
            let block = Data(repeating: 0x2E, count: 64 * 1024)
            for index in 1...1500 {
                try block.write(to: made.root.appendingPathComponent("From/more \(index).bin"))
            }
            // Started behind the session's back, as a schedule would.
            let handle = try await core.startSync(id: id, trigger: .scheduled)
            #expect(handle.syncId() == id)
            #expect(await core.runningSyncs().contains { $0.syncId() == id })
            await SyncFixture.eventually("the session takes the run up") { session.canCancel(id) }
            #expect(status(session, id) == .syncing)

            session.cancel(id)
            let outcome = try await handle.wait()
            #expect(outcome.run.wasCancelled, "\(outcome.run)")
            #expect(handle.runId() == outcome.run.id)
            let copied = (1...1500).count { read(made, "To", "more \($0).bin") != nil }
            #expect(copied < 1500, "the run stopped before the end")
            await SyncFixture.eventually("the run is over for the session") {
                !session.canCancel(id) && session.live[id] == nil
            }
            await session.refresh()
            #expect(status(session, id) == .cancelled)
            #expect(await !core.runningSyncs().contains { $0.syncId() == id })
        }
    }

    @Test("The time zone is told to the core, and what is due at launch runs", .timeLimit(.minutes(1)))
    func hooks() async throws {
        let made = try await made()
        do {
            let core = made.core
            let from = try await folder(made, "From")
            let to = try await folder(made, "To")
            try write(made, "From", "one.txt", "one")
            let session = SyncsSession(core: core)
            await session.start()
            let form = SyncFormModel(core: core)
            form.name = "ios-syncs on open \(made.root.lastPathComponent)"
            await form.setHub(from.id)
            await form.addTarget(to.id)
            #expect(form.runsOnOpen, "a new sync syncs when the app opens")
            let sync = try #require(await form.save())
            made.syncs.append(sync.sync.id)
            _ = try await approve(made, session, sync.sync.id)

            // Coming forward runs what is due: the on-open sync picks up a new file.
            try write(made, "From", "two.txt", "two")
            session.wentToBackground()
            await session.cameForward()
            for _ in 0..<100 where read(made, "To", "two.txt") == nil {
                try await Task.sleep(for: .milliseconds(100))
            }
            #expect(read(made, "To", "two.txt") == "two")
            let runs = try await core.syncRuns(syncId: sync.sync.id, after: nil, limit: 5).runs
            #expect(runs.first?.trigger == .onOpen)
        } catch {
            await made.tidy()
            throw error
        }
        await made.tidy()
    }
}

extension String {
    fileprivate func trimmingSuffix(_ suffix: String) -> String {
        hasSuffix(suffix) ? String(dropLast(suffix.count)) : self
    }
}

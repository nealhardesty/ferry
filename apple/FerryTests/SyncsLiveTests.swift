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
        #expect(plan.guards.contains { $0.code == "first_run" })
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

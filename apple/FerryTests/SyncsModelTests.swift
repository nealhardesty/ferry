import FerryCore
import Foundation
import Testing

@testable import Ferry

/// What the sync tests share: the stand-in core with its sample syncs
/// (PreviewSyncs.swift), answering at once.
@MainActor
enum SyncFixture {
    static func core() -> PreviewCore {
        let core = PreviewCore(setup: PreviewSetup(scenario: .populated, delay: .zero))
        core.world.pace = .zero
        core.syncWorld.pace = .zero
        return core
    }

    static func session(_ core: PreviewCore) async -> SyncsSession {
        let session = SyncsSession(core: core)
        await session.start()
        return session
    }

    static func sync(_ session: SyncsSession, _ id: Int64) throws -> SyncOverview {
        try #require(session.sync(id), "no sample sync \(id)")
    }

    /// Waits until something is true, for what arrives by an event.
    static func eventually(
        _ what: String, sourceLocation: SourceLocation = #_sourceLocation, _ check: () -> Bool
    ) async {
        for _ in 0..<400 {
            if check() { return }
            try? await Task.sleep(for: .milliseconds(5))
        }
        Issue.record("never happened: \(what)", sourceLocation: sourceLocation)
    }
}

@Suite("The Syncs list: every state a sync can be in")
@MainActor
struct SyncsSessionTests {
    @Test("Each sample sync shows the state it is in, and waiting is never failed")
    func states() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        #expect(session.phase == .loaded)
        #expect(
            session.syncs.map(\.sync.settings.name) == [
                "Notes", "Photos to NAS", "Papers backup", "Documents", "Travel plans", "Scans inbox", "Old archive",
            ])
        func status(_ id: Int64) throws -> SyncStatus { session.status(of: try SyncFixture.sync(session, id)) }
        #expect(try status(1) == .upToDate)
        #expect(try status(2) == .syncing)
        #expect(try status(3) == .waiting("locked"))
        #expect(try status(4) == .needsApproval)
        #expect(try status(5) == .issues)
        #expect(try status(6) == .notRunYet)
        #expect(try status(7) == .off)
        #expect(session.openConflicts == 3)

        let papers = try SyncFixture.sync(session, 3)
        #expect(session.lockedVault(of: papers)?.vault.name == "Papers")
        #expect(String(localized: SyncStatus.waiting("locked").title) == "Waiting for a vault to be unlocked")
    }

    @Test("The two sides are named by what they are")
    func names() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let notes = try SyncFixture.sync(session, 1)
        #expect(session.names(notes) == SideNames(hub: DeviceFolderName.own, target: "Nextcloud"))
        let photos = try SyncFixture.sync(session, 2)
        #expect(session.names(photos).target == "2 folders")
        #expect(session.names(photos, pair: 22).target == "Archive")
        let mirror = SyncSidesLine.spoken(.mirror, session.names(photos, pair: 21))
        #expect(mirror == "Mirror of \(DeviceFolderName.own) in NAS")
    }

    @Test("A list that cannot be read says so, and reads again")
    func failure() async throws {
        let core = SyncFixture.core()
        core.syncWorld.failNext(with: PreviewSyncs.error(.internal, "db.busy"))
        let session = SyncsSession(core: core)
        await session.refresh()
        guard case .failed(let error) = session.phase else {
            Issue.record("the list did not fail")
            return
        }
        #expect(error.code == "db.busy")
        await session.refresh()
        #expect(session.phase == .loaded)
    }

    @Test("Live progress is pieced together from the core's events")
    func live() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let plan = PreviewSyncs.summary(toTarget: 2, bytesToTarget: 300)
        core.send(.syncRunStarted(runId: 2001, syncId: 2, trigger: .onOpen))
        core.send(.syncPairScanning(runId: 2001, pairId: 21))
        await SyncFixture.eventually("the run is live") { session.live[2]?.pairs[21] != nil }
        #expect(session.live[2]?.isScanning == true)
        #expect(session.live[2]?.fraction == nil, "no plan yet, so no fraction to show")

        core.send(.syncPairPlanned(runId: 2001, pairId: 21, summary: plan, guards: []))
        core.send(
            .syncItemStarted(
                runId: 2001, pairId: 21, itemId: 1, path: "Photos/Fog.png", action: .copy, side: .target, bytes: 100))
        core.send(.syncItemProgress(runId: 2001, itemId: 1, bytesDone: 50, bytesTotal: 100))
        await SyncFixture.eventually("half of the first file") { session.live[2]?.bytesDone == 50 }
        #expect(session.live[2]?.latest?.path == "Photos/Fog.png")
        core.send(
            .syncItemFinished(runId: 2001, pairId: 21, itemId: 1, path: "Photos/Fog.png", state: .done, code: nil))
        await SyncFixture.eventually("one of two") { session.live[2]?.itemsDone == 1 }
        #expect(session.live[2]?.itemsTotal == 2)
        #expect(session.live[2]?.bytesDone == 100)
        let fraction = try #require(session.live[2]?.fraction)
        #expect(abs(fraction - 1.0 / 3.0) < 0.001)

        core.send(.syncRunFinished(runId: 2001, syncId: 2, result: .done, counts: PreviewSyncs.counts(toTarget: 2)))
        await SyncFixture.eventually("the run is over") { session.live[2] == nil }
    }

    @Test("The strip stays from a run's last file to how it ended, and goes once")
    func stripHasNoGap() async throws {
        let core = SyncFixture.core()
        // The core takes a moment to run and to answer.
        core.syncWorld.pace = .milliseconds(2)
        let session = await SyncFixture.session(core)
        // Only the run that is looked at: another sample runs all along.
        let line = { session.stripRuns.contains { $0.syncId == 1 } }
        #expect(!line())
        let running = Task { await session.run(1) }
        await SyncFixture.eventually("the strip names it") { line() }
        var gaps = 0
        for _ in 0..<200_000 where session.stripEnding?.syncId != 1 {
            if !line() { gaps += 1 }
            await Task.yield()
        }
        #expect(session.stripEnding?.syncId == 1, "it never said how the run ended")
        #expect(gaps == 0, "its line was gone \(gaps) times")
        _ = await running.value
        #expect(!line(), "it says both that it runs and that it ended")
    }

    @Test("Sync Now runs a healthy sync, and a second run has nothing to do")
    func run() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let outcome = try #require(await session.run(1))
        #expect(outcome.run.result == .done)
        #expect(!outcome.needsApproval)
        #expect(outcome.run.counts.filesToTarget == 1)
        #expect(outcome.run.counts.filesToHub == 1)
        #expect(session.status(of: try SyncFixture.sync(session, 1)) == .upToDate)
        let again = try await core.previewSync(id: 1)
        #expect(again.isEmpty(), "promise P3: a second run plans nothing")
    }

    @Test("A sync whose vault is locked waits, and runs when the vault is unlocked")
    func lockedVault() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let outcome = try #require(await session.run(3))
        #expect(outcome.run.result == .waiting, "a locked vault is waiting, never failed")
        #expect(outcome.run.detail == "locked")
        #expect(session.status(of: try SyncFixture.sync(session, 3)) == .waiting("locked"))

        let papers = try SyncFixture.sync(session, 3)
        let vault = try #require(session.lockedVault(of: papers))
        _ = try await core.unlockVault(id: vault.vault.id, password: PreviewSetup.vaultPassword)
        core.send(.vaultUnlocked(vaultId: vault.vault.id))
        await SyncFixture.eventually("the waiting sync ran by itself") {
            session.sync(3).map { session.status(of: $0) } == .upToDate
        }
    }

    @Test("A run can be cancelled, and is said to be cancelled, not failed")
    func cancel() async throws {
        let core = SyncFixture.core()
        core.syncWorld.pace = .milliseconds(40)
        let session = await SyncFixture.session(core)
        #expect(!session.canCancel(1))
        async let running = session.run(1)
        await SyncFixture.eventually("the run can be cancelled") { session.canCancel(1) }
        session.cancel(1)
        let outcome = try #require(await running)
        #expect(outcome.run.wasCancelled)
        #expect(session.status(of: try SyncFixture.sync(session, 1)) == .cancelled)
        #expect(outcome.run.line(SideNames(hub: "a", target: "b")).contains("Stopped"))
    }

    @Test("A sync is switched off and on, moved, reset and deleted")
    func changes() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        await session.setEnabled(1, false)
        #expect(session.status(of: try SyncFixture.sync(session, 1)) == .off)
        #expect(await session.run(1) == nil, "a sync that is off does not run")
        #expect(session.problem?.error?.code == SyncCode.disabled)
        await session.setEnabled(1, true)

        await session.move(from: IndexSet(integer: 0), to: 3)
        #expect(session.syncs.prefix(3).map(\.sync.id) == [2, 3, 1])
        #expect(try await core.syncs().prefix(3).map(\.sync.id) == [2, 3, 1])

        try await core.resetSync(id: 4)
        await session.refresh()
        #expect(try SyncFixture.sync(session, 4).targets.allSatisfy(\.firstRun))
        let plan = try await core.previewSync(id: 4)
        #expect(plan.pairs().first?.summary.removesOnTarget == 0, "a first run deletes nothing")

        try await core.removeSync(id: 7, emptyTrash: false)
        await session.refresh()
        #expect(session.sync(7) == nil)
    }
}

@Suite("Plan preview and approval")
@MainActor
struct PlanPreviewTests {
    @Test("A first run says it deletes nothing, changes nothing until approved, then runs")
    func firstRun() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)

        // Run Now on a sync that never ran stops and asks.
        let stopped = try #require(await session.run(6))
        #expect(stopped.needsApproval)
        #expect(stopped.run.result == .stoppedByGuard)
        #expect(
            try await core.syncRunItems(runId: stopped.run.id, state: nil, pairId: nil, after: nil, limit: 10).items
                .isEmpty)
        #expect(session.status(of: try SyncFixture.sync(session, 6)) == .needsApproval)

        let model = PlanPreviewModel(core: core, syncId: 6)
        await model.load()
        #expect(model.phase == .loaded)
        #expect(model.firstRun)
        #expect(model.guards.map(\.code) == ["first_run"])
        #expect(model.pairs.first?.summary.copyToTarget == 9)
        #expect(model.pairs.first?.summary.removesOnTarget == 0)
        #expect(model.items.count == 9)
        #expect(model.items.allSatisfy { !$0.reasonCode.isEmpty }, "every item carries its reason")

        await model.approve(through: session)
        guard case .ran(let run) = model.ending else {
            Issue.record("the approved run did not run: \(String(describing: model.ending))")
            return
        }
        #expect(run.result == .done)
        #expect(run.counts.filesToTarget == 9)
        #expect(try SyncFixture.sync(session, 6).targets.first?.firstRun == false)
        #expect(session.status(of: try SyncFixture.sync(session, 6)) == .upToDate)
    }

    @Test("The mass-change guard is shown in words with its numbers, and approving applies that plan")
    func deleteGuard() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let model = PlanPreviewModel(core: core, syncId: 4)
        await model.load()
        let stop = try #require(model.guards.first)
        #expect(stop.code == "too_many_deletes")
        let names = session.names(try SyncFixture.sync(session, 4))
        let sentence = stop.sentence(names)
        #expect(sentence.contains("38"))
        #expect(sentence.contains("52"))
        #expect(sentence.contains("NAS"), "the side is named, never called the target")
        #expect(sentence.contains("25%"))
        #expect(model.pairs.first?.summary.removesOnTarget == 38)

        await model.approve(through: session)
        guard case .ran(let run) = model.ending else {
            Issue.record("the approved run did not run")
            return
        }
        #expect(run.counts.trashed == 38)
        #expect(
            try await core.syncTrash(pairId: 41, after: nil, limit: 100).entries.count == 38,
            "removed files are in trash")
        #expect(model.isEmpty)
    }

    @Test("A plan that grew since it was shown is not applied: the person looks again")
    func planChanged() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let model = PlanPreviewModel(core: core, syncId: 4)
        await model.load()
        // Behind the screen's back, the plan comes to remove more.
        core.syncWorld.state.withLock { state in
            state.plans[41]?.guards = [
                PreviewSyncs.guardRecord("too_many_deletes", side: .target, removes: 45, files: 52, percent: 25)
            ]
        }
        await model.approve(through: session)
        #expect(model.ending == .planChanged)
        #expect(try await core.syncTrash(pairId: 41, after: nil, limit: 100).entries.isEmpty, "nothing was removed")
        #expect(model.guards.first?.removes == 45, "the new plan is on screen")
    }

    @Test("What was shown covers what stopped only when no guard is new and no more is removed")
    func covered() {
        func pair(_ guards: [SyncGuard]) -> PairOutcome {
            var plan = PreviewSyncs.Plan()
            plan.guards = guards
            return PreviewSyncs.outcome(1, .stoppedByGuard, plan: plan)
        }
        func shown(_ guards: [SyncGuard]) -> [PairPlan] {
            [
                PairPlan(
                    pairId: 1, locationId: 2, waiting: nil, summary: PreviewSyncs.summary(), guards: guards,
                    firstRun: false, items: 0, changes: 0, issues: 0)
            ]
        }
        let deletes = PreviewSyncs.guardRecord("too_many_deletes", side: .target, removes: 20, files: 40, percent: 25)
        let fewer = PreviewSyncs.guardRecord("too_many_deletes", side: .target, removes: 12, files: 40, percent: 25)
        let more = PreviewSyncs.guardRecord("too_many_deletes", side: .target, removes: 21, files: 40, percent: 25)
        let otherSide = PreviewSyncs.guardRecord("too_many_deletes", side: .hub, removes: 20, files: 40, percent: 25)
        let empty = PreviewSyncs.guardRecord("empty_side", side: .target)
        #expect(PlanPreviewModel.covered([pair([deletes])], by: shown([deletes])))
        #expect(PlanPreviewModel.covered([pair([fewer])], by: shown([deletes])))
        #expect(!PlanPreviewModel.covered([pair([more])], by: shown([deletes])))
        #expect(!PlanPreviewModel.covered([pair([otherSide])], by: shown([deletes])))
        #expect(!PlanPreviewModel.covered([pair([deletes, empty])], by: shown([deletes])))
        #expect(!PlanPreviewModel.covered([pair([deletes])], by: shown([])))
        #expect(PlanPreviewModel.covered([pair([])], by: shown([])))
    }

    @Test("The item list pages and filters: changes only, and by action")
    func filters() async throws {
        let core = SyncFixture.core()
        let model = PlanPreviewModel(core: core, syncId: 4)
        await model.load()
        #expect(model.total == 41)
        #expect(model.items.count == 41)
        #expect(model.actions == [.trash, .copy])
        model.action = .copy
        #expect(model.visibleItems.count == 3)
        #expect(model.visibleItems.allSatisfy { $0.action == .copy })

        let notes = PlanPreviewModel(core: core, syncId: 1)
        await notes.load()
        #expect(notes.items.count == 2)
        notes.changesOnly = false
        await SyncFixture.eventually("the bookkeeping is listed too") { notes.items.count == 3 }
        #expect(notes.items.contains { !$0.isChange && $0.reasonCode == "same_content" })
    }

    @Test("A sync that waits has no plan to approve, and says what it waits for")
    func waiting() async throws {
        let core = SyncFixture.core()
        let model = PlanPreviewModel(core: core, syncId: 3)
        await model.load()
        #expect(model.allWaiting)
        #expect(model.pairs.first?.waiting == "locked")
    }

    @Test("Every reason and every guard has words that name the sides")
    func words() {
        let names = SideNames(hub: "iPhone", target: "Home Server")
        let codes = [
            "new_on_hub", "changed_on_hub", "new_on_target", "changed_on_target", "deleted_on_hub",
            "deleted_on_target", "missing_on_target", "mirror_restores", "change_beats_delete", "same_content",
            "already_in_sync", "gone_from_both", "let_go", "hub_wins_in_mirror", "both_changed", "conflict_copy",
            "conflict_hub_version", "rule_hub_wins", "rule_target_wins", "rule_newest_wins", "unknown_in_mirror",
            "empty_replacement", "type_changed", "replaced_by_folder", "replaced_by_file", "renamed_on_hub",
            "renamed_on_target", "new_folder", "folder_deleted", "link", "name_not_allowed", "read_only",
            "exclusion_removed",
        ]
        for code in codes {
            let words = SyncReason.words(code: code, fallback: "FALLBACK", names)
            #expect(words != "FALLBACK", "no words for \(code)")
            #expect(!words.lowercased().contains("hub"), "\(code) says hub")
            #expect(!words.lowercased().contains("target"), "\(code) says target")
        }
        #expect(
            SyncReason.words(code: "something_new", fallback: "the core's own words", names) == "the core's own words")
        for code in ["first_run", "needs_preview", "too_many_deletes", "empty_side", "identity", "no_space"] {
            let sentence = PreviewSyncs.guardRecord(
                code, side: .hub, removes: 3, files: 4, percent: 25, needed: 10, available: 5
            )
            .sentence(names)
            #expect(!sentence.contains(code))
            #expect(!sentence.lowercased().contains("the hub"))
        }
        #expect(SyncWaiting.code(in: "locked: Papers") == "locked")
        #expect(SyncWaiting.code(in: "not_on_wifi") == "not_on_wifi")
        #expect(SyncWaiting.code(in: nil).isEmpty)
        // A vault unlocked to skip what it cannot read has words of its
        // own, for either side, and is not said to be locked.
        for detail in ["locked.skipping_unreadable:hub", "locked.skipping_unreadable:target"] {
            #expect(SyncWaiting.isSkipping(detail))
            #expect(String(localized: SyncWaiting.words(detail)) != String(localized: SyncWaiting.words("locked")))
            #expect(String(localized: SyncWaiting.advice(detail)).contains("without skipping"))
            #expect(SyncWaiting.symbol(detail) != SyncWaiting.symbol("locked"))
        }
        #expect(!SyncWaiting.isSkipping("locked:target"))
        #expect(!SyncWaiting.isSkipping(nil))
        let vault = VaultRecord(
            id: 1, name: "Safe", storageLocationId: 2, locationId: 3, lockAfterSecs: nil, keepPassword: false,
            unattended: false, createdMs: 0, updatedMs: 0)
        func status(unlocked: Bool, skipping: Bool) -> VaultStatus {
            VaultStatus(
                vault: vault, unlocked: unlocked, cipher: nil, vaultUuid: nil, abilities: nil, idleSecs: nil,
                lockAfterSecs: 600, unaudited: true, skippingUnreadable: skipping)
        }
        #expect(String(localized: status(unlocked: false, skipping: false).stateWords) == "Locked")
        #expect(String(localized: status(unlocked: true, skipping: false).stateWords) == "Unlocked")
        #expect(String(localized: status(unlocked: true, skipping: true).stateWords).contains("skipping"))
        #expect(SyncAction.copy.words(side: .target, names) == "Copy to Home Server")
    }
}

@Suite("Conflicts, trash and what is left out")
@MainActor
struct SyncInboxTests {
    @Test("The inbox lists what waits and what was settled, and a choice settles one")
    func conflicts() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let model = ConflictsModel(core: core, syncId: nil)
        await model.load()
        #expect(model.open.map(\.path).sorted() == ["Itinerary.md", "Maps", "Tickets/Boarding pass.pdf"])
        #expect(model.settled.map(\.path) == ["Budget.csv"])

        let stray = try #require(model.open.first { $0.kind == .unknownInMirror })
        #expect(!ConflictsModel.allows(.keepHub, for: stray), "the first folder holds no file to keep")
        #expect(ConflictsModel.allows(.keepTarget, for: stray))
        await model.resolve(stray, .keepTarget)
        #expect(model.problem == nil)
        #expect(model.open.count == 2)
        #expect(model.settled.first { $0.id == stray.id }?.resolution == .keepTarget)
        await session.refresh()
        #expect(session.openConflicts == 2)

        let folder = try #require(model.open.first { $0.isFolder })
        #expect(!ConflictsModel.allows(.keepHub, for: folder))
        #expect(ConflictsModel.allows(.keepBoth, for: folder))
        await model.resolve(folder, .keepHub)
        #expect(model.problem?.error?.code == SyncCode.conflictNeedsKeepBoth, "the core's refusal is said in words")
        model.problem = nil
        await model.resolve(folder, .keepBoth)
        #expect(model.open.count == 1)

        let one = ConflictsModel(core: core, syncId: 1)
        await one.load()
        #expect(one.open.isEmpty && one.settled.isEmpty)
    }

    @Test("Trash is listed place by place with its size; an entry is put back; emptying says how much")
    func trash() async throws {
        let core = SyncFixture.core()
        let model = SyncTrashModel(core: core, syncId: 5)
        await model.load()
        #expect(model.groups.count == 1)
        #expect(model.groups.first?.entries.count == 3)
        #expect(model.summary.entries == 3)
        #expect(model.summary.bytes == 6_200 + 2_900 + 2_650_030)

        let entry = try #require(model.groups.first?.entries.first { $0.originalPath.hasSuffix("Route 2024.md") })
        await model.restore(entry)
        #expect(model.problem == nil)
        #expect(model.notice?.contains("Route 2024.md") == true)
        #expect(model.summary.entries == 2)

        let blocked = try #require(model.groups.first?.entries.first { $0.originalPath.hasSuffix("Old pier.png") })
        await model.restore(blocked)
        #expect(model.problem?.error?.code == SyncCode.trashInTheWay)
        #expect(model.summary.entries == 2, "an entry that cannot go back stays in trash")

        await model.empty()
        #expect(model.isEmpty)
        #expect(model.notice?.contains("2") == true)
    }

    @Test("An item is left out of the sync it is in, and included again")
    func exclusions() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let inTravel = SyncEntry.memberships(locationId: 7, path: "Films", syncs: session)
        #expect(inTravel.map(\.sync.sync.id) == [5])
        #expect(inTravel.first?.pairId == 51)
        #expect(
            SyncEntry.memberships(locationId: 1, path: "Notes", syncs: session).map(\.sync.sync.id) == [1, 2, 3, 6])
        #expect(SyncEntry.memberships(locationId: 1, path: "", syncs: session).isEmpty, "a side is not inside itself")
        #expect(SyncEntry.canBeSynced(locationId: 2, syncs: session), "a remote folder can be kept on this device")
        #expect(!SyncEntry.canBeSynced(locationId: 1, syncs: session))

        SyncEntry.dontSync(locationId: 7, path: "Films/Crossing.mov", isFolder: false, syncs: session)
        let request = try #require(session.excluding)
        #expect(request.memberships.count == 1)
        let outcome = try await core.exclude(
            syncId: 5, pairId: request.memberships[0].pairId, path: request.memberships[0].path, isFolder: false,
            removeCopies: true)
        #expect(outcome.removed == 1)
        var listed = try await core.exclusions(syncId: 5)
        #expect(listed.map(\.path).sorted() == ["Films", "Films/Crossing.mov"])
        let added = try #require(outcome.exclusions.first)
        try await core.include(exclusionId: added.id)
        listed = try await core.exclusions(syncId: 5)
        #expect(listed.map(\.path) == ["Films"])
    }

    @Test("Keep on This Device opens New Sync with the folder and the mode already answered")
    func keepOnDevice() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let app = AppModel(core: core)
        await SyncEntry.start(.mirror, locationId: 2, path: "Films", syncs: session, app: app)
        #expect(session.problem == nil)
        // The sheet comes up over the folder the person is in.
        #expect(session.showsNewSync)
        let start = try #require(session.newSyncStart)
        #expect(start.mode == .mirror)
        #expect(start.name == "Films")
        let hubId = try #require(start.hub)
        let hub = try #require(session.location(hubId))
        #expect(hub.path == "files/Films")
        #expect(hub.connectionId == 1)
        // Asking again finds the same location, and does not make a second.
        await SyncEntry.start(.twoWay, locationId: 2, path: "Films", syncs: session, app: app)
        #expect(session.newSyncStart?.hub == hub.id)
    }
}

@Suite("New Sync and editing")
@MainActor
struct SyncFormTests {
    @Test("Only something chosen or typed keeps New Sync open, not what Ferry filled in")
    func choices() async {
        let core = SyncFixture.core()
        let model = SyncFormModel(core: core, start: NewSyncStart(hub: 1))
        #expect(!model.hasChoices, "the folder came from the screen that opened it")
        model.suggestName(from: "Notes")
        #expect(!model.hasChoices, "Ferry made the name")
        model.nameIsOwn = true
        model.name = "Mine"
        #expect(model.hasChoices)
        model.name = ""
        #expect(!model.hasChoices)
        await model.addTarget(4)
        #expect(model.hasChoices)
        await model.removeTarget(4)
        #expect(!model.hasChoices)
        model.setSkipped("Letters", true)
        #expect(model.hasChoices)
        model.setSkipped("Letters", false)
        model.runsOnOpen = false
        #expect(model.hasChoices, "an option was changed")
    }

    @Test("Two folders become a sync whose first run copies the files across and deletes nothing")
    func create() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let phone = try #require(session.location(1))
        let notes = try await SyncPlaces.location(for: "Notes", in: phone, role: .hub, core: core)
        await session.reloadPlaces()
        #expect(session.name(of: notes.id) == "\(DeviceFolderName.own) › Notes")

        let model = SyncFormModel(core: core)
        #expect(!model.canSave)
        model.suggestName(from: SyncPlaces.suggestedName(for: notes))
        await model.setHub(1)
        await model.addTarget(4)
        #expect(model.name == "Notes")
        #expect(model.overlap == nil)
        #expect(model.canSave)
        #expect(model.draft.triggers == [.manual, .onOpen, .onChange(delaySecs: 5)])
        #expect(model.draft.conflictRule == .keepBoth)
        #expect(model.draft.guardPercent == 25)
        #expect(model.draft.conditions == nil, "a new sync follows the default conditions")

        let made = try #require(await model.save())
        #expect(made.targets.first?.firstRun == true)
        #expect(made.lastRun == nil, "saving a sync copies nothing")
        await session.refresh()

        let plan = PlanPreviewModel(core: core, syncId: made.sync.id)
        await plan.load()
        #expect(plan.firstRun)
        let copies = try #require(plan.pairs.first?.summary.copyToTarget)
        #expect(copies > 0)
        #expect(plan.pairs.first?.summary.removesOnTarget == 0)
        #expect(plan.pairs.first?.summary.removesOnHub == 0)
        #expect(core.world.node(ItemPlace(locationId: 4, path: "Notes/Ideas.txt")) == nil)
        await plan.approve(through: session)
        guard case .ran(let run) = plan.ending else {
            Issue.record("the first run did not run")
            return
        }
        #expect(run.counts.filesToTarget == copies)
        #expect(core.world.node(ItemPlace(locationId: 4, path: "Notes/Ideas.txt")) != nil, "the files arrived")
    }

    @Test("A folder inside the other is refused before saving; a folder shared with another sync is only said")
    func overlap() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let phone = try #require(session.location(1))
        let notes = try await SyncPlaces.location(for: "Notes", in: phone, role: .hub, core: core)
        await session.reloadPlaces()

        let nested = SyncFormModel(core: core)
        await nested.setHub(1)
        await nested.addTarget(notes.id)
        #expect(nested.overlap?.error?.code == SyncCode.overlap)
        #expect(!nested.canSave)
        await nested.removeTarget(notes.id)
        await nested.addTarget(4)
        #expect(nested.overlap == nil)

        let warned = SyncFormModel(core: core)
        warned.name = "Notes to archive"
        await warned.setHub(notes.id)
        await warned.addTarget(4)
        #expect(warned.overlap == nil)
        #expect(
            Set(warned.warnings.map(\.syncId)).isSuperset(of: [1, 2, 3]), "nested with the syncs that use On My iPhone")
        #expect(warned.canSave, "a warning does not stop a sync being saved")
    }

    @Test("Choosing a folder as one side takes it away from the other")
    func sides() async {
        let core = SyncFixture.core()
        let model = SyncFormModel(core: core)
        await model.addTarget(2)
        await model.addTarget(2)
        await model.addTarget(4)
        #expect(model.targets == [2, 4])
        await model.setHub(2)
        #expect(model.targets == [4])
        await model.addTarget(2)
        #expect(model.targets == [4], "the first folder cannot also be where it goes")
    }

    @Test("Editing keeps what the form does not show, and changes what it does")
    func edit() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        // A schedule set from the command line.
        let settings = try SyncFixture.sync(session, 1).sync.settings.with(
            triggers: [.manual, .onOpen, .daily(hour: 2, minute: 0)],
            conditions: SyncConditions(
                wifiOnly: true, wifiNames: ["Home"], charging: true, tailscale: false, notLowPower: false))
        _ = try await core.updateSync(id: 1, draft: settings)
        await session.refresh()

        let model = SyncFormModel(core: core, editing: try SyncFixture.sync(session, 1))
        #expect(!model.hasUnrunTriggers, "the form shows a schedule now, so it keeps none aside")
        #expect(model.schedule == .daily(hour: 2, minute: 0))
        #expect(model.ownConditions)
        model.runsOnOpen = false
        model.mode = .mirror
        model.guardPercent = 10
        model.name = "  Notes, mirrored  "
        let saved = try #require(await model.save())
        #expect(saved.sync.settings.name == "Notes, mirrored")
        #expect(saved.sync.settings.triggers == [.manual, .daily(hour: 2, minute: 0)])
        #expect(saved.sync.settings.conditions?.wifiNames == ["Home"])
        #expect(saved.sync.settings.mode == .mirror)
        #expect(saved.sync.settings.guardPercent == 10)
        #expect(saved.sync.needsPreview, "a changed mode makes the next run show its plan")
        #expect(saved.targets.map(\.locationId) == [5], "its places are not touched by an edit")
    }

    @Test("A private folder for a sync is made in the app's support folder, once")
    func privateFolder() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let first = try await SyncPlaces.privateLocation(named: "Papers", among: session.locations, core: core)
        #expect(first.path.hasSuffix("/Private/Papers"))
        #expect(first.kind == .device)
        await session.reloadPlaces()
        let second = try await SyncPlaces.privateLocation(named: "Papers", among: session.locations, core: core)
        #expect(second.id == first.id)
    }
}

@Suite("One run, and the history")
@MainActor
struct RunDetailTests {
    @Test("A run lists what it did file by file, and its failures by state")
    func items() async throws {
        let core = SyncFixture.core()
        let model = RunDetailModel(core: core, runId: 501)
        await model.load()
        #expect(model.run?.result == .doneWithIssues)
        #expect(model.items.count == 6)
        model.filter = .failed
        await SyncFixture.eventually("only the failures") { model.items.count == 1 }
        #expect(model.items.first?.errorCode == "store.unreachable")
        // The words of a failure the app has none for are the core's own.
        let failed = try #require(model.items.first)
        let words = try #require(errorWords(code: "store.unreachable"))
        #expect(failed.errorMessage == words)
        #expect(SyncReason.failure(code: failed.errorCode, message: failed.errorMessage) == words)
        model.filter = .skipped
        await SyncFixture.eventually("only the skipped") { model.items.first?.state == .skipped }
        #expect(model.items.count == 1)
    }

    @Test("A history line says what a run did in plain words")
    func lines() async throws {
        let core = SyncFixture.core()
        let names = SideNames(hub: "iPhone", target: "Nextcloud")
        let runs = try await core.syncRuns(syncId: 1, after: nil, limit: 10).runs
        #expect(runs.map(\.id) == [101, 99, 98], "newest first")
        #expect(runs[0].line(names) == "3 to Nextcloud, 1 to iPhone, 9 s")
        #expect(runs[2].line(names) == "Nothing to do, 4 s")
        let waiting = try await core.syncRun(id: 301)
        #expect(waiting.line(names) == "Waiting for a vault to be unlocked")
        let held = try await core.syncRun(id: 401)
        #expect(held.line(names) == "Needs approval; nothing changed")
        let paged = try await core.syncRuns(syncId: 1, after: nil, limit: 2)
        #expect(paged.runs.count == 2)
        #expect(try await core.syncRuns(syncId: 1, after: paged.next, limit: 2).runs.map(\.id) == [98])
    }
}

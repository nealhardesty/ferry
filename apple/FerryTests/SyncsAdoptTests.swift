import FerryCore
import Foundation
import Testing

@testable import Ferry

/// The sync screens over the calls the core added for them: a folder as a
/// side, runs nobody here started, what a stopped run recorded, the next
/// run, a run target by target, and the core's own words for a failure.
/// All against the stand-in core; `SyncsLiveTests` has the same over the
/// real one.
@Suite("A folder as a side of a sync")
@MainActor
struct SyncFolderSideTests {
    @Test("A folder inside a place becomes a hidden location, once, named by the place and the path")
    func hidden() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let phone = try #require(session.location(1))
        let before = session.places.map(\.id)

        let notes = try await SyncPlaces.location(for: "Notes", in: phone, role: .hub, core: core)
        #expect(notes.hidden)
        #expect(notes.parentLocationId == 1)
        #expect(notes.parentPath == "Notes")
        #expect(notes.kind == phone.kind)
        await session.reloadPlaces()

        // It is no place: no picker offers it. Names still find it.
        #expect(session.places.map(\.id) == before)
        #expect(session.locations.contains { $0.id == notes.id })
        #expect(session.name(of: notes.id) == "\(DeviceFolderName.own) › Notes")
        #expect(session.name(of: notes.id) != notes.name, "never the hidden location's own name")
        #expect(session.place(of: notes.id)?.id == 1)
        #expect(SyncPlaces.suggestedName(for: notes) == "Notes")
        #expect(SyncPlaces.suggestedName(for: phone) == DeviceFolderName.own)

        // Asked again, the same one. The top of a place is the place.
        let again = try await SyncPlaces.location(for: "Notes", in: phone, role: .target, core: core)
        #expect(again.id == notes.id)
        #expect(try await SyncPlaces.location(for: "", in: phone, role: .hub, core: core).id == 1)
        // A folder of a folder is a folder of the place both are in.
        let deeper = try await core.addSyncFolder(locationId: notes.id, path: "Drafts", createFolder: true)
        #expect(deeper.parentLocationId == 1)
        #expect(deeper.parentPath == "Notes/Drafts")
    }

    @Test("What to sync must be there; where to is made when it is not")
    func created() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let phone = try #require(session.location(1))
        await #expect(throws: FerryError.self) {
            _ = try await SyncPlaces.location(for: "No such folder", in: phone, role: .hub, core: core)
        }
        #expect(core.world.node(ItemPlace(locationId: 1, path: "No such folder")) == nil)
        let made = try await SyncPlaces.location(for: "Backups/Phone", in: phone, role: .target, core: core)
        #expect(made.parentPath == "Backups/Phone")
        #expect(core.world.node(ItemPlace(locationId: 1, path: "Backups/Phone"))?.kind == .folder)
    }

    @Test("A sync from a folder carries that folder's files and no others, and is named by it everywhere")
    func synced() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let phone = try #require(session.location(1))
        let archive = try #require(session.location(4))
        let notes = try await SyncPlaces.location(for: "Notes", in: phone, role: .hub, core: core)
        let into = try await SyncPlaces.location(for: "From the phone", in: archive, role: .target, core: core)
        await session.reloadPlaces()

        let form = SyncFormModel(core: core)
        form.suggestName(from: SyncPlaces.suggestedName(for: notes))
        await form.setHub(notes.id)
        await form.addTarget(into.id)
        #expect(form.name == "Notes")
        #expect(form.overlap == nil)
        let made = try #require(await form.save())
        await session.refresh()

        let sync = try #require(session.sync(made.sync.id))
        let names = session.names(sync)
        #expect(names.hub == "\(DeviceFolderName.own) › Notes")
        #expect(names.target == archive.name + " › From the phone")
        #expect(SyncSidesLine.spoken(.twoWay, names).contains("\(DeviceFolderName.own) › Notes"))

        let plan = PlanPreviewModel(core: core, syncId: made.sync.id)
        await plan.load()
        #expect(plan.firstRun)
        #expect(!plan.items.isEmpty)
        #expect(plan.items.allSatisfy { !$0.path.hasPrefix("Notes/") }, "paths are inside the folder")
        await plan.approve(through: session)
        guard case .ran(let run) = plan.ending else {
            Issue.record("the first run did not run: \(String(describing: plan.ending))")
            return
        }
        #expect(run.counts.filesToTarget > 0)
        #expect(core.world.node(ItemPlace(locationId: 4, path: "From the phone/Ideas.txt")) != nil)
        #expect(core.world.node(ItemPlace(locationId: 4, path: "Notes/Ideas.txt")) == nil)
        #expect(core.world.node(ItemPlace(locationId: 4, path: "Ideas.txt")) == nil)

        // Don't Sync This, on a file browsed through the place, finds the
        // sync whose side is a folder above it, with the path inside it.
        let found = SyncEntry.memberships(locationId: 1, path: "Notes/Ideas.txt", syncs: session)
        let membership = try #require(found.first { $0.id == made.sync.id })
        #expect(membership.path == "Ideas.txt")
        #expect(membership.pairId == nil, "the folder is what the sync starts from")
        #expect(
            !SyncEntry.memberships(locationId: 1, path: "Photos", syncs: session).contains { $0.id == made.sync.id })
        #expect(!SyncEntry.memberships(locationId: 1, path: "Notes", syncs: session).contains { $0.id == made.sync.id })
    }

    @Test("A path in a place is found inside a side, or not")
    func paths() {
        let place = PreviewData.location(id: 1, name: "NAS", kind: .remote, path: "files")
        let side = LocationRecord(
            id: 9, name: "NAS/Photos/2026", kind: .remote, connectionId: nil, path: "files/Photos/2026", vaultId: nil,
            hasBookmark: false, abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0, hidden: true,
            parentLocationId: 1, parentPath: "/Photos/2026/")
        #expect(SyncPlaces.folder(of: side) == "Photos/2026")
        #expect(SyncPlaces.folder(of: place).isEmpty)
        #expect(SyncPlaces.label(side, among: [place, side]) == "NAS › Photos/2026")
        #expect(SyncPlaces.label(place, among: [place, side]) == "NAS")
        #expect(SyncPlaces.label(side, among: [side]) == "A removed location › Photos/2026")
        #expect(SyncPlaces.path("Photos/2026/a.jpg", in: 1, insideSide: side) == "a.jpg")
        #expect(SyncPlaces.path("Photos/2026", in: 1, insideSide: side)?.isEmpty == true)
        #expect(SyncPlaces.path("Photos/2026 old/a.jpg", in: 1, insideSide: side) == nil)
        #expect(SyncPlaces.path("Photos/2026/a.jpg", in: 2, insideSide: side) == nil)
        #expect(SyncPlaces.path("Photos/a.jpg", in: 1, insideSide: place) == "Photos/a.jpg")
    }
}

@Suite("Runs the screens did not start, and what a stopped run recorded")
@MainActor
struct SyncRunAdoptionTests {
    @Test("A run started elsewhere shows as running and can be cancelled from the list")
    func adopted() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        #expect(!session.canCancel(1))
        core.syncWorld.pace = .milliseconds(40)

        // Not through the session: as a schedule, or another screen, would.
        let handle = try await core.startSync(id: 1, trigger: .scheduled)
        #expect(handle.syncId() == 1)
        #expect(await core.runningSyncs().map { $0.syncId() } == [1])
        await SyncFixture.eventually("the run is taken up") { session.canCancel(1) }
        #expect(session.status(of: try SyncFixture.sync(session, 1)) == .syncing)

        session.cancel(1)
        let outcome = try await handle.wait()
        #expect(outcome.run.wasCancelled)
        await SyncFixture.eventually("the run is over") { !session.canCancel(1) && session.live[1] == nil }
        #expect(session.status(of: try SyncFixture.sync(session, 1)) == .cancelled)
        #expect(await core.runningSyncs().isEmpty, "a handle leaves the list when its run ends")
    }

    @Test("A run that was under way before anyone listened is taken up when the list is read")
    func alreadyRunning() async throws {
        let core = SyncFixture.core()
        core.syncWorld.pace = .milliseconds(40)
        let handle = try await core.startSync(id: 1, trigger: .manual)
        // The session starts after the run did, and missed its start.
        let session = SyncsSession(core: core)
        await session.refresh()
        #expect(session.canCancel(1))
        #expect(session.live[1]?.runId == handle.runId())
        session.cancel(1)
        #expect(try await handle.wait().run.wasCancelled)
    }

    @Test("What is due when the app opens names its sync, and can be cancelled")
    func due() async throws {
        let core = SyncFixture.core()
        core.syncWorld.pace = .milliseconds(40)
        // Starting the session calls `runDue`, which plays the sample run.
        let session = await SyncFixture.session(core)
        await SyncFixture.eventually("the due run can be cancelled") { session.canCancel(2) }
        #expect(!session.canCancel(1), "only the sync that runs")
        session.cancel(2)
        await SyncFixture.eventually("the run is over") { !session.canCancel(2) }
        #expect(try SyncFixture.sync(session, 2).lastRun?.wasCancelled == true)
    }

    @Test("The guards a stopped run recorded are read without starting a run, and approving starts only one")
    func pending() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        #expect(try await core.pendingApprovalDetail(syncId: 1) == nil, "nothing waits on a healthy sync")

        let waiting = try #require(try await core.pendingApprovalDetail(syncId: 4))
        #expect(waiting.run.id == 401)
        #expect(waiting.pairs.map(\.pairId) == [41])
        let stop = try #require(waiting.guards.first)
        #expect(stop.pairId == 41)
        #expect(stop.locationId == 2)
        #expect(stop.guard.code == "too_many_deletes")
        #expect(stop.guard.removes == 38 && stop.guard.files == 52)

        let before = try await core.syncRuns(syncId: 4, after: nil, limit: 50).runs.count
        let model = PlanPreviewModel(core: core, syncId: 4)
        await model.load()
        #expect(model.pending?.run.id == 401)
        #expect(model.stops == waiting.guards, "the screen shows what that run recorded")
        #expect(
            try await core.syncRuns(syncId: 4, after: nil, limit: 50).runs.count == before, "looking starts nothing")

        await model.approve(through: session)
        guard case .ran(let run) = model.ending else {
            Issue.record("the approved run did not run: \(String(describing: model.ending))")
            return
        }
        #expect(run.counts.trashed == 38)
        let runs = try await core.syncRuns(syncId: 4, after: nil, limit: 50).runs
        #expect(runs.count == before + 1, "approving is one run, not a fresh one and then another")
        #expect(model.pending == nil)
        #expect(try await core.pendingApprovalDetail(syncId: 4) == nil)
    }

    @Test("A first run that stopped is approved as that run; with none waiting the plan's own guards show")
    func firstRun() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let fresh = PlanPreviewModel(core: core, syncId: 6)
        await fresh.load()
        #expect(fresh.pending == nil)
        #expect(fresh.stops.map(\.guard.code) == ["first_run"], "from the plan worked out now")
        #expect(fresh.stops.first?.locationId == 1)

        let stopped = try #require(await session.run(6))
        #expect(stopped.needsApproval)
        let waiting = try #require(try await core.pendingApprovalDetail(syncId: 6))
        #expect(waiting.run.id == stopped.run.id)
        #expect(waiting.guards.map(\.guard.code) == ["first_run"])
        await fresh.load()
        #expect(fresh.pending?.run.id == stopped.run.id)
    }

    @Test("A run approved elsewhere meanwhile is not an error: the plan is read again")
    func approvedElsewhere() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let model = PlanPreviewModel(core: core, syncId: 4)
        await model.load()
        // Another screen approves the same run first.
        _ = try await session.approve(runId: 401, syncId: 4)
        await model.approve(through: session)
        #expect(model.problem == nil)
        #expect(model.pending == nil)
        #expect(model.isEmpty)
    }
}

@Suite("The next run, a run place by place, and the core's words")
@MainActor
struct SyncRunWordsTests {
    @Test("The next run is a time ahead, 'due' when owed, and nothing when nobody can know")
    func nextRunWords() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "UTC"))
        let now = try #require(calendar.date(from: DateComponents(year: 2026, month: 12, day: 23, hour: 10)))
        func ms(_ date: Date) -> Int64 { Int64(date.timeIntervalSince1970 * 1000) }

        #expect(SyncFormat.nextRun(nil, now: now, calendar: calendar) == nil)
        #expect(SyncFormat.nextRun(ms(now) - 60_000, now: now, calendar: calendar) == "Next run is due")
        #expect(SyncFormat.nextRun(ms(now), now: now, calendar: calendar) == "Next run is due")

        let later = now.addingTimeInterval(4 * 3600)
        let time = later.formatted(date: .omitted, time: .shortened)
        #expect(SyncFormat.nextRun(ms(later), now: now, calendar: calendar) == "Next run at \(time)")

        let tomorrow = now.addingTimeInterval(20 * 3600)
        let words = try #require(SyncFormat.nextRun(ms(tomorrow), now: now, calendar: calendar))
        #expect(words.hasPrefix("Next run "))
        #expect(words.hasSuffix("at \(tomorrow.formatted(date: .omitted, time: .shortened))"))
        #expect(words != "Next run at \(tomorrow.formatted(date: .omitted, time: .shortened))", "the day is said")
    }

    @Test("A sync with a schedule says when it next runs; switched off, or without one, it says nothing")
    func nextRun() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        #expect(session.nextRun(of: try SyncFixture.sync(session, 1)) == nil, "no schedule")

        let settings = try SyncFixture.sync(session, 1).sync.settings.with(
            triggers: [.manual, .daily(hour: 2, minute: 0)])
        _ = try await core.updateSync(id: 1, draft: settings)
        await session.refresh()
        let next = try #require(session.nextRun(of: try SyncFixture.sync(session, 1)))
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        #expect(next > now && next <= now + 86_400_000 + 3_600_000)
        #expect(Calendar.current.component(.hour, from: SyncFormat.date(next)) == 2)
        #expect(SyncFormat.nextRun(next)?.hasPrefix("Next run ") == true)

        await session.setEnabled(1, false)
        #expect(session.nextRun(of: try SyncFixture.sync(session, 1)) == nil, "switched off")
    }

    @Test("A run of a sync with several places says how it went in each")
    func pairs() async throws {
        let core = SyncFixture.core()
        let session = await SyncFixture.session(core)
        let model = RunDetailModel(core: core, runId: 201)
        await model.load()
        #expect(model.pairs.map(\.pairId) == [21, 22])
        let took = try #require(model.pairs.first)
        let waited = try #require(model.pairs.last)
        #expect(RunPairRow.result(took) == "Done")
        #expect(RunPairRow.numbers(took) == "47 done")
        #expect(RunPairRow.result(waited) == "Waiting for the server to answer", "waiting is never failed")
        #expect(RunPairRow.numbers(waited) == nil)

        // A run made now records its places too.
        let outcome = try #require(await session.run(1))
        let recorded = try await core.syncRunPairs(runId: outcome.run.id)
        #expect(recorded.map(\.pairId) == [11])
        #expect(recorded.first?.result == .done)
        #expect(recorded.first?.done == 2)
        // A run that stopped to ask says what it planned, not what it did.
        let stopped = try #require(try await core.syncRunPairs(runId: 401).first)
        #expect(RunPairRow.result(stopped) == "Needs approval")
        #expect(RunPairRow.numbers(stopped) == "41 changes")
        await #expect(throws: FerryError.self) { _ = try await core.syncRunPairs(runId: 999_999) }
    }

    @Test("A failure's words are the app's for a sync's own codes, and the core's for every other")
    func failureWords() throws {
        #expect(SyncReason.failure(code: "cancelled") == "The run was stopped before this file")
        #expect(
            SyncReason.failure(code: "name_not_allowed", message: "anything")
                == "The other folder cannot hold a file with this name")
        // The message the core recorded with the item comes first.
        #expect(SyncReason.failure(code: "store.unreachable", message: "the core's sentence") == "the core's sentence")
        // Without one, the core's table.
        let table = try #require(errorWords(code: "store.tls.untrusted"))
        #expect(!table.isEmpty)
        #expect(SyncReason.failure(code: "store.tls.untrusted") == table)
        #expect(SyncReason.failure(code: "store.tls.untrusted", message: "") == table)
        // A code nobody has words for gets a plain sentence, not a guess.
        #expect(errorWords(code: "ferry.test.no-such-code") == nil)
        #expect(SyncReason.failure(code: "ferry.test.no-such-code") == "This file could not be copied")
        #expect(SyncReason.failure(code: nil) == "No reason was recorded")
        #expect(SyncReason.failure(code: nil, message: "said anyway") == "said anyway")
    }
}

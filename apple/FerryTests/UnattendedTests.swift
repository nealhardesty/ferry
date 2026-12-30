import FerryCore
import Foundation
import Synchronization
import Testing

@testable import Ferry

/// What the unattended tests share: the stand-in core, a wake's parts over
/// it, and the recorders that stand where the system would.
@MainActor
struct WakeRig {
    let core: PreviewCore
    let tasks = RecordingTaskScheduler()
    let centre: RecordingNotificationCentre
    let log = BackgroundRunLog(file: nil)
    let parts: WakeSession.Parts

    init(permission: NotificationPermission = .allowed) {
        let core = SyncFixture.core()
        self.core = core
        centre = RecordingNotificationCentre(permission: permission)
        parts = WakeSession.Parts(
            core: core, scheduler: BackgroundScheduler(system: tasks),
            notifier: Notifier(centre: centre, core: core, problems: ToldProblems(kept: false)), log: log)
    }

    static func notice(
        _ kind: NoticeKind, id: Int64 = 1, sync: Int64 = 1, name: String? = "Notes", detail: String? = nil,
        count: UInt64 = 0, connection: Int64? = nil, vault: Int64? = nil
    ) -> NoticeRecord {
        NoticeRecord(
            id: id, kind: kind, identifier: "\(kind).sync:\(sync)", syncId: sync, syncName: name, runId: 9,
            connectionId: connection, vaultId: vault, detail: detail, count: count, raisedMs: PreviewSyncs.now)
    }
}

@Suite("Asking iOS for the next wake")
struct BackgroundSchedulerTests {
    let now = Date(timeIntervalSince1970: 1_800_000_000)
    func ms(_ date: Date) -> Int64 { Int64(date.timeIntervalSince1970 * 1000) }

    @Test("Nothing scheduled and nothing owed: nothing is asked for")
    func nothing() {
        let asks = BackgroundScheduler.asks(
            for: WakeWish(nextWakeMs: nil, wantsPower: true, wantsNetwork: true), now: now)
        #expect(asks.isEmpty)
    }

    @Test("A time ahead: both tasks, not before it; only the processing task carries conditions")
    func ahead() throws {
        let at = now.addingTimeInterval(3600)
        let asks = BackgroundScheduler.asks(
            for: WakeWish(nextWakeMs: ms(at), wantsPower: true, wantsNetwork: true), now: now)
        #expect(asks.map(\.kind) == [.refresh, .processing])
        #expect(asks.allSatisfy { $0.earliest == at })
        let refresh = try #require(asks.first)
        #expect(!refresh.requiresPower && !refresh.requiresNetwork)
        let processing = try #require(asks.last)
        #expect(processing.requiresPower && processing.requiresNetwork)
        #expect(refresh.identifier == "com.roadwaffle.ferry.refresh")
        #expect(processing.identifier == "com.roadwaffle.ferry.sync")
    }

    @Test("A time that has come means as soon as iOS allows: no date, and never one in the past")
    func past() {
        let asks = BackgroundScheduler.asks(
            for: WakeWish(nextWakeMs: ms(now) - 60_000, wantsPower: false, wantsNetwork: true), now: now)
        #expect(asks.count == 2)
        #expect(asks.allSatisfy { $0.earliest == nil })
        #expect(asks.allSatisfy { !$0.requiresPower })
    }

    @Test("Scheduling replaces what was asked, and withdraws both when nothing is wanted")
    func replaces() async {
        let system = RecordingTaskScheduler()
        let scheduler = BackgroundScheduler(system: system)
        let first = await scheduler.schedule(
            WakeWish(nextWakeMs: ms(now) + 1000, wantsPower: false, wantsNetwork: true), now: now)
        #expect(first.count == 2 && first.allSatisfy { $0.error == nil })
        _ = await scheduler.schedule(
            WakeWish(nextWakeMs: ms(now) + 5000, wantsPower: true, wantsNetwork: true), now: now)
        #expect(system.asks.count == 2, "a request replaces the one of the same kind")
        #expect(system.asks.last?.requiresPower == true)
        let none = await scheduler.schedule(WakeWish(nextWakeMs: nil, wantsPower: false, wantsNetwork: false), now: now)
        #expect(none.isEmpty)
        #expect(system.asks.isEmpty, "both requests are withdrawn")
    }

    @Test("A request iOS refuses is recorded with why, and the other is still made")
    func refused() async {
        let system = RecordingTaskScheduler()
        system.refuse(with: NSError(domain: "test", code: 7))
        let asked = await BackgroundScheduler(system: system).schedule(
            WakeWish(nextWakeMs: ms(now) + 1000, wantsPower: false, wantsNetwork: true), now: now)
        #expect(asked.count == 2)
        #expect(asked.allSatisfy { $0.error == "test 7" })
    }

    @Test("The continued task of a sync is named for it, under the declared pattern")
    func continued() {
        #expect(BackgroundTaskID.continued(syncId: 12) == "com.roadwaffle.ferry.sync.now.12")
        #expect(BackgroundTaskID.continuedWildcard == "com.roadwaffle.ferry.sync.now.*")
    }
}

@Suite("One wake, from start to finish")
@MainActor
struct WakeSessionTests {
    @Test("A wake reports the device, runs what is due, asks for the next wake and writes one entry")
    func runs() async throws {
        let rig = WakeRig()
        rig.core.background.change {
            $0.due = [1]
            $0.nextWakeMs = PreviewSyncs.now + 3_600_000
            $0.wantsPower = true
        }
        let entry = await WakeSession(source: .processing, parts: rig.parts).run()
        #expect(entry.failure == nil)
        #expect(entry.ran.map(\.syncId) == [1])
        #expect(entry.ran.first?.name == "Notes")
        #expect(entry.device?.network == "wifi")
        #expect(entry.allowedSecs == nil, "iOS names no figure for a processing task")
        #expect(rig.core.background.read { $0.environmentReports } == 1, "the device's state is told first")
        let request = try #require(rig.core.background.read { $0.requests.first })
        #expect(request.wake == .backgroundProcessing && request.inBackground && request.syncId == nil)
        #expect(request.deadlineMs == nil)
        #expect(entry.asked.map(\.identifier) == ["com.roadwaffle.ferry.refresh", "com.roadwaffle.ferry.sync"])
        #expect(rig.tasks.asks.last?.requiresPower == true)
        #expect(rig.log.entries() == [entry])
        #expect(rig.core.background.read { $0.logLines }.contains { $0.contains("app.wake") })
    }

    @Test("A refresh wake tells the core its deadline: 25 of the 30 seconds")
    func deadline() async throws {
        let rig = WakeRig()
        let entry = await WakeSession(source: .refresh, parts: rig.parts).run()
        let request = try #require(rig.core.background.read { $0.requests.first })
        #expect(request.wake == .backgroundRefresh)
        #expect(request.deadlineMs == entry.startedMs + 25_000)
        #expect(entry.allowedSecs == 25)
        #expect(entry.wasIdle)
    }

    @Test("Expired before the runs began: nothing starts, the sync is left out of time, and it is still asked again")
    func expiredEarly() async {
        let rig = WakeRig()
        rig.core.background.change {
            $0.due = [1]
            $0.nextWakeMs = PreviewSyncs.now
        }
        let session = WakeSession(source: .processing, parts: rig.parts)
        session.expire()
        let entry = await session.run()
        #expect(entry.expired && entry.cutOff)
        #expect(entry.ran.isEmpty)
        #expect(entry.waiting.map(\.reason) == ["out_of_time"])
        #expect(entry.asked.count == 2, "the next wake is always asked for")
        #expect(rig.core.background.read { $0.handOverCalls } == [1], "its new files are offered to the system")
    }

    @Test("A wake the core cannot run says why in its entry, and is in the history all the same")
    func fault() async {
        let rig = WakeRig()
        rig.core.background.change { $0.fault = PreviewSyncs.error(.internal, "db.locked") }
        let entry = await WakeSession(source: .refresh, parts: rig.parts).run()
        #expect(entry.failure == "db.locked")
        #expect(entry.ran.isEmpty && entry.notices == 0)
        #expect(rig.log.entries().count == 1)
    }

    @Test("One sync from Shortcuts is an automation run of that sync; from a notification it is a run by hand")
    func oneSync() async throws {
        let rig = WakeRig()
        _ = await WakeSession(source: .shortcut, syncId: 1, parts: rig.parts).run()
        _ = await WakeSession(source: .notification, syncId: 1, parts: rig.parts).run()
        let requests = rig.core.background.read { $0.requests }
        #expect(requests.map(\.syncId) == [1, 1])
        #expect(requests.map(\.wake) == [.automation, .timer])
        #expect(requests[0].deadlineMs == nil, "a Shortcuts action is told when its time is up, not before")
        #expect(requests[1].deadlineMs != nil, "a notification's button has half a minute")
    }

    @Test("A wake posts the core's notices, once")
    func notices() async {
        let rig = WakeRig()
        rig.core.background.change { $0.notices = [WakeRig.notice(.runFailed, detail: "store.unreachable")] }
        let first = await WakeSession(source: .refresh, parts: rig.parts).run()
        let second = await WakeSession(source: .refresh, parts: rig.parts).run()
        #expect(first.notices == 1 && second.notices == 0)
        #expect(rig.centre.delivered.map(\.category) == [.runFailed])
    }

    @Test("A wake files the shared items that say where they go, unless its time ran out")
    func files() async {
        let rig = WakeRig()
        var parts = rig.parts
        parts.fileShares = { 3 }
        #expect(await WakeSession(source: .processing, parts: parts).run().filed == 3)
        let late = WakeSession(source: .processing, parts: parts)
        late.expire()
        #expect(await late.run().filed == 0)
    }

    @Test("The history keeps the newest entries, in order, and survives being read from its file")
    func history() throws {
        let file = FileManager.default.temporaryDirectory.appending(path: "wakes-\(UUID().uuidString).json")
        defer { try? FileManager.default.removeItem(at: file) }
        let log = BackgroundRunLog(file: file)
        for index in 0..<(BackgroundRunLog.limit + 5) {
            log.append(WakeEntry(source: .refresh, startedMs: Int64(index), endedMs: Int64(index) + 1))
        }
        let again = BackgroundRunLog(file: file).entries()
        #expect(again.count == BackgroundRunLog.limit)
        #expect(again.first?.startedMs == 5 && again.last?.startedMs == Int64(BackgroundRunLog.limit + 4))
        log.clear()
        #expect(BackgroundRunLog(file: file).entries().isEmpty)
    }
}

@Suite("Notifications: only what the core has to say, in Ferry's words")
@MainActor
struct NotifierTests {
    @Test("Each kind of notice has its category, its one button and no file name")
    func words() {
        let cases: [(NoticeKind, NoticeCategory, NoticeAction?)] = [
            (.overdue, .overdue, .runNow), (.needsApproval, .needsApproval, .review), (.conflict, .conflict, .review),
            (.runFailed, .runFailed, .open), (.needsSignIn, .needsSignIn, .open),
            (.lockedVault, .lockedVault, .unlock), (.runFinished, .runFinished, nil),
        ]
        for (kind, category, action) in cases {
            let notice = NoticeWords.notice(
                for: WakeRig.notice(kind, detail: kind == .needsApproval ? "first_run,mass_change" : nil, count: 3))
            #expect(notice.category == category)
            #expect(notice.category.action == action)
            #expect(notice.title.contains("Notes") || notice.body.contains("Notes"), "\(kind) names its sync")
            #expect(!notice.title.isEmpty && !notice.body.isEmpty)
            #expect(notice.userInfo["sync"] == "1")
        }
        #expect(NoticeAction.runNow.opensApp == false, "Sync Now runs behind the lock screen")
        #expect(NoticeAction.unlock.opensApp, "a vault is unlocked inside Ferry")
    }

    @Test("Overdue says what the sync waits for when that is known, and blames nothing when it is not")
    func overdueWords() {
        let waiting = NoticeWords.overdue(name: "Notes", waitingFor: "not_charging")
        #expect(waiting.body.localizedCaseInsensitiveContains("power"))
        let unknown = NoticeWords.overdue(name: "Notes", waitingFor: nil)
        #expect(unknown.body.contains("iOS"))
        #expect(waiting.title == unknown.title)
    }

    @Test("Without permission notices are still taken, and nothing is posted")
    func noPermission() async {
        let rig = WakeRig(permission: .denied)
        rig.core.background.change { $0.notices = [WakeRig.notice(.conflict, count: 2)] }
        #expect(await rig.parts.notifier.drain() == 0)
        #expect(await rig.core.noticesWaiting() == 0, "taken, so that it is not a stale burst later")
        #expect(rig.centre.delivered.isEmpty)
    }

    @Test("Files left undone by a run nobody watched are told once, and again only after a good run")
    func problems() async throws {
        let rig = WakeRig()
        let notifier = rig.parts.notifier
        let failing = PreviewSyncs.counts(failed: 2)
        func run(_ id: Int64, _ trigger: RunTrigger, _ counts: RunCounts) {
            rig.core.addRun(
                RunRecord(
                    id: id, syncId: 1, trigger: trigger, startedMs: 1, endedMs: 2, result: .doneWithIssues,
                    detail: nil, errorCode: nil, counts: counts, itemsPruned: false))
        }
        run(9001, .manual, failing)
        await notifier.finished(syncId: 1, runId: 9001, result: .doneWithIssues)
        #expect(rig.centre.delivered.isEmpty, "somebody was looking at that one")
        run(9002, .scheduled, PreviewSyncs.counts(conflicts: 1))
        await notifier.finished(syncId: 1, runId: 9002, result: .doneWithIssues)
        #expect(rig.centre.delivered.isEmpty, "no file was left undone; a conflict has a notice of its own")

        run(9003, .scheduled, failing)
        await notifier.finished(syncId: 1, runId: 9003, result: .doneWithIssues)
        let notice = try #require(rig.centre.delivered.first)
        #expect(notice.title == "“Notes” finished with problems")
        #expect(notice.body == "2 files could not be synced. The rest is done.")
        #expect(
            NoticeResponse.response(action: nil, userInfo: notice.userInfo) == .go(.sync(1)), "a tap opens the sync")

        await rig.centre.removeDelivered([notice.identifier])
        await notifier.finished(syncId: 1, runId: 9003, result: .doneWithIssues)
        await notifier.finished(syncId: 1, runId: 9003, result: .failed)
        await notifier.finished(syncId: 1, runId: 9003, result: .doneWithIssues)
        #expect(rig.centre.delivered.isEmpty, "said again before a run went well")

        await notifier.finished(syncId: 1, runId: 9004, result: .done)
        await notifier.finished(syncId: 1, runId: 9003, result: .doneWithIssues)
        #expect(rig.centre.delivered.count == 1)
        await notifier.finished(syncId: 1, runId: 9004, result: .done)
        #expect(rig.centre.delivered.isEmpty, "a good run takes it away")
    }

    @Test("Problems are not told without permission, nor when failed syncs are switched off")
    func problemsUnwanted() async throws {
        let denied = WakeRig(permission: .denied)
        let quiet = WakeRig()
        try await quiet.core.setSetting(key: Notifier.failedSetting, json: "false")
        for rig in [denied, quiet] {
            rig.core.addRun(
                RunRecord(
                    id: 9003, syncId: 1, trigger: .scheduled, startedMs: 1, endedMs: 2, result: .doneWithIssues,
                    detail: nil, errorCode: nil, counts: PreviewSyncs.counts(failed: 2), itemsPruned: false))
            await rig.parts.notifier.finished(syncId: 1, runId: 9003, result: .doneWithIssues)
            #expect(rig.centre.delivered.isEmpty)
        }
    }

    @Test(
        "The overdue notice is set for the moment a run becomes overdue, replaced when that moves, withdrawn when it goes"
    )
    func overdueAhead() async throws {
        let rig = WakeRig()
        let notifier = rig.parts.notifier
        let soon = Int64(Date().timeIntervalSince1970 * 1000) + 3_600_000
        let base = try await rig.core.syncStanding(id: 1)
        let scheduled = base.with(state: .scheduled, overdueAtMs: soon, overdueNotice: "overdue.sync:1:owed:1")
        await notifier.refresh(standings: [scheduled], names: [1: "Notes"])
        let pending = rig.centre.pending
        #expect(pending.count == 1)
        #expect(pending.first?.category == .overdue)
        #expect(pending.first?.identifier.hasPrefix("overdue.") == true)
        #expect(pending.first?.fireAt == Date(timeIntervalSince1970: Double(soon) / 1000))

        await notifier.refresh(standings: [scheduled.with(overdueAtMs: soon + 60_000)], names: [1: "Notes"])
        #expect(rig.centre.pending.count == 1, "replaced, not added to")

        await notifier.refresh(standings: [scheduled.with(state: .off, overdueAtMs: .some(nil))], names: [1: "Notes"])
        #expect(rig.centre.pending.isEmpty, "a sync switched off is owed nothing")
    }

    @Test("With overdue notices switched off none is set")
    func overdueOff() async throws {
        let rig = WakeRig()
        try await rig.core.setSetting(key: "sync.notify_overdue", json: "false")
        let soon = Int64(Date().timeIntervalSince1970 * 1000) + 3_600_000
        let standing = try await rig.core.syncStanding(id: 1).with(
            state: .scheduled, overdueAtMs: soon, overdueNotice: "overdue.sync:1:owed:1")
        await rig.parts.notifier.refresh(standings: [standing], names: [:])
        #expect(rig.centre.pending.isEmpty)
    }

    @Test("The badge counts syncs that wait for approval and conflicts not yet settled")
    func badge() async throws {
        let rig = WakeRig()
        let standings = try await rig.core.syncStandings()
        let approvals = standings.count { $0.state == .needsApproval }
        let conflicts = Int(try await rig.core.openConflictCount(syncId: nil))
        #expect(approvals > 0 && conflicts > 0, "the sample has both")
        await rig.parts.notifier.refresh(standings: standings, names: [:])
        #expect(rig.centre.badge == approvals + conflicts)
    }

    @Test("A tap goes where the notice is about; Sync Now runs and opens nothing")
    func responses() {
        func info(_ category: NoticeCategory, _ more: [String: String] = [:]) -> [AnyHashable: Any] {
            var info: [String: String] = ["kind": category.rawValue, "sync": "4"]
            for (key, value) in more { info[key] = value }
            return info
        }
        #expect(
            NoticeResponse.response(action: NoticeAction.runNow.rawValue, userInfo: info(.overdue)) == .run(syncId: 4))
        #expect(NoticeResponse.response(action: nil, userInfo: info(.overdue)) == .go(.sync(4)))
        #expect(
            NoticeResponse.response(action: NoticeAction.review.rawValue, userInfo: info(.needsApproval))
                == .go(.preview(4)))
        #expect(NoticeResponse.response(action: nil, userInfo: info(.conflict)) == .go(.conflicts(4)))
        #expect(
            NoticeResponse.response(action: nil, userInfo: info(.needsSignIn, ["connection": "7"]))
                == .go(.connection(7)))
        #expect(
            NoticeResponse.response(action: NoticeAction.unlock.rawValue, userInfo: info(.lockedVault, ["vault": "2"]))
                == .go(.unlockVault(2)))
        #expect(
            NoticeResponse.response(action: nil, userInfo: info(.lockedVault, ["vault": "2"])) == .go(.sync(4)),
            "only the button unlocks")
        #expect(NoticeResponse.response(action: nil, userInfo: [:]) == nil)
    }

    @Test("Asking for permission is asked once, and the answer is kept")
    func asking() async {
        let centre = RecordingNotificationCentre(permission: .notAsked)
        let access = NotificationAccess(centre: centre)
        await access.check()
        #expect(access.permission == .notAsked)
        #expect(centre.timesAsked == 0, "looking is not asking")
    }
}

@Suite("Where a sync stands, in its row")
@MainActor
struct StandingStatusTests {
    private func session(_ change: (PreviewCore) async throws -> Void) async throws -> SyncsSession {
        let core = SyncFixture.core()
        try await change(core)
        return await SyncFixture.session(core)
    }

    @Test("Overdue is shown as overdue, with what it waits for when that is known")
    func overdue() async throws {
        let session = try await session { core in
            let base = try await core.syncStanding(id: 1)
            core.background.change {
                $0.standings[1] = base.with(state: .overdue, overdue: true)
                $0.standings[5] = base.with(state: .waiting, overdue: true, waitingFor: "not_charging")
            }
        }
        #expect(session.status(of: try SyncFixture.sync(session, 1)) == .overdue(nil))
        #expect(String(localized: SyncStatus.overdue(nil).title) == "Overdue")
        #expect(session.standing(of: 1)?.overdue == true)
    }

    @Test("Waiting names its reason: Tailscale off, handed to iOS, out of time, trying again")
    func waitingWords() {
        func words(_ code: String) -> String { String(localized: SyncWaiting.words(code)) }
        #expect(words("tailscale_off:hub") == "Tailscale is off")
        #expect(words("handed_over") == "iOS is finishing its transfers")
        #expect(words("out_of_time") == "Paused, continues later")
        #expect(words("retry_later") == "Waiting to try again")
        #expect(words("foreground_only") == "Waiting for Ferry to be opened")
        #expect(words("wrong_wifi") == "Waiting for one of its Wi-Fi networks")
        #expect(words("no_tailscale") == "Waiting for Tailscale")
        #expect(
            words("something_new") == "Waiting until it can run", "an unknown reason is still waiting, never failed")
        for code in ["tailscale_off", "handed_over", "out_of_time", "retry_later", "foreground_only", "offline"] {
            #expect(!String(localized: SyncWaiting.advice(code)).isEmpty)
            #expect(!SyncWaiting.symbol(code).isEmpty)
        }
        #expect(SyncWaiting.side(in: "unreachable:hub") == .hub)
        #expect(SyncWaiting.side(in: "tailscale_off:target:3") == .target)
        #expect(SyncWaiting.side(in: "offline") == nil)
    }

    @Test("A waiting standing shows in the row, whatever the last run said")
    func waitingStanding() async throws {
        let session = try await session { core in
            let base = try await core.syncStanding(id: 1)
            core.background.change { $0.standings[1] = base.with(state: .waiting, waitingFor: "tailscale_off:target") }
        }
        #expect(session.status(of: try SyncFixture.sync(session, 1)) == .waiting("tailscale_off:target"))
    }

    @Test("The label says whether a sync runs with Ferry closed, as the core's rule has it")
    func label() async throws {
        let session = try await session { core in
            let base = try await core.syncStanding(id: 1)
            core.background.change {
                $0.standings[1] = base.with(runsInBackground: true, foregroundReason: .some(nil))
                $0.standings[5] = base.with(runsInBackground: false, foregroundReason: "picked_folder")
            }
        }
        let background = try SyncFixture.sync(session, 1)
        #expect(SyncBackgroundKind.of(background, standing: session.standing(of: 1)) == .background)
        #expect(String(localized: SyncBackgroundKind.background.words) == "Syncs in background")
        #expect(String(localized: SyncBackgroundKind.whenOpen.words) == "Syncs when open")
        #expect(session.runsInBackground(background) == true)
        let footer = SyncScheduleWords.footer(kind: .whenOpen, reason: "picked_folder", triggers: [.onOpen])
        #expect(footer.contains("chosen from another app"))
    }

    @Test("A retry time is said beside what the sync waits for")
    func retry() async throws {
        let core = SyncFixture.core()
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let standing = try await core.syncStanding(id: 1).with(
            state: .waiting, waitingFor: "unreachable:target",
            retryAtMs: Int64(now.addingTimeInterval(600).timeIntervalSince1970 * 1000))
        let line = SyncStatusLine.retrying("Waiting for the server to answer", standing, now: now)
        #expect(line.hasPrefix("Waiting for the server to answer · tries again at "))
        #expect(SyncStatusLine.retrying("Waiting", standing, now: now.addingTimeInterval(700)) == "Waiting")
    }

    @Test("What is said of an overdue sync names whose doing it is")
    func advice() async throws {
        let none = SyncOverdue.advice(waitingFor: nil, standing: nil)
        #expect(none.contains("iOS has not given Ferry time"))
        let power = SyncOverdue.advice(waitingFor: "tailscale_off:target", standing: nil)
        #expect(power.contains("Tailscale"))
        #expect(!power.contains("iOS has not given"))
    }
}

@Suite("A sync's triggers and conditions, in its form")
@MainActor
struct TriggerFormTests {
    @Test("The form writes the triggers it shows, in a fixed order, and keeps the ones it cannot show")
    func triggers() {
        let form = SyncFormModel(core: SyncFixture.core())
        form.runsOnOpen = true
        form.runsOnChange = false
        #expect(form.triggers == [.manual, .onOpen])
        #expect(!form.runsUnattended)
        form.schedule = .daily(hour: 2, minute: 30)
        form.runsOnChange = true
        form.runsFromShortcuts = true
        #expect(
            form.triggers == [.manual, .onOpen, .onChange(delaySecs: 5), .daily(hour: 2, minute: 30), .automation])
        #expect(form.runsUnattended)
        form.schedule = .every(minutes: 5)
        #expect(form.triggers.contains(.every(minutes: 15)), "never more often than every fifteen minutes")
    }

    @Test("A schedule reads back into the form, and its time of day can be set")
    func schedule() {
        #expect(SyncSchedule(.every(minutes: 60)) == .every(minutes: 60))
        #expect(SyncSchedule(.daily(hour: 23, minute: 5)) == .daily(hour: 23, minute: 5))
        #expect(SyncSchedule(.onOpen) == .none)
        #expect(SyncSchedule.none.trigger == nil)
        let form = SyncFormModel(core: SyncFixture.core())
        form.dailyTime = SyncFormModel.time(hour: 4, minute: 15)
        #expect(form.schedule == .daily(hour: 4, minute: 15))
        #expect(Calendar.current.component(.hour, from: form.dailyTime) == 4)
    }

    @Test("Naming a Wi-Fi network is a Wi-Fi condition; names are kept exactly and once")
    func wifiNames() {
        let form = SyncFormModel(core: SyncFixture.core())
        form.ownConditions = true
        form.addWifiName("  Home 5G ")
        form.addWifiName("Home 5G")
        form.addWifiName("")
        #expect(form.conditions.wifiNames == ["Home 5G"])
        #expect(form.conditions.wifiOnly)
        form.addWifiName("home 5g")
        #expect(form.conditions.wifiNames == ["Home 5G", "home 5g"], "capitals are part of a network's name")
        form.removeWifiName("Home 5G")
        form.removeWifiName("home 5g")
        #expect(form.conditions.wifiNames.isEmpty)
        #expect(WifiNamesEditor.summary([]) == "Any")
        #expect(WifiNamesEditor.summary(["Home"]) == "Home")
        #expect(WifiNamesEditor.summary(["Home", "Work"]) == "2 networks")
    }

    @Test("Triggers and conditions are said in sentences")
    func words() {
        let lines = SyncScheduleWords.triggers([.manual, .onOpen, .every(minutes: 120), .automation])
        #expect(
            lines.map(\.words) == ["When Ferry opens", "Every 2 hours", "When Shortcuts runs “Sync Everything Due”"])
        #expect(SyncScheduleWords.triggers([.manual]).map(\.words) == ["Only when you start it"])
        #expect(SyncScheduleWords.every(60) == "Every hour")
        #expect(SyncScheduleWords.every(15) == "Every 15 minutes")
        #expect(SyncScheduleWords.conditions(nil) == "The default conditions: only on Wi-Fi")
        let all = SyncConditions(
            wifiOnly: true, wifiNames: ["Home"], charging: true, tailscale: true, notLowPower: true)
        #expect(
            SyncScheduleWords.conditions(all)
                == "Only on the Wi-Fi network “Home” · Only while charging · Only with Tailscale connected · Not in Low Power Mode"
        )
        let none = SyncConditions(wifiOnly: false, wifiNames: [], charging: false, tailscale: false, notLowPower: false)
        #expect(SyncScheduleWords.conditions(none) == "No conditions: on any network")
    }

    @Test("The form says what a schedule means on an iPhone before it is saved")
    func footer() {
        let form = SyncFormModel(core: SyncFixture.core())
        form.runsOnChange = false
        #expect(SyncWhenSections.footer(form) == "Sync Now always works.")
        form.schedule = .daily(hour: 2, minute: 0)
        #expect(SyncWhenSections.footer(form).contains("a schedule is a request"))
        form.runsOnChange = true
        #expect(SyncWhenSections.footer(form).contains("while Ferry is open"))
    }

    @Test("Only device folders of enabled on-change syncs are watched")
    func watched() async throws {
        let core = SyncFixture.core()
        let syncs = try await core.syncs()
        let locations = try await core.locations()
        #expect(FolderWatchers.wanted(syncs: syncs, locations: locations).isEmpty, "no sample sync runs on change")
        let notes = try #require(syncs.first { $0.sync.id == 1 })
        let form = SyncFormModel(core: core, editing: notes)
        form.runsOnChange = true
        _ = try await core.updateSync(id: 1, draft: form.draft)
        let wanted = FolderWatchers.wanted(syncs: try await core.syncs(), locations: locations)
        let device = Set(locations.filter { $0.kind == .device && !$0.hasBookmark }.map(\.id))
        #expect(!wanted.isEmpty)
        #expect(Set(wanted.keys).isSubset(of: device), "a server has no watcher")
        // A repository that syncs after changes is watched with no sync there.
        let one = try #require(device.first)
        let repository = FolderWatchers.wanted(syncs: [], locations: locations, repositoryLocations: [one, 999])
        #expect(Array(repository.keys) == [one])
    }

    @Test("A watched folder tells of a burst of changes once")
    func presenter() async {
        let told = Counter()
        let presenter = WatchedFolder(locationId: 4, path: NSTemporaryDirectory()) { id in told.add(Int(id)) }
        for _ in 0..<5 { presenter.changed() }
        try? await Task.sleep(for: .milliseconds(900))
        #expect(told.values == [4])
    }
}

/// Counts what a callback said, from any thread.
final class Counter: Sendable {
    private let state = Mutex<[Int]>([])
    func add(_ value: Int) { state.withLock { $0.append(value) } }
    var values: [Int] { state.withLock { $0 } }
}

@Suite("Diagnostics: background runs and the log, in words")
struct BackgroundWordsTests {
    private func entry(_ source: WakeSource = .processing, at ms: Int64, change: (inout WakeEntry) -> Void = { _ in })
        -> WakeEntry
    {
        var entry = WakeEntry(source: source, startedMs: ms, endedMs: ms + 4200)
        change(&entry)
        return entry
    }

    private func ran(_ result: String?, files: UInt64 = 3) -> WakeEntry.Ran {
        WakeEntry.Ran(
            syncId: 1, name: "Notes", trigger: "scheduled", result: result, detail: nil, errorCode: "store.offline",
            cutOff: false, needsApproval: false, files: files, bytes: 2048, conflicts: 0)
    }

    @Test("Each wake reads as one line: what ran, what waited and why")
    func outcome() {
        #expect(BackgroundRunWords.outcome(entry(at: 0)) == "Nothing was due")
        #expect(BackgroundRunWords.outcome(entry(at: 0) { $0.ran = [ran("done")] }) == "Ran Notes")
        let waited = entry(at: 0) {
            $0.waiting = [WakeEntry.Waiting(syncId: 2, name: "Photos", reason: "not_charging", retryAtMs: nil)]
        }
        #expect(BackgroundRunWords.outcome(waited) == "“Photos” waited: Waiting for power")
        #expect(BackgroundRunWords.outcome(entry(at: 0) { $0.failure = "db.locked" }) == "Could not run: db.locked")
        #expect(BackgroundRunWords.ran(ran("failed")).hasPrefix("Failed: store.offline"))
        #expect(BackgroundRunWords.ran(ran("done")).hasPrefix("Done · 3 files"))
        #expect(BackgroundRunWords.ran(ran(nil, files: 0)) == "Did not finish")
    }

    @Test("The summary counts the last seven days, and not the wakes asked for by hand")
    func summary() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let nowMs = Int64(now.timeIntervalSince1970 * 1000)
        let day: Int64 = 86_400_000
        let entries = [
            entry(at: nowMs - day) { $0.ran = [ran("done")] },
            entry(.refresh, at: nowMs - 2 * day),
            entry(.shortcut, at: nowMs - 3 * day) {
                $0.waiting = [WakeEntry.Waiting(syncId: 1, name: "Notes", reason: "offline", retryAtMs: nil)]
            },
            entry(.diagnostics, at: nowMs - 1000) { $0.ran = [ran("done")] },
            entry(at: nowMs - 9 * day) { $0.ran = [ran("done")] },
        ]
        #expect(
            BackgroundRunWords.summary(entries, now: now)
                == "In the last 7 days iOS or Shortcuts started Ferry in the background 3 times: 1 ran a sync, 1 found nothing due, 1 could only wait."
        )
        let text = BackgroundRunWords.text(entries)
        #expect(text.contains("ran: Notes"))
        #expect(text.contains("waited: Notes: Waiting for a network"))
    }

    @Test("What iOS was asked for reads as a request, not a promise")
    func asked() {
        let asked = WakeEntry.Asked(
            identifier: BackgroundTaskID.processing, earliestMs: nil, power: true, network: true, error: nil)
        #expect(BackgroundRunWords.asked(asked) == "As soon as iOS allows, on power, with a network")
        var refused = asked
        refused.error = "unavailable"
        #expect(BackgroundRunWords.asked(refused) == "iOS refused: unavailable")
    }

    @Test("The log says what it can contain at each level")
    func log() {
        let normal = String(localized: LogWords.contains(detail: "normal"))
        #expect(normal.contains("No file name"))
        let detailed = String(localized: LogWords.contains(detail: "detailed"))
        #expect(detailed.contains("names and paths"))
        #expect(detailed.contains("never holds a password"))
        #expect(LogWords.size(files: 0, bytes: 0) == "Nothing yet")
        let name = LogWords.fileName(now: Date(timeIntervalSince1970: 0), calendar: Calendar(identifier: .gregorian))
        #expect(name.hasPrefix("ferry-log-") && name.hasSuffix(".txt"))
    }

    @Test("The self-test's note on the app's services is read as a sentence")
    func selfTest() {
        #expect(
            SelfTestNote.words("none provided, iCloud: 1 folder(s) listed, 4 item(s)")
                == "No other service to check, iCloud: 1 folder listed, 4 items")
        #expect(SelfTestNote.words("3 item(s)") == "3 items")
        #expect(SelfTestNote.words("something else") == "something else")
    }
}

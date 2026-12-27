#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// The background half of `PreviewCore`: what is due, standings,
    /// notices, the log and the system's transfers, held in memory, behaving
    /// as the core's do in the ways the app depends on
    /// (docs/handoff/core-unattended.md).
    ///
    /// - A wake starts the syncs named in `due` through the stand-in's own
    ///   runs and reports each; `expire` cuts them off as *waiting*,
    ///   `out_of_time`.
    /// - A notice is handed over once.
    /// - A standing is worked out from the sync unless a test sets one.
    ///
    /// A test reads what the app asked (`requests`, `environmentReports`,
    /// `noted`, `handOverCalls`, `logLines`) and sets what the core answers.
    final class PreviewBackground: Sendable {
        struct State: Sendable {
            var environment = DeviceEnvironment(
                network: .wifi, wifiName: nil, onPower: true, lowPowerMode: false, tailscaleAddresses: [],
                freeSpaceBytes: 64_000_000_000)
            var environmentReports = 0
            var requests: [DueRequest] = []
            /// The syncs a wake with no sync named starts, in order.
            var due: [Int64] = []
            /// What a wake reports as waiting, besides.
            var waiting: [DueWaiting] = []
            var nextWakeMs: Int64?
            var wantsPower = false
            var wantsNetwork = true
            /// Standings a test or a launch argument set; others are worked out.
            var standings: [Int64: SyncStanding] = [:]
            var notices: [NoticeRecord] = []
            var noted: [Int64] = []
            var logLines: [String] = []
            var logDetail = "normal"
            var handOver: [Int64: [SystemTransferRecord]] = [:]
            var handOverCalls: [Int64] = []
            var transfers: [SystemTransferRecord] = []
            var finished: [(Int64, SystemTransferOutcome)] = []
            /// What the next `runDueUntil` throws from `wait`.
            var fault: FerryError?
            var nextRun: UInt64 = 1
        }

        let state = Mutex(State())

        func read<T: Sendable>(_ body: (State) -> T) -> T { state.withLock { body($0) } }
        func change<T: Sendable>(_ body: (inout State) -> T) -> T { state.withLock { body(&$0) } }
    }

    /// One wake of the stand-in.
    final class PreviewDueRun: DueRunProtocol {
        private let number: UInt64
        private let state = Mutex<(expired: Bool, cancelled: Bool, finished: Bool, runs: [PreviewSyncRun])>(
            (false, false, false, []))
        private let work = Mutex<Task<Result<DueReport, FerryError>, Never>?>(nil)

        init(number: UInt64) {
            self.number = number
        }

        func begin(_ body: @escaping @Sendable (PreviewDueRun) async -> Result<DueReport, FerryError>) {
            work.withLock { $0 = Task { await body(self) } }
        }

        /// Adds a run under way, stopping it at once if time is already up.
        func track(_ run: PreviewSyncRun) {
            let stop = state.withLock { state -> Bool in
                state.runs.append(run)
                return state.expired || state.cancelled
            }
            if stop { run.cancel() }
        }

        var wasExpired: Bool { state.withLock { $0.expired } }
        var wasCancelled: Bool { state.withLock { $0.cancelled } }
        func finish() { state.withLock { $0.finished = true } }

        func cancel() {
            let runs = state.withLock { state -> [PreviewSyncRun] in
                state.cancelled = true
                return state.runs
            }
            for run in runs { run.cancel() }
        }

        func expire() {
            let runs = state.withLock { state -> [PreviewSyncRun] in
                state.expired = true
                return state.runs
            }
            for run in runs { run.cancel() }
        }

        func id() -> UInt64 { number }
        func isFinished() -> Bool { state.withLock { $0.finished } }

        func wait() async throws -> DueReport {
            guard let task = work.withLock({ $0 }) else {
                throw PreviewSyncs.error(.internal, "preview.due.not-started")
            }
            return try await task.value.get()
        }
    }

    extension PreviewCore {
        private var syncContext: PreviewSyncs.Context { PreviewSyncs.Context(setup: setup, world: world) }

        @discardableResult
        func refreshEnvironment() async -> DeviceEnvironment? {
            let environment = background.change { state -> DeviceEnvironment in
                state.environmentReports += 1
                return state.environment
            }
            send(.environmentChanged(environment: environment))
            return environment
        }

        func runDueUntil(request: DueRequest) async throws -> any DueRunProtocol {
            let (number, ids, fault) = background.change { state -> (UInt64, [Int64], FerryError?) in
                state.requests.append(request)
                state.nextRun += 1
                let fault = state.fault
                state.fault = nil
                return (state.nextRun, request.syncId.map { [$0] } ?? state.due, fault)
            }
            let due = PreviewDueRun(number: number)
            let trigger: RunTrigger =
                request.syncId == nil ? .scheduled : (request.wake == .automation ? .automation : .manual)
            let started = PreviewSyncs.now
            due.begin { [self] due in
                if let fault { return .failure(fault) }
                var ran: [DueRan] = []
                var waiting = background.read { $0.waiting }
                for id in ids {
                    if due.wasExpired || due.wasCancelled {
                        waiting.append(
                            DueWaiting(
                                syncId: id, trigger: trigger, reason: due.wasExpired ? "out_of_time" : "cancelled",
                                owedSinceMs: nil, retryAtMs: nil))
                        continue
                    }
                    do {
                        let run = try syncWorld.start(syncContext, syncId: id, trigger: trigger)
                        due.track(run)
                        let outcome = try await run.wait()
                        let cut = due.wasExpired
                        ran.append(
                            DueRan(
                                syncId: id, runId: outcome.run.id, trigger: trigger,
                                result: cut ? .waiting : outcome.run.result,
                                detail: cut ? "out_of_time" : outcome.run.detail,
                                errorCode: cut ? nil : outcome.run.errorCode, cutOff: cut,
                                needsApproval: outcome.needsApproval, counts: outcome.run.counts))
                    } catch {
                        // A sync named and switched off fails the wake, as
                        // the core's does.
                        if request.syncId != nil { return .failure(FerryError.from(error)) }
                    }
                }
                due.finish()
                let (next, power, network, notices) = background.read {
                    ($0.nextWakeMs, $0.wantsPower, $0.wantsNetwork, UInt32($0.notices.count))
                }
                return .success(
                    DueReport(
                        startedMs: started, endedMs: PreviewSyncs.now, ran: ran, waiting: waiting,
                        cutOff: due.wasExpired, nextWakeMs: next, wantsPower: power, wantsNetwork: network,
                        noticesWaiting: notices))
            }
            return due
        }

        func dueReport(request: DueRequest) async throws -> DueReport {
            let now = PreviewSyncs.now
            return background.read { state in
                let waiting =
                    state.waiting
                    + state.due.map {
                        DueWaiting(syncId: $0, trigger: .scheduled, reason: "due", owedSinceMs: now, retryAtMs: nil)
                    }
                return DueReport(
                    startedMs: now, endedMs: now, ran: [], waiting: waiting, cutOff: false,
                    nextWakeMs: state.nextWakeMs, wantsPower: state.wantsPower, wantsNetwork: state.wantsNetwork,
                    noticesWaiting: UInt32(state.notices.count))
            }
        }

        func syncStandings() async throws -> [SyncStanding] {
            let overviews = try await syncs()
            let set = background.read { $0.standings }
            return overviews.map { set[$0.sync.id] ?? Self.standing(of: $0) }
        }

        func syncStanding(id: Int64) async throws -> SyncStanding {
            let overview = try await sync(id: id)
            return background.read { $0.standings[id] } ?? Self.standing(of: overview)
        }

        func noteChanged(locationId: Int64) async {
            background.change { $0.noted.append(locationId) }
        }

        func takeNotices(limit: UInt32) async throws -> [NoticeRecord] {
            background.change { state in
                let taken = Array(state.notices.prefix(Int(limit)))
                state.notices.removeFirst(taken.count)
                return taken
            }
        }

        func noticesWaiting() async -> UInt32 {
            background.read { UInt32($0.notices.count) }
        }

        // MARK: The log

        func logInfo() async throws -> LogInfo {
            let detail = (try? await settingJSON(key: "diagnostics.log_detail")) ?? "\"normal\""
            return background.read { state in
                LogInfo(
                    folder: "", files: state.logLines.isEmpty ? 0 : 1,
                    bytes: UInt64(state.logLines.reduce(0) { $0 + $1.utf8.count + 1 }),
                    detail: detail.contains("detailed") ? "detailed" : "normal")
            }
        }

        func exportLog(to destination: String) async throws -> LogExport {
            let lines = background.read { $0.logLines }
            let text = (["# Ferry log (stand-in)"] + lines).joined(separator: "\n") + "\n"
            do {
                try Data(text.utf8).write(to: URL(filePath: destination), options: .atomic)
            } catch {
                throw PreviewSyncs.error(.internal, "log.export.failed")
            }
            return LogExport(path: destination, bytes: UInt64(text.utf8.count), lines: UInt64(lines.count + 1))
        }

        func clearLog() async throws {
            background.change { $0.logLines = [] }
        }

        func logNote(area: String, message: String) async {
            background.change { $0.logLines.append("2026-12-26T08:00:00.000Z info app.\(area): \(message)") }
        }

        // MARK: System transfers

        func handOverTransfers(syncId: Int64, limit: UInt32) async throws -> [SystemTransferRecord] {
            background.change { state in
                state.handOverCalls.append(syncId)
                let given = Array((state.handOver[syncId] ?? []).prefix(Int(limit)))
                state.transfers += given
                return given
            }
        }

        func systemTransferProgress(transferId: Int64, bytesDone: UInt64) async {}

        func systemTransferFinished(transferId: Int64, outcome: SystemTransferOutcome) async throws
            -> SystemTransferRecord
        {
            let ended: SystemTransferRecord? = background.change { state in
                state.finished.append((transferId, outcome))
                guard let index = state.transfers.firstIndex(where: { $0.id == transferId }) else { return nil }
                let old = state.transfers[index]
                let ok = outcome.httpStatus.map { (200..<300).contains($0) } ?? false
                let ended = SystemTransferRecord(
                    id: old.id, syncId: old.syncId, pairId: old.pairId, path: old.path, upload: old.upload,
                    size: old.size, bytesDone: ok ? old.size : old.bytesDone, state: ok ? .done : .failed,
                    errorCode: ok ? nil : outcome.httpStatus.map { "http_\($0)" } ?? "no_answer",
                    goodUntilMs: old.goodUntilMs, createdMs: old.createdMs, finishedMs: PreviewSyncs.now)
                state.transfers[index] = ended
                return ended
            }
            guard let ended else { throw PreviewSyncs.error(.notFound, "transfers.system.unknown") }
            return ended
        }

        func systemTransfers(syncId: Int64?, liveOnly: Bool) async throws -> [SystemTransferRecord] {
            background.read { state in
                state.transfers.filter { record in
                    (syncId == nil || record.syncId == syncId)
                        && (!liveOnly || record.state == .prepared || record.state == .handed)
                }
            }
        }

        func cancelSystemTransfer(transferId: Int64) async throws -> SystemTransferRecord {
            try await systemTransferFinished(
                transferId: transferId, outcome: SystemTransferOutcome(httpStatus: nil, error: nil, downloadedPath: nil)
            )
        }

        // MARK: Standings

        /// A sync's standing as the core's rule would give it, as far as
        /// the stand-in can tell (SPEC §5.8).
        static func standing(of sync: SyncOverview, now: Int64 = PreviewSyncs.now) -> SyncStanding {
            let settings = sync.sync.settings
            let unattended = settings.triggers.contains { trigger in
                switch trigger {
                case .every, .daily, .cron, .onChange, .automation: true
                case .manual, .onOpen: false
                }
            }
            var state: StandingState = .idle
            var waitingFor: String?
            if !settings.enabled {
                state = .off
            } else if sync.running {
                state = .running
            } else if sync.lastRun?.result == .stoppedByGuard {
                state = .needsApproval
            } else if let next = sync.nextRunMs {
                state = next <= now ? .due : .scheduled
            }
            if state == .idle || state == .scheduled, sync.lastRun?.result == .waiting {
                waitingFor = sync.lastRun?.detail
            }
            let overdueAt = sync.nextRunMs.map { $0 + 6 * 3_600_000 }
            return SyncStanding(
                syncId: sync.sync.id, state: state, trigger: state == .due ? .scheduled : nil,
                owedSinceMs: state == .due ? sync.nextRunMs : nil, overdueAtMs: settings.enabled ? overdueAt : nil,
                overdue: false,
                overdueNotice: sync.nextRunMs.map { "overdue.sync:\(sync.sync.id):owed:\($0)" },
                waitingFor: waitingFor, retryAtMs: nil, nextRunMs: settings.enabled ? sync.nextRunMs : nil,
                runsInBackground: unattended, foregroundReason: unattended ? nil : "no_trigger")
        }
    }

    extension SyncStanding {
        /// A standing with some of it changed: the generated record cannot
        /// be changed in place.
        func with(
            state: StandingState? = nil, overdue: Bool? = nil, waitingFor: String?? = nil,
            overdueAtMs: Int64?? = nil, nextRunMs: Int64?? = nil, runsInBackground: Bool? = nil,
            foregroundReason: String?? = nil, retryAtMs: Int64?? = nil, overdueNotice: String?? = nil
        ) -> SyncStanding {
            SyncStanding(
                syncId: syncId, state: state ?? self.state, trigger: trigger, owedSinceMs: owedSinceMs,
                overdueAtMs: overdueAtMs ?? self.overdueAtMs, overdue: overdue ?? self.overdue,
                overdueNotice: overdueNotice ?? self.overdueNotice, waitingFor: waitingFor ?? self.waitingFor,
                retryAtMs: retryAtMs ?? self.retryAtMs, nextRunMs: nextRunMs ?? self.nextRunMs,
                runsInBackground: runsInBackground ?? self.runsInBackground,
                foregroundReason: foregroundReason ?? self.foregroundReason)
        }
    }
#endif

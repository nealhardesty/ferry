import FerryCore
import Foundation
import Synchronization

/// One wake, from start to finish (SPEC §15.4; the order is the core's,
/// docs/handoff/core-unattended.md):
///
/// 1. the time zone and the device's state, as they are now;
/// 2. `run_due_until`, with the deadline when the system names one;
/// 3. `expire` the moment the system says the time is up;
/// 4. the report;
/// 5. the next background task, from what the report asks for;
/// 6. the files of a sync that ran out of time, handed to the system's own
///    transfer session where that is possible (SPEC §15.5);
/// 7. the notices, and the overdue notices set in advance;
/// 8. one entry in the history (Diagnostics › Background Runs).
///
/// Every way the system wakes Ferry runs this and nothing else: the two
/// background tasks, a Shortcuts action, Run Now on a notification. It is
/// a plain type over the core's protocol, so the whole body of a background
/// task is what the unit tests call.
final class WakeSession: Sendable {
    /// What a wake works with. A test brings its own.
    struct Parts: Sendable {
        var core: any CoreClient
        var scheduler: BackgroundScheduler
        var notifier: Notifier
        var log: BackgroundRunLog
        /// Files shared parcels that say where they go (SPEC §21.6);
        /// answers how many items it filed.
        var fileShares: @Sendable () async -> Int = { 0 }
        /// Makes a copy of the configuration when one is due (SPEC §13);
        /// answers whether it made one.
        var backUp: @Sendable () async -> Bool = { false }
        var now: @Sendable () -> Date = { Date() }
    }

    let source: WakeSource
    /// One sync, due or not; `nil`: whatever is owed.
    let syncId: Int64?
    let inBackground: Bool
    private let parts: Parts
    private let state = Mutex<(expired: Bool, due: (any DueRunProtocol)?)>((false, nil))

    init(source: WakeSource, syncId: Int64? = nil, inBackground: Bool = true, parts: Parts) {
        self.source = source
        self.syncId = syncId
        self.inBackground = inBackground
        self.parts = parts
    }

    /// The system says the time is up. Returns at once; the wake then ends
    /// within the grace the core kept back. Safe from any thread, before
    /// or after the runs have started, and more than once.
    func expire() {
        let due = state.withLock { state -> (any DueRunProtocol)? in
            state.expired = true
            return state.due
        }
        due?.expire()
    }

    var isExpired: Bool { state.withLock { $0.expired } }

    /// Runs the wake. Never throws: what went wrong is in the entry, and
    /// the entry is in the history either way.
    @discardableResult
    func run() async -> WakeEntry {
        let core = parts.core
        let started = parts.now()
        var entry = WakeEntry(
            source: source, startedMs: Self.ms(started), endedMs: Self.ms(started),
            allowedSecs: source.allowance.map { Double($0.components.seconds) })
        var report: DueReport?
        var names: [Int64: String] = [:]
        do {
            // A background launch has no scene to have started the core.
            try await core.start()
            try await core.setUtcOffset(minutes: Int32(TimeZone.current.secondsFromGMT() / 60))
            if let environment = await core.refreshEnvironment() { entry.device = WakeEntry.Device(environment) }
            let syncs = (try? await core.syncs()) ?? []
            names = Dictionary(
                syncs.map { ($0.sync.id, $0.sync.settings.name) }, uniquingKeysWith: { first, _ in first })

            let deadline = source.allowance.map { started.addingTimeInterval(Double($0.components.seconds)) }
            let request: DueRequest =
                if let syncId {
                    .one(syncId, wake: source.kind, deadline: deadline, inBackground: inBackground)
                } else {
                    .wake(source.kind, deadline: deadline, inBackground: inBackground)
                }
            let due = try await core.runDueUntil(request: request)
            let expiredAlready = state.withLock { state -> Bool in
                state.due = due
                return state.expired
            }
            if expiredAlready { due.expire() }
            report = try await due.wait()
        } catch {
            entry.failure = FerryError.from(error).detail().code
        }

        if let report {
            entry.cutOff = report.cutOff
            entry.ran = report.ran.map { Self.ran($0, names) }
            entry.waiting = report.waiting.map { Self.waiting($0, names) }
            entry.nextWakeMs = report.nextWakeMs
            entry.wantsPower = report.wantsPower
            entry.wantsNetwork = report.wantsNetwork
            // First of all, the next wake: if the system ends Ferry now,
            // it has still been asked.
            entry.asked = await parts.scheduler.schedule(WakeWish(report), now: parts.now())
            entry.handedOver = await handOver(report)
        }
        entry.expired = isExpired
        if entry.failure == nil {
            entry.notices = await parts.notifier.drain()
            await parts.notifier.refresh()
            if inBackground, !entry.expired { entry.filed = await parts.fileShares() }
            // Last: a wake is for the syncs, and a copy can wait a day.
            if inBackground, !entry.expired, !entry.cutOff, !isExpired { _ = await parts.backUp() }
        }
        entry.endedMs = Self.ms(parts.now())
        parts.log.append(entry)
        await core.logNote(area: "wake", message: Self.line(entry))
        return entry
    }

    /// Gives the system the new files of each sync this wake left
    /// `out_of_time` (SPEC §15.5). The system then carries them with Ferry
    /// suspended; the core verifies each when it is told it arrived. When
    /// the time is already up there are a few seconds at most, so little is
    /// asked for and the answer is not waited for long: what the core has
    /// prepared and the system never took is reported lost at the next
    /// launch and costs nothing.
    private func handOver(_ report: DueReport) async -> Int {
        guard inBackground else { return 0 }
        var ids: [Int64] = []
        for ran in report.ran where ran.cutOff { ids.append(ran.syncId) }
        for waiting in report.waiting where waiting.reason == "out_of_time" { ids.append(waiting.syncId) }
        guard !ids.isEmpty else { return 0 }
        let hurried = isExpired
        let core = parts.core
        let unique = ids.reduce(into: [Int64]()) { if !$0.contains($1) { $0.append($1) } }
        let work = Task { () -> Int in
            var count = 0
            for id in unique {
                count += ((try? await core.handOverTransfers(syncId: id, limit: hurried ? 8 : 64)) ?? []).count
            }
            return count
        }
        guard hurried || source.allowance != nil else { return await work.value }
        // Wait a short while, then go on without the answer.
        return await withTaskGroup(of: Int?.self) { group in
            group.addTask { await work.value }
            group.addTask {
                try? await Task.sleep(for: hurried ? .milliseconds(1500) : .seconds(3))
                return nil
            }
            let first = await group.next() ?? nil
            group.cancelAll()
            return first ?? 0
        }
    }

    // MARK: The entry

    private static func ms(_ date: Date) -> Int64 { Int64(date.timeIntervalSince1970 * 1000) }

    private static func ran(_ ran: DueRan, _ names: [Int64: String]) -> WakeEntry.Ran {
        WakeEntry.Ran(
            syncId: ran.syncId, name: names[ran.syncId] ?? "", trigger: ran.trigger.code, result: ran.result?.code,
            detail: ran.detail, errorCode: ran.errorCode, cutOff: ran.cutOff, needsApproval: ran.needsApproval,
            files: ran.counts.filesToTarget + ran.counts.filesToHub,
            bytes: ran.counts.bytesToTarget + ran.counts.bytesToHub, conflicts: ran.counts.conflicts)
    }

    private static func waiting(_ waiting: DueWaiting, _ names: [Int64: String]) -> WakeEntry.Waiting {
        WakeEntry.Waiting(
            syncId: waiting.syncId, name: names[waiting.syncId] ?? "", reason: waiting.reason,
            retryAtMs: waiting.retryAtMs)
    }

    /// The wake in one line of the core's log: numbers and codes, no name
    /// (SPEC §14.6).
    static func line(_ entry: WakeEntry) -> String {
        var parts = ["\(entry.source.rawValue) wake", "\(String(format: "%.1f", entry.took)) s"]
        parts.append(
            "ran \(entry.ran.map { "sync \($0.syncId) \($0.result ?? "unfinished")" }.joined(separator: ", "))")
        if entry.ran.isEmpty { parts[parts.count - 1] = "ran nothing" }
        if !entry.waiting.isEmpty {
            parts.append("waiting \(entry.waiting.map { "sync \($0.syncId) \($0.reason)" }.joined(separator: ", "))")
        }
        if entry.expired { parts.append("expired by the system") }
        if entry.cutOff { parts.append("cut off") }
        if entry.handedOver > 0 { parts.append("\(entry.handedOver) handed to the system") }
        if let failure = entry.failure { parts.append("failed \(failure)") }
        let asked = entry.asked.map { ask in
            "\(ask.identifier.split(separator: ".").last ?? "")\(ask.error.map { " refused \($0)" } ?? "")"
        }
        parts.append(asked.isEmpty ? "asked for no wake" : "asked for \(asked.joined(separator: " and "))")
        return parts.joined(separator: "; ")
    }
}

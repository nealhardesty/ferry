import ActivityKit
import FerryCore
import Foundation
import Synchronization

/// The system's Live Activities, as much of them as Ferry uses. The rules
/// in `SyncActivityCentre` are tested against a stand-in.
protocol ActivityPresenting: Sendable {
    /// Starts an activity. `nil`: the system would not (the person turned
    /// Live Activities off, or Ferry is not in front).
    func begin(_ attributes: SyncActivityAttributes, _ state: SyncActivityAttributes.ContentState, staleAfter: Duration)
        async -> String?
    func update(_ id: String, _ state: SyncActivityAttributes.ContentState, staleAfter: Duration) async
    /// Ends it, showing `state` until `keptFor` has passed.
    func end(_ id: String, _ state: SyncActivityAttributes.ContentState, keptFor: Duration) async
    /// The activities the system still shows: their IDs and syncs.
    func shown() async -> [(id: String, syncId: Int64, state: SyncActivityAttributes.ContentState)]
}

/// A running sync as its Live Activity says it, and how it ended.
enum SyncActivityState {
    typealias State = SyncActivityAttributes.ContentState

    static func running(_ run: LiveRun) -> State {
        State(
            phase: run.fraction == nil ? .checking : .copying, filesDone: Int(clamping: run.itemsDone),
            filesTotal: Int(clamping: run.itemsTotal), fraction: run.fraction, conflicts: run.conflicts)
    }

    /// The end, honestly (SPEC §21.5): done, waiting and for what, stopped
    /// to ask, stopped by the person, or failed and why. `last`: the run's
    /// row, when it could be read.
    static func ended(result: RunResult, counts: RunCounts, last: RunRecord?) -> State {
        let files = Int(clamping: counts.filesToTarget + counts.filesToHub)
        var state = State(
            phase: .done, filesDone: files, filesTotal: files, fraction: 1, conflicts: Int(clamping: counts.conflicts))
        switch result {
        case .done:
            state.phase = .done
        case .doneWithIssues:
            state.phase = .doneWithIssues
            let failed = counts.failed + counts.skipped
            if failed > 0 { state.detail = SyncFormat.inflected("^[\(failed) file](inflect: true) not carried") }
        case .waiting:
            state.phase = .waiting
            state.detail = String(localized: SyncWaiting.words(last?.detail))
            state.fraction = nil
        case .stoppedByGuard:
            state.phase = .needsApproval
            state.fraction = nil
        case .failed:
            if last?.wasCancelled ?? false {
                state.phase = .stopped
            } else {
                state.phase = .failed
                state.detail = SyncReason.failure(code: last?.errorCode)
            }
            state.fraction = nil
        }
        return state
    }

    /// For an activity found at launch whose run is gone: the app was
    /// closed while it ran, and nobody was there to say how it ended.
    static func gone(last: RunRecord?) -> State {
        guard let last, let result = last.result else { return State(phase: .stopped) }
        return ended(result: result, counts: last.counts, last: last)
    }

    /// How long an ended activity stays on the Lock Screen: a quiet success
    /// briefly, anything that needs a person for longer.
    static func keptFor(_ state: State) -> Duration {
        state.phase == .done ? .seconds(5 * 60) : .seconds(60 * 60)
    }
}

/// Shows a sync somebody started as a Live Activity (SPEC §19.4, §21.5):
/// started when the run starts, updated as it goes, ended with how it
/// ended. Never stale: while a run is going it is refreshed at least every
/// half minute with a short lease, so an activity whose app has stopped
/// says so within two minutes; and at every launch, an activity whose run
/// is gone is ended with what the history says.
///
/// Only runs a person asked for get one: Run Now, an approved plan, the
/// Run Sync action. A scheduled run in the background has nobody watching,
/// and the system would refuse to start one anyway.
actor SyncActivityCentre {
    /// The lease on each update: when it passes with no new one, the
    /// system marks the activity stale and the widget says so.
    static let lease: Duration = .seconds(120)
    static let heartbeat: Duration = .seconds(30)
    static let leastBetweenUpdates: Duration = .seconds(1)

    private let core: any CoreClient
    private let presenter: any ActivityPresenting
    private var runs: [Int64: LiveRun] = [:]
    private var shown: [Int64: String] = [:]
    private var lastState: [Int64: SyncActivityAttributes.ContentState] = [:]
    private var lastSent: [Int64: ContinuousClock.Instant] = [:]
    private var listening: Task<Void, Never>?
    private var beating: Task<Void, Never>?
    /// Told when a run a person started begins and ends: the continued
    /// processing task follows the same runs (`ContinuedRuns`).
    private let onBegin: @Sendable (Int64, String) async -> Void

    init(
        core: any CoreClient, presenter: any ActivityPresenting,
        onBegin: @escaping @Sendable (Int64, String) async -> Void = { _, _ in }
    ) {
        self.core = core
        self.presenter = presenter
        self.onBegin = onBegin
    }

    /// Begins listening, and clears away what an earlier launch left.
    func start() async {
        guard listening == nil else { return }
        let events = core.events()
        listening = Task { [weak self] in
            for await event in events { await self?.take(event) }
        }
        await endGone()
    }

    func stop() {
        listening?.cancel()
        beating?.cancel()
        listening = nil
        beating = nil
    }

    /// Ends every activity whose run is no longer going (SPEC §21.5,
    /// "never stale").
    func endGone() async {
        let found = await presenter.shown()
        guard !found.isEmpty else { return }
        // A launch may reach here before any scene has started the core,
        // and what the history says is the honest end to show.
        try? await core.start()
        let running = Set(await core.runningSyncs().filter { !$0.isFinished() }.map { $0.syncId() })
        let syncs = (try? await core.syncs()) ?? []
        for activity in found where !running.contains(activity.syncId) {
            guard activity.state.phase.isRunning else { continue }
            let last = syncs.first { $0.sync.id == activity.syncId }?.lastRun
            let state = SyncActivityState.gone(last: last)
            await presenter.end(activity.id, state, keptFor: SyncActivityState.keptFor(state))
            shown[activity.syncId] = nil
        }
        for activity in found where running.contains(activity.syncId) { shown[activity.syncId] = activity.id }
    }

    func take(_ event: Event) async {
        switch event {
        case .syncRunStarted(let runId, let syncId, let trigger):
            runs[syncId] = LiveRun(runId: runId, syncId: syncId)
            guard trigger == .manual || trigger == .automation else { return }
            await begin(syncId)
        case .syncRunFinished(let runId, let syncId, let result, let counts):
            guard runs[syncId]?.runId == runId || runs[syncId] == nil else { return }
            runs[syncId] = nil
            await end(syncId, runId: runId, result: result, counts: counts)
        default:
            guard let runId = event.syncRunId, let syncId = runs.first(where: { $0.value.runId == runId })?.key
            else { return }
            runs[syncId]?.apply(event)
            await send(syncId, force: false)
        }
    }

    private func begin(_ syncId: Int64) async {
        guard let run = runs[syncId] else { return }
        let name = (try? await core.syncs())?.first { $0.sync.id == syncId }?.sync.settings.name ?? ""
        await onBegin(syncId, name)
        let state = SyncActivityState.running(run)
        if let existing = shown[syncId] {
            // The same sync run again while its last activity still shows.
            await presenter.update(existing, state, staleAfter: Self.lease)
        } else if let id = await presenter.begin(
            SyncActivityAttributes(syncId: syncId, name: name), state, staleAfter: Self.lease)
        {
            shown[syncId] = id
        }
        lastState[syncId] = state
        lastSent[syncId] = .now
        beat()
    }

    private func send(_ syncId: Int64, force: Bool) async {
        guard let id = shown[syncId], let run = runs[syncId] else { return }
        let state = SyncActivityState.running(run)
        let now = ContinuousClock.now
        if !force {
            guard state != lastState[syncId] else { return }
            if let last = lastSent[syncId], now - last < Self.leastBetweenUpdates { return }
        }
        lastState[syncId] = state
        lastSent[syncId] = now
        await presenter.update(id, state, staleAfter: Self.lease)
    }

    private func end(_ syncId: Int64, runId: Int64, result: RunResult, counts: RunCounts) async {
        guard let id = shown.removeValue(forKey: syncId) else { return }
        lastState[syncId] = nil
        lastSent[syncId] = nil
        let last = (try? await core.syncs())?.first { $0.sync.id == syncId }?.lastRun
        let state = SyncActivityState.ended(result: result, counts: counts, last: last?.id == runId ? last : nil)
        await presenter.end(id, state, keptFor: SyncActivityState.keptFor(state))
    }

    /// While anything is shown, its lease is renewed every half minute,
    /// whether or not the run said anything: comparing a large folder is
    /// minutes of silence, and silence must not read as "gone".
    private func beat() {
        guard beating == nil else { return }
        beating = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: Self.heartbeat)
                guard let self, await self.renew() else { break }
            }
            await self?.beatEnded()
        }
    }

    private func beatEnded() { beating = nil }

    private func renew() async -> Bool {
        guard !shown.isEmpty else { return false }
        for syncId in shown.keys where runs[syncId] != nil { await send(syncId, force: true) }
        return !shown.isEmpty
    }

    /// What is shown now, for the tests.
    var showing: [Int64: String] { shown }
}

/// The real thing.
struct SystemActivities: ActivityPresenting {
    typealias State = SyncActivityAttributes.ContentState

    private func find(_ id: String) -> Activity<SyncActivityAttributes>? {
        Activity<SyncActivityAttributes>.activities.first { $0.id == id }
    }

    private func content(_ state: State, staleAfter: Duration?) -> ActivityContent<State> {
        ActivityContent(
            state: state, staleDate: staleAfter.map { Date().addingTimeInterval(Double($0.components.seconds)) })
    }

    func begin(_ attributes: SyncActivityAttributes, _ state: State, staleAfter: Duration) async -> String? {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return nil }
        // Updated by the app itself: no push token is asked for.
        return try? Activity.request(
            attributes: attributes, content: content(state, staleAfter: staleAfter), pushType: nil
        ).id
    }

    func update(_ id: String, _ state: State, staleAfter: Duration) async {
        await find(id)?.update(content(state, staleAfter: staleAfter))
    }

    func end(_ id: String, _ state: State, keptFor: Duration) async {
        await find(id)?.end(
            content(state, staleAfter: nil),
            dismissalPolicy: .after(Date().addingTimeInterval(Double(keptFor.components.seconds))))
    }

    func shown() async -> [(id: String, syncId: Int64, state: State)] {
        Activity<SyncActivityAttributes>.activities
            .filter { $0.activityState == .active || $0.activityState == .stale }
            .map { ($0.id, $0.attributes.syncId, $0.content.state) }
    }
}

#if DEBUG
    /// Remembers what it was asked to show: the unit tests' presenter.
    final class RecordingActivities: ActivityPresenting {
        typealias State = SyncActivityAttributes.ContentState

        struct Shown: Equatable {
            var syncId: Int64
            var name: String
            var states: [State]
            var ended: Bool
            var keptFor: Duration?
        }

        private let state = Mutex<(next: Int, shown: [String: Shown], order: [String], refuses: Bool)>(
            (0, [:], [], false))

        var all: [Shown] { state.withLock { state in state.order.compactMap { state.shown[$0] } } }
        func refuse(_ refuses: Bool) { state.withLock { $0.refuses = refuses } }

        /// Puts an activity in place as an earlier launch would have left it.
        func leave(syncId: Int64, name: String, state left: State) -> String {
            state.withLock { state in
                state.next += 1
                let id = "left-\(state.next)"
                state.shown[id] = Shown(syncId: syncId, name: name, states: [left], ended: false)
                state.order.append(id)
                return id
            }
        }

        func begin(_ attributes: SyncActivityAttributes, _ first: State, staleAfter: Duration) async -> String? {
            state.withLock { state in
                guard !state.refuses else { return nil }
                state.next += 1
                let id = "activity-\(state.next)"
                state.shown[id] = Shown(syncId: attributes.syncId, name: attributes.name, states: [first], ended: false)
                state.order.append(id)
                return id
            }
        }

        func update(_ id: String, _ next: State, staleAfter: Duration) async {
            state.withLock { $0.shown[id]?.states.append(next) }
        }

        func end(_ id: String, _ last: State, keptFor: Duration) async {
            state.withLock { state in
                state.shown[id]?.states.append(last)
                state.shown[id]?.ended = true
                state.shown[id]?.keptFor = keptFor
            }
        }

        func shown() async -> [(id: String, syncId: Int64, state: State)] {
            state.withLock { state in
                state.order.compactMap { id in
                    guard let shown = state.shown[id], !shown.ended, let last = shown.states.last else { return nil }
                    return (id, shown.syncId, last)
                }
            }
        }
    }
#endif

#if DEBUG
    /// `-FerryActivityDemo copying|checking|done|issues|waiting|approval|failed|stale`:
    /// one Live Activity in that state, from the system itself, so the
    /// Lock Screen and the island can be looked at in a simulator, where
    /// no run lasts long enough to photograph. `stale` is a running one
    /// whose lease has all but passed.
    enum SyncActivityDemo {
        static func showIfAsked() async {
            guard let name = LaunchArguments.string("FerryActivityDemo") else { return }
            typealias State = SyncActivityAttributes.ContentState
            let state: State =
                switch name {
                case "checking": State(phase: .checking)
                case "done": State(phase: .done, filesDone: 40, filesTotal: 40, fraction: 1)
                case "issues": State(phase: .doneWithIssues, filesDone: 38, filesTotal: 40, fraction: 1)
                case "waiting": State(phase: .waiting, detail: String(localized: SyncWaiting.words("not_on_wifi")))
                case "approval": State(phase: .needsApproval)
                case "failed": State(phase: .failed, detail: SyncReason.failure(code: "store.unreachable"))
                default: State(phase: .copying, filesDone: 12, filesTotal: 40, fraction: 0.3, conflicts: 1)
                }
            let presenter = SystemActivities()
            let lease: Duration = name == "stale" ? .seconds(5) : .seconds(3600)
            let id = await presenter.begin(SyncActivityAttributes(syncId: 1, name: "Notes"), state, staleAfter: lease)
            if let id, !state.phase.isRunning { await presenter.end(id, state, keptFor: .seconds(3600)) }
        }
    }
#endif

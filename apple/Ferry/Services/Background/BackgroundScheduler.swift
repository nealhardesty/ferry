import BackgroundTasks
import FerryCore
import Foundation

/// The identifiers of Ferry's background tasks (SPEC §19.4). Each is in
/// `BGTaskSchedulerPermittedIdentifiers` in Info.plist, and each has a
/// handler registered before the app finishes launching.
enum BackgroundTaskID {
    /// About 30 seconds, when the system picks.
    static let refresh = "com.roadwaffle.ferry.refresh"
    /// Minutes, usually overnight on power: the scheduled runs.
    static let processing = "com.roadwaffle.ferry.sync"
    /// A run the user started carries on after leaving the app. The system
    /// wants a wildcard here: one task for each sync, named after it.
    static let continuedPrefix = "com.roadwaffle.ferry.sync.now"
    static let continuedWildcard = continuedPrefix + ".*"

    static func continued(syncId: Int64) -> String { "\(continuedPrefix).\(syncId)" }
}

/// One request for a later wake, as Ferry makes it of the system.
struct TaskAsk: Equatable, Sendable {
    enum Kind: String, Sendable { case refresh, processing }

    var kind: Kind
    /// Not before this. `nil`: as soon as the system allows.
    var earliest: Date?
    var requiresPower = false
    var requiresNetwork = false

    var identifier: String {
        switch kind {
        case .refresh: BackgroundTaskID.refresh
        case .processing: BackgroundTaskID.processing
        }
    }
}

/// What the core wants of the next wake: read from a `DueReport`
/// (SPEC §15.4, "The report").
struct WakeWish: Equatable, Sendable {
    /// `nil`: nothing is scheduled and nothing is owed.
    var nextWakeMs: Int64?
    var wantsPower = false
    var wantsNetwork = false

    init(nextWakeMs: Int64?, wantsPower: Bool = false, wantsNetwork: Bool = false) {
        self.nextWakeMs = nextWakeMs
        self.wantsPower = wantsPower
        self.wantsNetwork = wantsNetwork
    }

    init(_ report: DueReport) {
        self.init(nextWakeMs: report.nextWakeMs, wantsPower: report.wantsPower, wantsNetwork: report.wantsNetwork)
    }
}

/// The system's scheduler, as much of it as Ferry uses: what the plan is
/// tested against without it.
protocol TaskScheduling: Sendable {
    func submit(_ ask: TaskAsk) async throws
    func cancel(identifier: String) async
    /// The requests the system holds and has not yet run.
    func pending() async -> [TaskAsk]
}

/// Turns what the core wants into what Ferry asks of iOS, and asks it
/// (SPEC §19.4). The rule is `asks(for:now:)`; everything else is plumbing.
///
/// **Ferry always asks for both tasks while anything is scheduled or
/// owed.** The system runs whichever it chooses, when it chooses. The
/// refresh task gets about 30 seconds: enough to see that nothing is due,
/// to run a small sync, or to hand a sync's new files to the system's own
/// transfer session. The processing task gets minutes and is what carries a
/// nightly run. Asking for one of them alone would be guessing which the
/// system will grant tonight.
struct BackgroundScheduler: Sendable {
    let system: any TaskScheduling

    /// What to ask for. Nothing when the core wants no wake: both requests
    /// are then withdrawn, since a wake with nothing to do is the kind the
    /// system learns to stop giving.
    static func asks(for wish: WakeWish, now: Date) -> [TaskAsk] {
        guard let next = wish.nextWakeMs else { return [] }
        let wanted = Date(timeIntervalSince1970: Double(next) / 1000)
        // A time that is not ahead means "as soon as you can": the system
        // is given no date and not one in the past.
        let earliest: Date? = wanted > now ? wanted : nil
        return [
            // The refresh task has no conditions to set: the core judges
            // them when it runs, and a wake held by one opens no store.
            TaskAsk(kind: .refresh, earliest: earliest),
            TaskAsk(
                kind: .processing, earliest: earliest, requiresPower: wish.wantsPower,
                requiresNetwork: wish.wantsNetwork),
        ]
    }

    /// Asks, and says for each request how the system answered. A request
    /// replaces the one of the same identifier the system already holds.
    @discardableResult
    func schedule(_ wish: WakeWish, now: Date = Date()) async -> [WakeEntry.Asked] {
        let asks = Self.asks(for: wish, now: now)
        guard !asks.isEmpty else {
            await system.cancel(identifier: BackgroundTaskID.refresh)
            await system.cancel(identifier: BackgroundTaskID.processing)
            return []
        }
        var outcome: [WakeEntry.Asked] = []
        for ask in asks {
            var asked = WakeEntry.Asked(
                identifier: ask.identifier,
                earliestMs: ask.earliest.map { Int64($0.timeIntervalSince1970 * 1000) },
                power: ask.requiresPower, network: ask.requiresNetwork, error: nil)
            do {
                try await system.submit(ask)
            } catch {
                asked.error = Self.words(for: error)
            }
            outcome.append(asked)
        }
        return outcome
    }

    /// Why the system refused, as a code a person can look up: the
    /// scheduler's own error names, not a sentence it never wrote.
    static func words(for error: any Error) -> String {
        let error = error as NSError
        guard error.domain == BGTaskScheduler.errorDomain, let code = BGTaskScheduler.Error.Code(rawValue: error.code)
        else { return "\(error.domain) \(error.code)" }
        switch code {
        case .unavailable: return "unavailable"
        case .tooManyPendingTaskRequests: return "too_many_pending"
        case .notPermitted: return "not_permitted"
        case .immediateRunIneligible: return "immediate_run_ineligible"
        @unknown default: return "scheduler \(error.code)"
        }
    }
}

/// `BGTaskScheduler`, behind the protocol.
struct SystemTaskScheduler: TaskScheduling {
    func submit(_ ask: TaskAsk) async throws {
        let request: BGTaskRequest
        switch ask.kind {
        case .refresh:
            request = BGAppRefreshTaskRequest(identifier: ask.identifier)
        case .processing:
            let processing = BGProcessingTaskRequest(identifier: ask.identifier)
            processing.requiresExternalPower = ask.requiresPower
            processing.requiresNetworkConnectivity = ask.requiresNetwork
            request = processing
        }
        request.earliestBeginDate = ask.earliest
        try await BGTaskScheduler.shared.submitTaskRequest(request)
    }

    func cancel(identifier: String) async {
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: identifier)
    }

    func pending() async -> [TaskAsk] {
        await BGTaskScheduler.shared.pendingTaskRequests().compactMap { request in
            if let processing = request as? BGProcessingTaskRequest {
                return TaskAsk(
                    kind: .processing, earliest: processing.earliestBeginDate,
                    requiresPower: processing.requiresExternalPower,
                    requiresNetwork: processing.requiresNetworkConnectivity)
            }
            if request is BGAppRefreshTaskRequest {
                return TaskAsk(kind: .refresh, earliest: request.earliestBeginDate)
            }
            return nil
        }
    }
}

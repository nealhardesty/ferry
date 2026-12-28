import ActivityKit
import AppIntents
import Foundation
import Synchronization

/// The running sync on the Lock Screen and in the Dynamic Island
/// (SPEC §19.4, §21.5). Compiled into the app, which starts and updates
/// the activity, and into the widget extension, which draws it. The
/// extension holds no core: everything it shows arrives in `ContentState`.
///
/// It carries the sync's name, a phase and counts. Never a file name: a
/// Lock Screen is read by whoever picks the phone up (SPEC §21.4).
struct SyncActivityAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable, Sendable {
        enum Phase: String, Codable, Sendable {
            /// Comparing the two sides.
            case checking
            case copying
            // The ends, said honestly:
            case done
            case doneWithIssues
            /// Could not run or finish now; `detail` says what it waits for.
            case waiting
            case needsApproval
            case stopped
            case failed

            var isRunning: Bool { self == .checking || self == .copying }
        }

        var phase: Phase
        var filesDone: Int
        var filesTotal: Int
        /// Between 0 and 1 once there is a plan.
        var fraction: Double?
        var conflicts: Int
        /// A line in the app's words: what it waits for, or why it failed.
        var detail: String

        init(
            phase: Phase, filesDone: Int = 0, filesTotal: Int = 0, fraction: Double? = nil, conflicts: Int = 0,
            detail: String = ""
        ) {
            self.phase = phase
            self.filesDone = filesDone
            self.filesTotal = filesTotal
            self.fraction = fraction
            self.conflicts = conflicts
            self.detail = detail
        }
    }

    var syncId: Int64
    var name: String

    /// `ferry://sync/<id>`: where a tap goes (SPEC §21.3).
    var link: URL {
        var parts = URLComponents()
        parts.scheme = "ferry"
        parts.host = "sync"
        parts.path = "/\(syncId)"
        return parts.url ?? URL(fileURLWithPath: "/")
    }
}

/// Stop, on the Live Activity. A `LiveActivityIntent` runs in the app's
/// process, where the core is; in the widget extension the hook is empty
/// and nothing here is reached.
struct StopSyncIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Stop Sync"
    static let description = IntentDescription("Stops a sync that is running. What it has copied is kept.")
    static let isDiscoverable = false

    @Parameter(title: "Sync") var syncId: Int

    init() {}

    init(syncId: Int64) {
        self.syncId = Int(syncId)
    }

    func perform() async throws -> some IntentResult {
        await SyncActivityHooks.stop(Int64(syncId))
        return .result()
    }
}

/// What the app gives the activity's buttons to call.
enum SyncActivityHooks {
    private static let handler = Mutex<(@Sendable (Int64) async -> Void)?>(nil)

    static func onStop(_ stop: @escaping @Sendable (Int64) async -> Void) {
        handler.withLock { $0 = stop }
    }

    static func stop(_ syncId: Int64) async {
        let stop = handler.withLock { $0 }
        await stop?(syncId)
    }
}

/// The activity in words. Plain, so the app's tests read the same words
/// the Lock Screen shows.
struct SyncActivityWords {
    let state: SyncActivityAttributes.ContentState
    let isStale: Bool

    /// Still running, as far as anyone has said.
    private var running: Bool { state.phase.isRunning && !isStale }
    var canStop: Bool { running }
    var showsProgress: Bool { running }

    var symbol: String {
        if isStale && state.phase.isRunning { return "questionmark.circle" }
        switch state.phase {
        case .checking, .copying: return "arrow.triangle.2.circlepath"
        case .done: return "checkmark.circle.fill"
        case .doneWithIssues: return "exclamationmark.triangle.fill"
        case .waiting: return "hourglass"
        case .needsApproval: return "hand.raised.fill"
        case .stopped: return "stop.circle"
        case .failed: return "exclamationmark.octagon.fill"
        }
    }

    /// "12 of 40", or nothing while the sides are compared.
    var count: String {
        guard state.filesTotal > 0 else { return "" }
        return "\(state.filesDone) of \(state.filesTotal)"
    }

    /// The compact island: a percentage, or a mark for the end.
    var short: String {
        if running, let fraction = state.fraction { return "\(Int((fraction * 100).rounded()))%" }
        switch state.phase {
        case .checking, .copying: return isStale ? "?" : "…"
        case .done, .doneWithIssues: return "Done"
        case .waiting: return "Waits"
        case .needsApproval: return "Ask"
        case .stopped: return "Stopped"
        case .failed: return "Failed"
        }
    }

    var line: String {
        if isStale && state.phase.isRunning {
            // The app stopped saying anything: it was closed, or ended.
            return "Ferry stopped reporting. Open Ferry to see where this sync is."
        }
        switch state.phase {
        case .checking: return "Comparing the two folders"
        case .copying:
            return state.filesTotal > 0
                ? "Copying \(state.filesDone) of \(state.filesTotal) files" : "Copying"
        case .done:
            if state.filesDone == 0 { return "Already up to date" }
            return state.filesDone == 1 ? "Done: 1 file" : "Done: \(state.filesDone) files"
        case .doneWithIssues:
            return state.detail.isEmpty ? "Done, with problems to look at" : "Done, with problems: \(state.detail)"
        case .waiting:
            return state.detail.isEmpty ? "Waiting until it can run" : state.detail
        case .needsApproval:
            return "Needs approval before changing anything"
        case .stopped:
            return "Stopped. What was copied is kept"
        case .failed:
            return state.detail.isEmpty ? "Could not finish" : "Could not finish: \(state.detail)"
        }
    }
}

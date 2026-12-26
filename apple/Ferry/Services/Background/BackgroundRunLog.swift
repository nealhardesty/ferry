import FerryCore
import Foundation
import Synchronization

/// What woke Ferry (SPEC §15.1, §15.4).
enum WakeSource: String, Codable, Sendable, CaseIterable {
    /// The system's background refresh task: about 30 seconds.
    case refresh
    /// The system's background processing task: minutes, usually at night.
    case processing
    /// A Shortcuts action: Run Sync, or Run What Is Due.
    case shortcut
    /// Run Now on a notification.
    case notification
    /// Asked for by hand in Diagnostics, to see what a wake would do.
    case diagnostics

    /// What the core is told woke it.
    var kind: WakeKind {
        switch self {
        case .refresh: .backgroundRefresh
        case .processing, .diagnostics: .backgroundProcessing
        case .shortcut: .automation
        // Run Now is a person: the run's trigger is "by hand".
        case .notification: .timer
        }
    }

    /// How long the system is known to give, when it says: the refresh
    /// task's 30 seconds, less what is needed to finish (SPEC §15.1). For
    /// the others the system gives no figure; it says when the time is up,
    /// and the wake is cut off then.
    var allowance: Duration? {
        switch self {
        case .refresh, .notification: .seconds(25)
        case .processing, .shortcut, .diagnostics: nil
        }
    }
}

/// One wake, as Diagnostics › Background Runs shows it: when, what woke
/// Ferry, how long it had, what ran, what waited and why, and what Ferry
/// then asked the system for. This is the record the week-long gate of
/// phase 3 is read from, so it says only what happened.
///
/// It names syncs as the person named them, which the exported log never
/// does (SPEC §14.6): this file stays in Ferry's own support folder, is
/// shown on one screen, and is shared only if its reader chooses to.
struct WakeEntry: Codable, Equatable, Identifiable, Sendable {
    struct Device: Codable, Equatable, Sendable {
        var network: String
        /// Whether the Wi-Fi network's name could be read. Never the name.
        var wifiNamed: Bool
        var onPower: Bool
        var lowPower: Bool
        /// `nil`: no VPN interface was looked at.
        var tailscale: Bool?
    }

    struct Ran: Codable, Equatable, Sendable {
        var syncId: Int64
        var name: String
        var trigger: String
        /// `done`, `done_with_issues`, `waiting`, `stopped_by_guard`,
        /// `failed`; `nil` when the run never ended.
        var result: String?
        var detail: String?
        var errorCode: String?
        var cutOff: Bool
        var needsApproval: Bool
        var files: UInt64
        var bytes: UInt64
        var conflicts: UInt64
    }

    struct Waiting: Codable, Equatable, Sendable {
        var syncId: Int64
        var name: String
        /// A code of SPEC §16.3, or one of the core's own reasons
        /// (`handed_over`, `foreground_only`, `retry_later`, …).
        var reason: String
        var retryAtMs: Int64?
    }

    /// One request made of the system for a later wake.
    struct Asked: Codable, Equatable, Sendable {
        var identifier: String
        /// `nil`: as soon as the system allows.
        var earliestMs: Int64?
        var power: Bool
        var network: Bool
        /// Why the system refused the request, when it did.
        var error: String?
    }

    var id = UUID()
    var source: WakeSource
    var startedMs: Int64
    var endedMs: Int64
    /// The time Ferry knew it had, in seconds; `nil` when the system named none.
    var allowedSecs: Double?
    /// The system said the time was up before the work was.
    var expired = false
    /// A run was stopped, or not started, for lack of time.
    var cutOff = false
    var device: Device?
    var ran: [Ran] = []
    var waiting: [Waiting] = []
    var nextWakeMs: Int64?
    var wantsPower = false
    var wantsNetwork = false
    var asked: [Asked] = []
    /// Notifications posted from the core's notices.
    var notices = 0
    /// Files given to the system to transfer by itself (SPEC §15.5).
    var handedOver = 0
    /// Shared items filed from the inbox (SPEC §21.6).
    var filed = 0
    /// The code of what stopped the wake as a whole, when something did.
    var failure: String?

    var took: Double { Double(max(0, endedMs - startedMs)) / 1000 }
    /// Nothing was owed, nothing waited: the cheapest wake there is.
    var wasIdle: Bool { ran.isEmpty && waiting.isEmpty && failure == nil }
}

extension WakeEntry.Device {
    init(_ environment: DeviceEnvironment) {
        network = environment.network.code
        wifiNamed = environment.wifiName != nil
        onPower = environment.onPower
        lowPower = environment.lowPowerMode
        tailscale = Tailnet.isUp(environment)
    }
}

extension NetworkKind {
    var code: String {
        switch self {
        case .unknown: "unknown"
        case .offline: "offline"
        case .wifi: "wifi"
        case .cellular: "cellular"
        case .wired: "wired"
        case .other: "other"
        }
    }
}

extension RunResult {
    var code: String {
        switch self {
        case .done: "done"
        case .doneWithIssues: "done_with_issues"
        case .waiting: "waiting"
        case .stoppedByGuard: "stopped_by_guard"
        case .failed: "failed"
        }
    }
}

extension RunTrigger {
    var code: String {
        switch self {
        case .manual: "manual"
        case .onOpen: "on_open"
        case .onChange: "on_change"
        case .scheduled: "scheduled"
        case .automation: "automation"
        }
    }
}

/// The history of wakes: a small file in Ferry's support folder, newest
/// last, bounded. Written at the end of every wake, which may be the last
/// thing the process does before it is suspended, so each write is whole
/// (written beside and renamed).
final class BackgroundRunLog: Sendable {
    /// Enough for some weeks: a nightly processing task and a handful of
    /// refreshes a day.
    static let limit = 400

    static let shared = BackgroundRunLog(file: BackgroundRunLog.standardFile())

    private let file: URL?
    private let cache = Mutex<[WakeEntry]?>(nil)

    init(file: URL?) {
        self.file = file
    }

    static func standardFile(fileManager: FileManager = .default) -> URL? {
        guard
            let support = try? fileManager.url(
                for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        else { return nil }
        return support.appending(path: "Background/wakes.json")
    }

    /// Every wake kept, oldest first.
    func entries() -> [WakeEntry] {
        cache.withLock { cached in
            if let cached { return cached }
            let read = Self.read(file)
            cached = read
            return read
        }
    }

    func append(_ entry: WakeEntry) {
        let all = cache.withLock { cached -> [WakeEntry] in
            var all = cached ?? Self.read(file)
            all.append(entry)
            if all.count > Self.limit { all.removeFirst(all.count - Self.limit) }
            cached = all
            return all
        }
        Self.write(all, to: file)
    }

    func clear() {
        cache.withLock { $0 = [] }
        Self.write([], to: file)
    }

    private static func read(_ file: URL?) -> [WakeEntry] {
        guard let file, let data = try? Data(contentsOf: file) else { return [] }
        // A file from a build that kept another shape is started again
        // and never refused: it is a diary, not a record anything needs.
        return (try? JSONDecoder().decode([WakeEntry].self, from: data)) ?? []
    }

    private static func write(_ entries: [WakeEntry], to file: URL?) {
        guard let file, let data = try? JSONEncoder().encode(entries) else { return }
        try? FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? data.write(to: file, options: .atomic)
    }
}

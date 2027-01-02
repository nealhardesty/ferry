import FerryCore
import Foundation
import Observation
import Synchronization

/// Posts what the core has to say and keeps the overdue notices that are
/// set in advance (SPEC §21.4).
///
/// - **Notices** are drained from the core (`take_notices`), which hands
///   each over once, ever. One that cannot be shown (no permission) is
///   taken all the same: the sync's row says the same thing, and a stale
///   burst on the day permission is granted would help nobody.
/// - **Overdue** is the one notice the app posts without being woken: the
///   standing of a scheduled sync says when it will be overdue and under
///   which identifier, and a local notification is set for that moment and
///   replaced or withdrawn whenever the standing changes.
/// - **The badge** on Ferry's icon is the number of things that wait for a
///   decision: syncs that need approval, plus open conflicts.
struct Notifier: Sendable {
    let centre: any NotificationCentre
    let core: any CoreClient
    var problems = ToldProblems()

    static let overduePrefix = "overdue."
    static let overdueSetting = "sync.notify_overdue"
    static let failedSetting = "notify.run_failed"

    /// Takes every notice that waits and posts it. Answers how many were posted.
    @discardableResult
    func drain() async -> Int {
        let allowed = await centre.permission() == .allowed
        var posted = 0
        // The core hands over at most `limit` a call; a long absence can
        // leave more. Bounded all the same: a wake has other things to do.
        for _ in 0..<5 {
            guard let notices = try? await core.takeNotices(limit: 20), !notices.isEmpty else { break }
            guard allowed else { continue }
            let delivered = Set(await centre.deliveredIdentifiers())
            for record in notices {
                // The overdue notice set in advance has already rung under
                // this identifier: the core's own is the same notice, and
                // posting it would ring twice.
                if record.kind == .overdue, delivered.contains(record.identifier) { continue }
                await centre.add(NoticeWords.notice(for: record))
                posted += 1
            }
            if notices.count < 20 { break }
        }
        return posted
    }

    /// Brings the overdue notices and the badge in step with the syncs'
    /// standings. Cheap, and called whenever they may have changed.
    func refresh(standings: [SyncStanding], names: [Int64: String]) async {
        let allowed = await centre.permission() == .allowed
        let wantsOverdue = allowed ? await overdueWanted() : false
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)

        var wanted: [String: LocalNotice] = [:]
        if wantsOverdue {
            for standing in standings where standing.state != .off {
                guard let at = standing.overdueAtMs, at > nowMs,
                    let notice = NoticeWords.overdue(
                        standing: standing, name: names[standing.syncId] ?? String(localized: "A sync"))
                else { continue }
                wanted[notice.identifier] = notice
            }
        }
        let stale = await centre.pendingIdentifiers().filter {
            $0.hasPrefix(Self.overduePrefix) && wanted[$0] == nil
        }
        if !stale.isEmpty { await centre.removePending(stale) }
        for notice in wanted.values { await centre.add(notice) }

        // An overdue notice nobody acted on is withdrawn when the sync has
        // run: what it says is no longer true.
        let stillOverdue = Set(standings.filter(\.overdue).compactMap(\.overdueNotice))
        let settled = await centre.deliveredIdentifiers().filter {
            $0.hasPrefix(Self.overduePrefix) && !stillOverdue.contains($0)
        }
        if !settled.isEmpty { await centre.removeDelivered(settled) }

        if allowed {
            let approvals = standings.count { $0.state == .needsApproval }
            let conflicts = (try? await core.openConflictCount(syncId: nil)) ?? 0
            await centre.setBadge(approvals + Int(clamping: conflicts))
        }
    }

    /// Reads the standings and the names itself: for a wake, which has neither.
    func refresh() async {
        guard let standings = try? await core.syncStandings() else { return }
        let syncs = (try? await core.syncs()) ?? []
        let names = Dictionary(
            syncs.map { ($0.sync.id, $0.sync.settings.name) }, uniquingKeysWith: { first, _ in first })
        await refresh(standings: standings, names: names)
    }

    /// A run nobody watched left files undone (SPEC §21.4). The core has no
    /// notice for that, so it is said here: once, when it begins, and not
    /// again until a run has gone well.
    func finished(syncId: Int64, runId: Int64, result: RunResult) async {
        if result == .done {
            problems.settle(syncId)
            await centre.removeDelivered([NoticeWords.problemsIdentifier(syncId)])
            return
        }
        guard result == .doneWithIssues, await centre.permission() == .allowed, await wanted(Self.failedSetting),
            let run = try? await core.syncRun(id: runId), run.counts.failed > 0,
            [.scheduled, .onChange, .automation].contains(run.trigger),
            problems.claim(syncId)
        else { return }
        let sync = (try? await core.syncs())?.first { $0.sync.id == syncId }
        await centre.add(
            NoticeWords.problems(
                syncId: syncId, runId: runId, name: sync?.sync.settings.name ?? String(localized: "A sync"),
                files: run.counts.failed))
    }

    private func overdueWanted() async -> Bool { await wanted(Self.overdueSetting) }

    private func wanted(_ setting: String) async -> Bool {
        guard let json = try? await core.settingJSON(key: setting) else { return true }
        return json != "false"
    }
}

/// The syncs whose problems have been told and have not had a good run
/// since. Kept over a relaunch: most scheduled runs have one of their own.
final class ToldProblems: Sendable {
    private static let key = "notices.problems"
    private let kept: Bool
    private let told: Mutex<Set<Int64>>

    /// `kept: false` for a test, which leaves nothing behind.
    init(kept: Bool = true) {
        self.kept = kept
        let ids = kept ? UserDefaults.standard.array(forKey: Self.key) as? [NSNumber] ?? [] : []
        told = Mutex(Set(ids.map(\.int64Value)))
    }

    /// Whether they are to be told now. Asked twice, only the first is.
    func claim(_ syncId: Int64) -> Bool { change { $0.insert(syncId).inserted } }

    func settle(_ syncId: Int64) { _ = change { $0.remove(syncId) != nil } }

    private func change(_ body: (inout Set<Int64>) -> Bool) -> Bool {
        told.withLock { told in
            guard body(&told) else { return false }
            if kept { UserDefaults.standard.set(told.map { NSNumber(value: $0) }, forKey: Self.key) }
            return true
        }
    }
}

/// Where the app is asked to go from outside a screen: a notification, a
/// link, a Shortcuts action, the Live Activity.
enum AppDestination: Equatable, Sendable {
    case syncs
    case sync(Int64)
    /// Opens the sync and asks before running it: what a link may do.
    case askToRun(Int64)
    /// A stopped run's plan, with Approve.
    case preview(Int64)
    case conflicts(Int64?)
    case connection(Int64)
    case unlockVault(Int64)
    /// A repository that needs attention.
    case repository(Int64)
    /// A favourite folder, or any folder, in Browse.
    case folder(locationId: Int64, path: String)
    case backgroundRuns
    /// The Google Drive wizard, with a client ID that arrived from
    /// outside: a link, a QR code read by the Camera app, a file opened in
    /// Ferry or shared to it (SPEC §8.5). Shown there, never used unasked.
    case driveSetup(GoogleClientID)
    /// A backup was opened in Ferry from another app (SPEC §13): a copy of
    /// it, among the temporary files.
    case restore(URL)
    /// A file was opened in Ferry as a client ID and holds none.
    case noClientID
}

/// Carries a destination to the interface, which may not exist yet when it
/// arrives: a notification tapped while Ferry was not running is answered
/// before any view is made. `SyncsHost` takes it once the app is unlocked.
@MainActor
@Observable
final class AppRouter {
    static let shared = AppRouter()

    /// Whoever goes there sets it back to nil.
    var pending: AppDestination?

    func go(_ destination: AppDestination) {
        pending = destination
    }
}

/// What a tap on a notification, or on its button, asks for.
enum NoticeResponse: Equatable, Sendable {
    /// Run the sync now, without opening Ferry.
    case run(syncId: Int64)
    case go(AppDestination)

    /// `action`: the button's identifier, or `nil` for a tap on the
    /// notification itself.
    static func response(action: String?, userInfo: [AnyHashable: Any]) -> NoticeResponse? {
        func number(_ key: String) -> Int64? { (userInfo[key] as? String).flatMap(Int64.init) }
        let category = (userInfo["kind"] as? String).flatMap(NoticeCategory.init(rawValue:))
        let sync = number("sync")
        if action == NoticeAction.runNow.rawValue, let sync { return .run(syncId: sync) }
        if category == .repository { return number("repository").map { .go(.repository($0)) } }
        guard let category else { return sync.map { .go(.sync($0)) } }
        switch category {
        case .needsApproval:
            return sync.map { .go(.preview($0)) }
        case .conflict:
            return .go(.conflicts(sync))
        case .needsSignIn:
            if let connection = number("connection") { return .go(.connection(connection)) }
            return sync.map { .go(.sync($0)) }
        case .lockedVault:
            // Only the button unlocks; a tap shows the sync that waits.
            if action == NoticeAction.unlock.rawValue, let vault = number("vault") { return .go(.unlockVault(vault)) }
            return sync.map { .go(.sync($0)) }
        case .overdue, .runFailed, .runFinished, .repository:
            return sync.map { .go(.sync($0)) } ?? .go(.syncs)
        }
    }
}

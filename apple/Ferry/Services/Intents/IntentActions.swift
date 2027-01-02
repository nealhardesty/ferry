import FerryCore
import Foundation

/// How a Run Sync action ended, for a shortcut to branch on (SPEC §21.1).
enum RunOutcomeKind: String, Sendable, CaseIterable {
    case ran
    case nothingToDo
    case waiting
    case needsApproval
    case failed
}

/// What Run Sync gives back.
struct RunSummary: Equatable, Sendable {
    var outcome: RunOutcomeKind
    var name: String
    /// A code: what it waits for, the guards that stopped it, or the error.
    var reason: String = ""
    var files: Int = 0
    var conflicts: Int = 0
    var hadIssues = false

    /// One sentence, for Siri to say and Shortcuts to show.
    var sentence: String {
        switch outcome {
        case .ran:
            var text = SyncFormat.inflected("“\(name)” synced ^[\(files) file](inflect: true).")
            if conflicts > 0 {
                text += " " + SyncFormat.inflected("^[\(conflicts) conflict](inflect: true) to resolve.")
            }
            if hadIssues { text += " " + String(localized: "Some files could not be copied.") }
            return text
        case .nothingToDo:
            return String(localized: "“\(name)” was already up to date.")
        case .waiting:
            return String(localized: "“\(name)” could not run now: \(String(localized: SyncWaiting.words(reason))).")
        case .needsApproval:
            return String(localized: "“\(name)” stopped before changing anything. Open Ferry to review the changes.")
        case .failed:
            return String(localized: "“\(name)” could not finish (\(reason)).")
        }
    }
}

/// What Run What Is Due gives back.
struct DueSummary: Equatable, Sendable {
    var ran: Int
    var waiting: Int
    var failed: Int
    var needApproval: Int

    var sentence: String {
        if ran + waiting == 0 { return String(localized: "Nothing was due.") }
        var parts = [SyncFormat.inflected("^[\(ran) sync](inflect: true) ran")]
        if waiting > 0 { parts.append(SyncFormat.inflected("^[\(waiting) sync](inflect: true) had to wait")) }
        if needApproval > 0 {
            parts.append(SyncFormat.inflected("^[\(needApproval) sync](inflect: true) waiting for approval"))
        }
        if failed > 0 { parts.append(SyncFormat.inflected("^[\(failed) sync](inflect: true) failed")) }
        return parts.joined(separator: ", ") + "."
    }
}

/// Where a sync stands, for Get Sync Status.
struct StatusSummary: Equatable, Sendable {
    var name: String
    /// `off`, `running`, `needs_approval`, `waiting`, `overdue`, `due`,
    /// `failed`, `issues`, `up_to_date`, `not_run_yet`.
    var state: String
    var stateWords: String
    var lastRun: Date?
    var lastResult: String
    var nextRun: Date?
    var conflicts: Int
    var issues: Int

    var sentence: String {
        var text = "“\(name)”: \(stateWords)."
        if let lastRun {
            text += " " + String(localized: "Last run \(lastRun.formatted(date: .abbreviated, time: .shortened)).")
        }
        if let nextRun, nextRun > Date() {
            text += " " + String(localized: "Next run \(nextRun.formatted(date: .abbreviated, time: .shortened)).")
        }
        return text
    }
}

/// What the Shortcuts actions do, apart from App Intents itself: plain
/// functions over the core's protocol and a wake's record, so each is
/// tested without the system (SPEC §21.1).
enum IntentActions {
    /// Reads a wake's record as the answer to "run this one sync".
    static func runSummary(of entry: WakeEntry, syncId: Int64, name: String) -> RunSummary {
        var summary = RunSummary(outcome: .failed, name: name)
        if let failure = entry.failure {
            summary.reason = failure
            return summary
        }
        if let ran = entry.ran.first(where: { $0.syncId == syncId }) {
            summary.files = Int(clamping: ran.files)
            summary.conflicts = Int(clamping: ran.conflicts)
            summary.hadIssues = ran.result == "done_with_issues"
            switch ran.result {
            case "done", "done_with_issues":
                let moved = ran.files > 0 || ran.conflicts > 0 || summary.hadIssues
                summary.outcome = moved ? .ran : .nothingToDo
            case "stopped_by_guard":
                summary.outcome = .needsApproval
                summary.reason = ran.detail ?? ""
            case "waiting":
                summary.outcome = .waiting
                summary.reason = ran.detail ?? ""
            case "failed":
                summary.outcome = .failed
                summary.reason = ran.errorCode ?? "unknown"
            default:
                // The run was cut off before it ended: it carries on at
                // the next wake (SPEC §15.4).
                summary.outcome = .waiting
                summary.reason = "out_of_time"
            }
            if ran.needsApproval { summary.outcome = .needsApproval }
            return summary
        }
        if let waiting = entry.waiting.first(where: { $0.syncId == syncId }) {
            summary.outcome = waiting.reason == "needs_approval" ? .needsApproval : .waiting
            summary.reason = waiting.reason
            return summary
        }
        summary.reason = "sync.not_run"
        return summary
    }

    static func dueSummary(of entry: WakeEntry) -> DueSummary {
        DueSummary(
            ran: entry.ran.filter { ["done", "done_with_issues"].contains($0.result ?? "") }.count,
            waiting: entry.waiting.count + entry.ran.filter { $0.result == "waiting" || $0.result == nil }.count,
            failed: entry.ran.filter { $0.result == "failed" }.count,
            needApproval: entry.ran.filter { $0.result == "stopped_by_guard" }.count)
    }

    /// A sync's state in the words its row uses. No file name: this is
    /// answered with the app locked (SPEC §14.3).
    static func status(of sync: SyncOverview, standing: SyncStanding?) -> StatusSummary {
        let name = sync.sync.settings.name
        let last = sync.lastRun
        var state = "not_run_yet"
        var words = String(localized: "Not run yet")
        func set(_ code: String, _ text: String) {
            state = code
            words = text
        }
        if !sync.sync.settings.enabled {
            set("off", String(localized: "Off"))
        } else if sync.running || standing?.state == .running {
            set("running", String(localized: "Syncing"))
        } else if standing?.state == .needsApproval || last?.result == .stoppedByGuard {
            set("needs_approval", String(localized: "Needs approval"))
        } else if standing?.state == .overdue || (standing?.state == .waiting && standing?.overdue == true) {
            let waits = standing?.waitingFor.map { String(localized: SyncWaiting.words($0)) }
            set("overdue", waits.map { String(localized: "Overdue, \($0)") } ?? String(localized: "Overdue"))
        } else if standing?.state == .waiting {
            set("waiting", String(localized: SyncWaiting.words(standing?.waitingFor)))
        } else if standing?.state == .due {
            set("due", String(localized: "Due"))
        } else if let result = last?.result {
            switch result {
            case .done:
                if sync.openConflicts > 0 || sync.issues > 0 {
                    set("issues", String(localized: "Done, with problems"))
                } else {
                    set("up_to_date", String(localized: "Up to date"))
                }
            case .doneWithIssues: set("issues", String(localized: "Done, with problems"))
            case .waiting: set("waiting", String(localized: SyncWaiting.words(last?.detail)))
            case .stoppedByGuard: set("needs_approval", String(localized: "Needs approval"))
            case .failed: set("failed", String(localized: "Could not run"))
            }
        }
        return StatusSummary(
            name: name, state: state, stateWords: words,
            lastRun: (last?.endedMs ?? last?.startedMs).map { SyncFormat.date($0) },
            lastResult: last?.result.map { $0.code } ?? "",
            nextRun: standing?.nextRunMs.map { SyncFormat.date($0) },
            conflicts: Int(clamping: sync.openConflicts), issues: Int(clamping: sync.issues))
    }

    /// Puts files in the inbox with where they go, then files them if the
    /// core can (SPEC §21.6): the same road the share extension takes.
    /// Returns how many were taken.
    static func save(
        files: [(name: String, data: Data)], to favourite: FavouritePlace, core: any CoreClient,
        container: URL? = ShareInbox.container()
    ) async throws -> Int {
        guard let container else {
            throw FerryError.Internal(
                detail: ErrorDetail(
                    code: "share.no_container", retryable: false, path: nil,
                    message: "This build has no shared container to put files in."))
        }
        // Without the number it is taken for the first place: then the app asks.
        let place = try? await core.locations().first { $0.id == favourite.locationId }?.placeNumber
        var draft = try ShareInbox.begin(in: container)
        do {
            for file in files { try draft.add(data: file.data, named: file.name) }
            try ShareInbox.seal(
                draft,
                destination: ShareInbox.Destination(
                    locationId: favourite.locationId, path: favourite.path, label: favourite.name, place: place),
                in: container)
        } catch {
            ShareInbox.abandon(draft)
            throw error
        }
        // Filed now when the core is running and the place is not a
        // vault; otherwise it waits in the inbox for the app.
        _ = await ShareInboxFiler.fileDecided(core: core, container: container)
        return files.count
    }
}

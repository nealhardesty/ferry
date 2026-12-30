import FerryCore
import Foundation

/// The kinds of notification Ferry posts (SPEC §21.4), each with the one
/// button its table gives it. The raw value is the system's category
/// identifier.
enum NoticeCategory: String, Sendable, CaseIterable {
    case overdue = "ferry.overdue"
    case needsApproval = "ferry.needs-approval"
    case conflict = "ferry.conflict"
    case runFailed = "ferry.run-failed"
    case needsSignIn = "ferry.needs-sign-in"
    case lockedVault = "ferry.locked-vault"
    case runFinished = "ferry.run-finished"
    case repository = "ferry.repository"

    /// The button, when there is one.
    var action: NoticeAction? {
        switch self {
        case .overdue: .runNow
        case .needsApproval, .conflict, .repository: .review
        case .runFailed, .needsSignIn: .open
        case .lockedVault: .unlock
        case .runFinished: nil
        }
    }
}

/// A notification's button. The raw value is the action's identifier.
enum NoticeAction: String, Sendable, CaseIterable {
    /// Runs the sync without opening Ferry.
    case runNow = "ferry.action.run-now"
    case review = "ferry.action.review"
    case open = "ferry.action.open"
    case unlock = "ferry.action.unlock"

    var title: String {
        switch self {
        case .runNow: String(localized: "Sync Now")
        case .review: String(localized: "Review")
        case .open: String(localized: "Open")
        case .unlock: String(localized: "Unlock")
        }
    }

    /// Whether the button brings Ferry to the front. Run Now does not: a
    /// scheduled sync runs behind the lock screen anyway (SPEC §14.3).
    var opensApp: Bool { self != .runNow }
}

/// A notification as Ferry hands it to the system: plain values, made by
/// `NoticeWords` and nowhere else, so that what a notification can say is
/// in one tested place.
struct LocalNotice: Equatable, Sendable {
    /// The core's stable identifier (`<kind>.<subject>`): the system
    /// replaces a notification with the same one and never repeats it.
    var identifier: String
    var title: String
    var body: String
    var category: NoticeCategory
    /// What the notification is about, for its buttons and for a tap.
    var syncId: Int64?
    var runId: Int64?
    var connectionId: Int64?
    var vaultId: Int64?
    var repositoryId: Int64?
    /// `nil`: now. A date: the overdue notice, set in advance.
    var fireAt: Date?

    /// Notifications of one sync are kept together by the system.
    var thread: String? { syncId.map { "sync.\($0)" } }

    var userInfo: [String: String] {
        var info: [String: String] = ["kind": category.rawValue]
        if let syncId { info["sync"] = String(syncId) }
        if let runId { info["run"] = String(runId) }
        if let connectionId { info["connection"] = String(connectionId) }
        if let vaultId { info["vault"] = String(vaultId) }
        if let repositoryId { info["repository"] = String(repositoryId) }
        return info
    }
}

/// The words of every notification (SPEC §21.4, §22.4). The core decides
/// that there is something to say; the app owns how it is said.
///
/// **No file name is ever in one**, from a vault or otherwise: a notice
/// carries none, and nothing here looks one up.
enum NoticeWords {
    static func notice(for record: NoticeRecord) -> LocalNotice {
        let name = record.syncName ?? String(localized: "A sync")
        var title: String
        var body: String
        let category: NoticeCategory
        switch record.kind {
        case .overdue:
            category = .overdue
            (title, body) = overdue(name: name, waitingFor: record.detail)
        case .needsApproval:
            category = .needsApproval
            title = String(localized: "“\(name)” needs approval")
            body = approval(guards: record.detail)
        case .conflict:
            category = .conflict
            title = SyncFormat.inflected("“\(name)” has ^[\(record.count) conflict](inflect: true)")
            body = String(
                localized: "The same file changed in both folders. Both versions are kept until you choose.")
        case .runFailed:
            category = .runFailed
            title = String(localized: "“\(name)” could not run")
            body =
                record.detail.flatMap { errorWords(code: $0) }
                ?? String(localized: "Open Ferry to see what went wrong. Nothing was lost.")
        case .needsSignIn:
            category = .needsSignIn
            title = String(localized: "“\(name)” needs you to sign in again")
            body = String(localized: "The account's sign-in was refused, so the sync is not running.")
        case .lockedVault:
            category = .lockedVault
            title = String(localized: "“\(name)” is waiting for a vault")
            body = String(localized: "Unlock the vault and it runs. Nothing is wrong.")
        case .repoAttention:
            // A repository that syncs by itself and could not (SPEC §11.2).
            category = .repository
            title = String(localized: "“\(record.repoName ?? String(localized: "A repository"))” needs attention")
            body =
                record.detail == GitCode.conflict
                ? String(localized: "You and somebody else changed the same files. Nothing was pushed or lost.")
                : record.detail.flatMap { errorWords(code: $0) }
                    ?? String(localized: "It could not sync. Nothing was pushed or lost.")
        case .runFinished:
            category = .runFinished
            title = String(localized: "“\(name)” finished")
            body = SyncFormat.inflected("^[\(record.count) file](inflect: true) moved.")
        }
        return LocalNotice(
            identifier: record.identifier, title: title, body: body, category: category, syncId: record.syncId,
            runId: record.runId, connectionId: record.connectionId, vaultId: record.vaultId,
            repositoryId: record.repoId, fireAt: nil)
    }

    static func problemsIdentifier(_ syncId: Int64) -> String { "run_problems.sync:\(syncId)" }

    /// A background run that ended with files left undone.
    static func problems(syncId: Int64, runId: Int64, name: String, files: UInt64) -> LocalNotice {
        LocalNotice(
            identifier: problemsIdentifier(syncId), title: String(localized: "“\(name)” finished with problems"),
            body: SyncFormat.inflected("^[\(files) file](inflect: true) could not be synced. The rest is done."),
            category: .runFailed, syncId: syncId, runId: runId, connectionId: nil, vaultId: nil, repositoryId: nil,
            fireAt: nil)
    }

    /// The overdue notice a sync's standing lets the app set in advance
    /// (SPEC §21.4): the same identifier and the same words as the one the
    /// core raises when it is running at that moment, so the system shows one.
    static func overdue(standing: SyncStanding, name: String) -> LocalNotice? {
        guard let at = standing.overdueAtMs, let identifier = standing.overdueNotice else { return nil }
        let (title, body) = overdue(name: name, waitingFor: standing.waitingFor)
        return LocalNotice(
            identifier: identifier, title: title, body: body, category: .overdue, syncId: standing.syncId,
            runId: nil, connectionId: nil, vaultId: nil, repositoryId: nil,
            fireAt: Date(timeIntervalSince1970: Double(at) / 1000))
    }

    /// "Overdue, waiting for power" tells the truth where "Overdue" alone
    /// would blame the system (SPEC §5.7).
    static func overdue(name: String, waitingFor: String?) -> (title: String, body: String) {
        let title = String(localized: "“\(name)” is overdue")
        guard let waitingFor, !waitingFor.isEmpty else {
            return (
                title,
                String(localized: "iOS has not given Ferry time to run it. Use Sync Now, or open Ferry.")
            )
        }
        let reason = String(localized: SyncWaiting.words(waitingFor))
        return (title, String(localized: "\(reason). Sync Now tries anyway, or open Ferry."))
    }

    /// Why a run stopped to ask, from the guards' codes with commas between.
    static func approval(guards: String?) -> String {
        let codes = (guards ?? "").split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
        let nothing = String(localized: "Nothing has been changed.")
        if codes.contains("too_many_deletes") {
            return String(localized: "It would remove many files, so it needs approval. \(nothing)")
        }
        if codes.contains("empty_side") {
            return String(localized: "A folder that held files is empty, so it needs approval. \(nothing)")
        }
        if codes.contains("identity") {
            return String(localized: "A folder may not be the one it was, so it needs approval. \(nothing)")
        }
        if codes.contains("no_space") {
            return String(localized: "There is not enough room for this run. \(nothing)")
        }
        if codes.contains("first_run_conflicts") {
            return String(
                localized: "Some files are different in its two folders, so its first run needs approval. \(nothing)")
        }
        if codes.contains("unrelated_folders") {
            return String(
                localized: "Its two folders have nothing in common, so it asks before merging them. \(nothing)")
        }
        if codes.contains("first_run") {
            return String(localized: "Its first run is ready to review. A first run never deletes. \(nothing)")
        }
        if codes.contains("needs_preview") {
            return String(localized: "The sync was changed, so it shows its changes first. \(nothing)")
        }
        return String(localized: "Ferry changed nothing and needs approval.")
    }
}

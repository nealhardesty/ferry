import FerryCore
import SwiftUI

/// Syncs in words (SPEC §22.4). The two sides are named by what they are,
/// "iPhone" and "Home Server", never hub and target; a waiting sync is never
/// described as failed; and every code the core gives has a sentence here,
/// with the code itself kept for Details.

/// The names of the two sides of one pair, as the user knows them.
struct SideNames: Equatable, Sendable {
    var hub: String
    var target: String

    func name(_ side: SyncSide) -> String {
        side == .hub ? hub : target
    }

    func other(_ side: SyncSide) -> String {
        side == .hub ? target : hub
    }
}

extension SyncMode {
    var title: LocalizedStringResource {
        switch self {
        case .twoWay: "Two-way"
        case .mirror: "Mirror"
        case .addOnly: "Add only"
        }
    }

    var symbol: String {
        switch self {
        case .twoWay: "arrow.left.arrow.right"
        case .mirror: "arrow.right.to.line"
        case .addOnly: "plus.square.on.square"
        }
    }

    /// What the mode does, in one sentence (SPEC §5.1).
    var blurb: LocalizedStringResource {
        switch self {
        case .twoWay: "A change in either folder is copied to the other."
        case .mirror: "The other folder becomes a copy of the first. Nothing is copied back."
        case .addOnly: "New and changed files are copied. Nothing is ever deleted."
        }
    }

    /// What the mode does with a deletion: the question people ask first.
    var deletionLine: LocalizedStringResource {
        switch self {
        case .twoWay: "Delete a file in one folder and it goes to trash in the other."
        case .mirror: "Delete a file in the first folder and its copy goes to trash. Delete the copy and it comes back."
        case .addOnly: "Delete a file in either folder and nothing happens to the other."
        }
    }
}

extension ConflictRule {
    var title: LocalizedStringResource {
        switch self {
        case .keepBoth: "Keep both versions"
        case .newestWins: "Keep the newer version"
        case .hubWins: "Keep the first folder's version"
        case .targetWins: "Keep the other folder's version"
        }
    }

    /// The rule's name with the sides named (SPEC §6.7).
    func title(_ names: SideNames) -> String {
        switch self {
        case .keepBoth: String(localized: "Keep both versions")
        case .newestWins: String(localized: "Keep the newer version")
        case .hubWins: String(localized: "Keep the version in \(names.hub)")
        case .targetWins: String(localized: "Keep the version in \(names.target)")
        }
    }

    var blurb: LocalizedStringResource {
        switch self {
        case .keepBoth: "Both versions stay, one under a name that says it is a conflict copy. Nothing is lost."
        case .newestWins: "The version changed last stays. The other goes to trash."
        case .hubWins, .targetWins: "That folder's version stays. The other goes to trash."
        }
    }
}

extension RunTrigger {
    var title: LocalizedStringResource {
        switch self {
        case .manual: "Started by hand"
        case .onOpen: "Started when Ferry opened"
        case .onChange: "Started by a change"
        case .scheduled: "Started on schedule"
        case .automation: "Started by an automation"
        }
    }
}

/// Why a run is waiting (SPEC §16.3): the unmet condition, named.
enum SyncWaiting {
    /// The first code in a run's or a pair's detail. The core writes the
    /// code first, sometimes with more after it.
    static func code(in detail: String?) -> String {
        guard let detail else { return "" }
        let end = detail.firstIndex { !($0.isLetter || $0 == "_") } ?? detail.endIndex
        return String(detail[..<end]).lowercased()
    }

    /// A side is a vault unlocked to skip the entries it cannot read
    /// (`locked.skipping_unreadable:hub` or `:target`). Such a vault shows
    /// less than it holds, so nothing syncs through it: what is hidden
    /// would be taken for deleted.
    static func isSkipping(_ detail: String?) -> Bool {
        detail?.lowercased().hasPrefix("locked.skipping_unreadable") ?? false
    }

    static func words(_ detail: String?) -> LocalizedStringResource {
        if isSkipping(detail) { return "Waiting for a vault to be unlocked without skipping" }
        return switch code(in: detail) {
        case "locked": "Waiting for a vault to be unlocked"
        case "offline": "Waiting for a network"
        case "not_on_wifi": "Waiting for Wi-Fi"
        case "wrong_wifi": "Waiting for one of its Wi-Fi networks"
        case "not_charging": "Waiting for power"
        case "no_tailscale": "Waiting for Tailscale"
        case "tailscale_off": "Tailscale is off"
        case "low_power": "Waiting for Low Power Mode to end"
        case "unreachable": "Waiting for the server to answer"
        case "folder_not_picked": "Waiting for its folder to be chosen"
        case "out_of_time": "Paused, continues later"
        case "handed_over": "iOS is finishing its transfers"
        case "retry_later": "Waiting to try again"
        case "foreground_only": "Waiting for Ferry to be opened"
        case "needs_approval": "Needs approval"
        case "running": "Already running"
        case "cancelled": "Stopped before it started"
        case "due": "Due"
        default: "Waiting until it can run"
        }
    }

    static func symbol(_ detail: String?) -> String {
        if isSkipping(detail) { return "eye.slash" }
        return switch code(in: detail) {
        case "locked": "lock"
        case "offline", "unreachable": "wifi.slash"
        case "folder_not_picked": "folder.badge.questionmark"
        case "not_on_wifi", "wrong_wifi": "wifi.exclamationmark"
        case "not_charging": "battery.25percent"
        case "no_tailscale", "tailscale_off": "network.slash"
        case "low_power": "battery.25percent"
        case "out_of_time": "pause.circle"
        case "handed_over": "arrow.up.arrow.down.circle"
        case "foreground_only": "iphone"
        case "needs_approval": "hand.raised"
        default: "hourglass"
        }
    }

    static func advice(_ detail: String?) -> LocalizedStringResource {
        if isSkipping(detail) {
            return
                "The vault is unlocked skipping damaged files. Lock it and unlock it without skipping, and the sync runs. Nothing was changed."
        }
        return switch code(in: detail) {
        case "locked": "Unlock the vault and it runs. Nothing is wrong."
        case "offline", "unreachable": "It runs when the other folder can be reached. Nothing is wrong."
        case "folder_not_picked":
            "It came from a backup, and one of its folders was not chosen on this device yet. Choose it and the sync runs."
        case "wrong_wifi":
            "It runs on the Wi-Fi networks named in its conditions. A network whose name Ferry cannot read is not one of them."
        case "tailscale_off":
            "Its server is reached through Tailscale, and Tailscale is not connected. Connect it and the sync runs. Nothing is wrong."
        case "out_of_time":
            "iOS gave Ferry a limited time and it ran out. What was copied is kept, and the run continues from there the next time Ferry is given time, or now with Sync Now."
        case "handed_over":
            "Ferry gave this sync's new files to iOS, which uploads them while Ferry is closed. The sync runs again when they are uploaded. Sync Now takes them back and runs at once."
        case "retry_later": "The last try could not finish. Ferry tries again by itself, a little later each time."
        case "foreground_only":
            "This sync cannot run while Ferry is closed. It runs when you open Ferry, or when you start it by hand."
        default: "It runs when that changes, or when you start it by hand. Nothing is wrong."
        }
    }

    /// The side a reason names after its colon (`unreachable:hub`), if any.
    static func side(in detail: String?) -> SyncSide? {
        guard let detail, let colon = detail.firstIndex(of: ":") else { return nil }
        let rest = detail[detail.index(after: colon)...].lowercased()
        if rest.hasPrefix("hub") { return .hub }
        if rest.hasPrefix("target") { return .target }
        return nil
    }
}

extension SyncGuard {
    var title: LocalizedStringResource {
        switch code {
        case "first_run": "This sync reviews its first run"
        case "first_run_conflicts": "The two folders are different"
        case "unrelated_folders": "These folders have nothing in common"
        case "needs_preview": "The sync changed"
        case "too_many_deletes": "Many files would be removed"
        case "empty_side": "A folder is unexpectedly empty"
        case "identity": "This may not be the same folder"
        case "no_space": "Not enough room"
        default: "Needs approval"
        }
    }

    var symbol: String {
        switch code {
        case "first_run": "sparkles"
        case "first_run_conflicts": "arrow.triangle.branch"
        case "unrelated_folders": "rectangle.2.swap"
        case "needs_preview": "slider.horizontal.3"
        case "too_many_deletes": "trash"
        case "empty_side": "questionmark.folder"
        case "identity": "person.crop.circle.badge.questionmark"
        case "no_space": "externaldrive.badge.exclamationmark"
        default: "hand.raised"
        }
    }

    /// The guard in a sentence, with the side named (SPEC §6.9).
    func sentence(_ names: SideNames) -> String {
        let where_ = side.map(names.name) ?? names.target
        switch code {
        case "first_run":
            return String(
                localized:
                    "This sync is set to show its first run before it applies. The run deletes nothing in either folder: files are matched and copied, never removed."
            )
        case "first_run_conflicts":
            let count = conflicts ?? 0
            return SyncFormat.inflected(
                "^[\(count) file](inflect: true) in \(names.hub) and \(names.target): each is different in the two, or is in \(names.target) alone where a mirror would not keep it. Ferry cannot know which is right, so it asks before it starts. Nothing is deleted either way, and each is listed below."
            )
        case "unrelated_folders":
            return SyncFormat.inflected(
                "No file is in both \(names.hub) and \(names.target). Going on merges the two: ^[\(toTarget ?? 0) file](inflect: true) would be copied to \(names.target) and ^[\(toHub ?? 0) file](inflect: true) to \(names.hub). If one of them is the wrong folder, go back."
            )
        case "needs_preview":
            return String(
                localized: "The sync was changed since it last ran, so it shows its changes before it goes on.")
        case "too_many_deletes":
            return String(
                localized:
                    "This run would move \(removes ?? 0) of the \(files ?? 0) files in \(where_) to trash. That is more than the \(Int(percent ?? 0))% this sync may remove without asking."
            )
        case "empty_side":
            return String(
                localized:
                    "\(where_) is empty, and it held files last time. It may be unmounted, or not the folder it was. Going on would treat every file as deleted."
            )
        case "identity":
            return String(
                localized:
                    "\(where_) may not be the folder this sync used before: the file Ferry left in it is missing. If you go on, Ferry treats this as a first run: it matches what is the same and deletes nothing."
            )
        case "no_space":
            let need = (needed ?? 0).formatted(.byteCount(style: .file))
            let free = (available ?? 0).formatted(.byteCount(style: .file))
            return String(localized: "\(where_) needs \(need) for this run and has \(free) free.")
        default:
            return message
        }
    }
}

extension SyncAction {
    var symbol: String {
        switch self {
        case .copy: "arrow.right.circle"
        case .trash: "trash"
        case .delete: "xmark.bin"
        case .rename: "pencil"
        case .createDir: "folder.badge.plus"
        case .removeDir: "folder.badge.minus"
        case .record: "checkmark.circle"
        case .forget: "minus.circle"
        case .conflict: "exclamationmark.triangle"
        case .skip: "forward"
        }
    }

    /// The action as a filter names it.
    var filterTitle: LocalizedStringResource {
        switch self {
        case .copy: "Copies"
        case .trash: "To trash"
        case .delete: "Deletions"
        case .rename: "Renames"
        case .createDir: "New folders"
        case .removeDir: "Removed folders"
        case .record: "Already the same"
        case .forget: "No longer synced"
        case .conflict: "Conflicts"
        case .skip: "Skipped"
        }
    }

    /// What is done, with the side written to named: "Copy to NAS".
    func words(side: SyncSide?, _ names: SideNames) -> String {
        let place = side.map(names.name)
        switch self {
        case .copy: return place.map { String(localized: "Copy to \($0)") } ?? String(localized: "Copy")
        case .trash:
            return place.map { String(localized: "Move to trash in \($0)") } ?? String(localized: "Move to trash")
        case .delete: return place.map { String(localized: "Delete from \($0)") } ?? String(localized: "Delete")
        case .rename: return place.map { String(localized: "Rename in \($0)") } ?? String(localized: "Rename")
        case .createDir:
            return place.map { String(localized: "New folder in \($0)") } ?? String(localized: "New folder")
        case .removeDir:
            return place.map { String(localized: "Remove the empty folder in \($0)") }
                ?? String(localized: "Remove the empty folder")
        case .record: return String(localized: "Nothing to copy")
        case .forget: return String(localized: "Stop syncing it")
        case .conflict: return String(localized: "Conflict")
        case .skip: return String(localized: "Skip")
        }
    }
}

/// Why a plan does what it does to one item, from the planner's code.
enum SyncReason {
    static func words(code: String, fallback: String, _ names: SideNames) -> String {
        let hub = names.hub
        let target = names.target
        switch code {
        case "new_on_hub": return String(localized: "New in \(hub)")
        case "changed_on_hub": return String(localized: "Changed in \(hub)")
        case "new_on_target": return String(localized: "New in \(target)")
        case "changed_on_target": return String(localized: "Changed in \(target)")
        case "deleted_on_hub": return String(localized: "Deleted in \(hub), unchanged in \(target)")
        case "deleted_on_target": return String(localized: "Deleted in \(target), unchanged in \(hub)")
        case "missing_on_target": return String(localized: "Deleted in \(target); this sync puts it back")
        case "mirror_restores":
            return String(localized: "Changed in \(target); a mirror restores the version from \(hub)")
        case "change_beats_delete":
            return String(localized: "Changed in one folder and deleted in the other: the changed file is kept")
        case "same_content": return String(localized: "Changed in both folders to the same content")
        case "already_in_sync": return String(localized: "Already the same in both folders")
        case "gone_from_both": return String(localized: "Gone from both folders")
        case "let_go":
            return String(localized: "Deleted in \(hub); the copy in \(target) stays and is no longer tracked")
        case "hub_wins_in_mirror":
            return String(localized: "Changed in both folders; a mirror keeps the version from \(hub)")
        case "both_changed": return String(localized: "Changed in both folders, differently")
        case "conflict_copy":
            return String(localized: "The version from \(target), kept beside the other as a conflict copy")
        case "conflict_hub_version": return String(localized: "The version from \(hub) of a file in conflict")
        case "rule_hub_wins":
            return String(localized: "Changed in both folders; this sync's rule keeps the version from \(hub)")
        case "rule_target_wins":
            return String(localized: "Changed in both folders; this sync's rule keeps the version from \(target)")
        case "rule_newest_wins":
            return String(localized: "Changed in both folders; this sync's rule keeps the newer one")
        case "unknown_in_mirror": return String(localized: "\(target) holds a file Ferry never put there. It is kept")
        case "empty_replacement":
            return String(localized: "An empty file would replace one with content. Nothing is replaced")
        case "type_changed": return String(localized: "A file in one folder, a folder in the other")
        case "replaced_by_folder": return String(localized: "A file was replaced by a folder of the same name")
        case "replaced_by_file": return String(localized: "A folder was replaced by a file of the same name")
        case "renamed_on_hub": return String(localized: "Renamed or moved in \(hub)")
        case "renamed_on_target": return String(localized: "Renamed or moved in \(target)")
        case "new_folder": return String(localized: "A new folder")
        case "folder_deleted": return String(localized: "The folder was deleted in the other folder and is empty here")
        case "link": return String(localized: "A link: not followed and not copied")
        case "name_not_allowed": return String(localized: "The other folder cannot hold a file with this name")
        case "read_only": return String(localized: "The other folder cannot be written to")
        case "exclusion_removed": return String(localized: "Not synced; its copy is being removed")
        default: return fallback
        }
    }

    /// Why an item failed or was skipped. The code stays visible beside
    /// the words.
    ///
    /// The app has words of its own for the few codes that are about a sync
    /// and not about a store. For every other code the words are the
    /// core's: the message it recorded with the item, or what its table
    /// says for the code (`errorWords`, ARCHITECTURE §5.1.1). The app does
    /// not guess at a code it has no words for.
    static func failure(code: String?, message: String? = nil) -> String {
        switch code {
        case nil: return message ?? String(localized: "No reason was recorded")
        case "cancelled": return String(localized: "The run was stopped before this file")
        case "name_not_allowed": return String(localized: "The other folder cannot hold a file with this name")
        case "link": return String(localized: "A link: not followed and not copied")
        case "read_only": return String(localized: "The other folder cannot be written to")
        case "too_long": return String(localized: "The path is longer than the other folder allows")
        case "case_clash": return String(localized: "Another file differs from this one only by capital letters")
        case let code?:
            if let message, !message.isEmpty { return message }
            return errorWords(code: code) ?? String(localized: "This file could not be copied")
        }
    }
}

extension ConflictKind {
    var title: LocalizedStringResource {
        switch self {
        case .bothChanged: "Changed in both folders"
        case .unknownInMirror: "A file Ferry did not put there"
        case .emptyReplacement: "An empty file would replace this"
        case .typeChanged: "A file in one folder, a folder in the other"
        }
    }

    func explanation(_ names: SideNames) -> String {
        switch self {
        case .bothChanged:
            String(localized: "Both \(names.hub) and \(names.target) changed this file since they last agreed.")
        case .unknownInMirror:
            String(
                localized:
                    "\(names.target) is a mirror of \(names.hub), and it holds this file, which Ferry never copied there. A mirror would remove it, so Ferry kept it and is asking."
            )
        case .emptyReplacement:
            String(
                localized:
                    "One folder now holds an empty file where the other has content. That usually means a write failed somewhere, so Ferry replaced nothing."
            )
        case .typeChanged:
            String(localized: "This name is a file in one folder and a folder in the other, and both changed.")
        }
    }
}

extension ConflictResolution {
    func words(_ names: SideNames) -> String {
        switch self {
        case .keepHub: String(localized: "Kept the version from \(names.hub)")
        case .keepTarget: String(localized: "Kept the version from \(names.target)")
        case .keepBoth: String(localized: "Kept both")
        case .gone: String(localized: "The files are gone")
        }
    }
}

extension RunResult {
    var title: LocalizedStringResource {
        switch self {
        case .done: "Done"
        case .doneWithIssues: "Done, with problems"
        case .waiting: "Waiting"
        case .stoppedByGuard: "Needs approval"
        case .failed: "Failed"
        }
    }
}

extension RunRecord {
    /// Whether the user stopped it: the engine records that as failed with
    /// the code `cancelled`, and the screens say Cancelled.
    var wasCancelled: Bool { result == .failed && errorCode == "cancelled" }

    var took: Duration? {
        endedMs.map { .milliseconds($0 - startedMs) }
    }

    /// The run in one plain line (SPEC §5.6): "14 to NAS, 2 to iPhone, 1
    /// conflict, 38 s".
    func line(_ names: SideNames) -> String {
        var parts: [String] = []
        if counts.filesToTarget > 0 { parts.append(String(localized: "\(counts.filesToTarget) to \(names.target)")) }
        if counts.filesToHub > 0 { parts.append(String(localized: "\(counts.filesToHub) to \(names.hub)")) }
        if counts.trashed > 0 { parts.append(String(localized: "\(counts.trashed) to trash")) }
        if counts.renamed > 0 { parts.append(String(localized: "\(counts.renamed) renamed")) }
        if counts.conflicts > 0 { parts.append(SyncFormat.inflected("^[\(counts.conflicts) conflict](inflect: true)")) }
        if counts.failed > 0 { parts.append(String(localized: "\(counts.failed) failed")) }
        if counts.skipped > 0 { parts.append(String(localized: "\(counts.skipped) skipped")) }
        if parts.isEmpty {
            switch result {
            case .done, .doneWithIssues: parts.append(String(localized: "Nothing to do"))
            case .waiting: parts.append(String(localized: SyncWaiting.words(detail)))
            case .stoppedByGuard: parts.append(String(localized: "Needs approval; nothing changed"))
            case .failed:
                parts.append(wasCancelled ? String(localized: "Stopped") : String(localized: "Could not run"))
            case nil: parts.append(String(localized: "Running"))
            }
        }
        if let took, result == .done || result == .doneWithIssues { parts.append(SyncFormat.duration(took)) }
        return parts.joined(separator: ", ")
    }
}

/// Numbers as the sync screens write them.
enum SyncFormat {
    /// A sentence with a counted word in it ("^[3 file](inflect: true)"),
    /// with the word made to agree. `String(localized:)` leaves the markup
    /// in; only an attributed string works it out.
    static func inflected(_ text: LocalizedStringResource) -> String {
        String(AttributedString(localized: text).characters)
    }

    static func bytes(_ count: UInt64) -> String {
        Int64(clamping: count).formatted(.byteCount(style: .file))
    }

    static func duration(_ duration: Duration) -> String {
        let seconds = max(1, Int(duration.components.seconds))
        if seconds < 60 { return String(localized: "\(seconds) s") }
        return Duration.seconds(seconds).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow))
    }

    static func date(_ ms: Int64) -> Date {
        Date(timeIntervalSince1970: Double(ms) / 1000)
    }

    /// "12 minutes ago", or "just now" inside a minute.
    static func ago(_ ms: Int64, now: Date = Date()) -> String {
        let then = date(ms)
        if now.timeIntervalSince(then) < 60 { return String(localized: "just now") }
        return then.formatted(.relative(presentation: .named, unitsStyle: .wide))
    }

    static func stamp(_ ms: Int64) -> String {
        date(ms).formatted(date: .abbreviated, time: .shortened)
    }

    /// When a sync's schedule next runs it (SPEC §5.3): "Next run at 02:00",
    /// with the day when that is not today. A time that is not ahead is a
    /// run that is owed: "Next run is due", never a time in the past.
    /// `nil` in, nothing out: nobody can know, and nothing is shown.
    static func nextRun(_ ms: Int64?, now: Date = Date(), calendar: Calendar = .current) -> String? {
        guard let ms else { return nil }
        let when = date(ms)
        guard when > now else { return String(localized: "Next run is due") }
        if calendar.isDate(when, inSameDayAs: now) {
            return String(localized: "Next run at \(when.formatted(date: .omitted, time: .shortened))")
        }
        let day = when.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
        return String(localized: "Next run \(day) at \(when.formatted(date: .omitted, time: .shortened))")
    }
}

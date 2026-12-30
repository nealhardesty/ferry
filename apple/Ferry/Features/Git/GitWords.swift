import FerryCore
import Foundation

/// The git screens' sentences, in one tested place.
enum GitWords {
    /// What another app saved while Ferry changed the folder, in the words
    /// of SPEC §11.2, a sentence a line.
    static func givenBack(_ files: [GitGivenBack]) -> [String] {
        guard let file = files.first else { return [] }
        guard files.count == 1 else {
            return [
                String(
                    localized:
                        "Another app saved \(files.count) files while Ferry was changing this folder. Nothing was lost."
                )
            ]
        }
        if file.isNameless {
            return [
                String(
                    localized: "Ferry found a file that another app saved while Ferry was changing this folder."),
                String(
                    localized:
                        "Its name was not kept, so it is now “\(FileNames.name(of: file.nowAt))”."),
            ]
        }
        let name = FileNames.name(of: file.path)
        var lines = [
            String(localized: "Another app saved “\(name)” while Ferry was changing this folder. Nothing was lost.")
        ]
        if file.isBeside {
            lines.append(
                String(
                    localized:
                        "There was a newer file already, so that version is now “\(FileNames.name(of: file.nowAt))”."))
        }
        return lines
    }

    /// How a repository stands, in one line: "3 changes · 1 to push".
    static func standing(_ repository: GitRepository) -> String {
        if let unusual = repository.unusual { return String(localized: self.unusual(unusual)) }
        if let attention = repository.attention { return String(localized: self.attention(attention)) }
        if repository.syncing { return String(localized: "Syncing") }
        var parts: [String] = []
        if repository.conflicted > 0 {
            parts.append(SyncFormat.inflected("^[\(repository.conflicted) conflict](inflect: true)"))
        }
        if repository.changed > 0 {
            parts.append(SyncFormat.inflected("^[\(repository.changed) change](inflect: true)"))
        }
        if repository.ahead > 0 { parts.append(String(localized: "\(repository.ahead) to push")) }
        if repository.behind > 0 { parts.append(String(localized: "\(repository.behind) to pull")) }
        if parts.isEmpty {
            return repository.hasUpstream
                ? String(localized: "No changes") : String(localized: "Branch not pushed yet")
        }
        return parts.joined(separator: " · ")
    }

    static func attention(_ attention: GitRepository.Attention) -> LocalizedStringResource {
        switch attention {
        case .conflict(let conflict) where conflict.reason == GitCode.rewritten:
            "Needs attention: the history on the server was replaced"
        case .conflict: "Needs attention: both have changed"
        case .signIn: "Needs sign-in"
        case .failed: "Needs attention: the last sync failed"
        }
    }

    static func unusual(_ unusual: GitRepository.Unusual) -> LocalizedStringResource {
        switch unusual {
        case .rebase: "An unfinished rebase"
        case .merge: "An unfinished merge"
        case .detached: "Not on a branch"
        case .other: "Something unfinished"
        }
    }

    /// What to do about a state the Sync button cannot handle.
    static func advice(_ unusual: GitRepository.Unusual) -> LocalizedStringResource {
        switch unusual {
        case .detached: "Switch to a branch, and it can be synced again."
        default:
            "Another tool started this and did not finish. Finish it there. Until then Ferry only opens the folder."
        }
    }

    /// How a sync ended, for the few seconds after it did. `nil` when the
    /// screen has more to say than a line.
    static func ending(_ outcome: GitSyncOutcome) -> String? {
        switch outcome {
        case .done(let committed, let pulled, let pushed):
            var parts: [String] = []
            if committed > 0 { parts.append(SyncFormat.inflected("Committed ^[\(committed) file](inflect: true)")) }
            if pulled > 0 { parts.append(SyncFormat.inflected("Pulled ^[\(pulled) commit](inflect: true)")) }
            if pushed > 0 { parts.append(SyncFormat.inflected("Pushed ^[\(pushed) commit](inflect: true)")) }
            return parts.isEmpty ? String(localized: "Up to date") : parts.joined(separator: " · ")
        case .stopped: return String(localized: "Stopped")
        case .conflict, .needsSignIn, .unusual: return nil
        }
    }

    static func kind(_ kind: GitFileChange.Kind) -> LocalizedStringResource {
        switch kind {
        case .added: "New"
        case .modified: "Changed"
        case .deleted: "Deleted"
        case .renamed: "Renamed"
        case .conflicted: "In conflict"
        }
    }

    static func symbol(_ kind: GitFileChange.Kind) -> String {
        switch kind {
        case .added: "plus.circle"
        case .modified: "pencil.circle"
        case .deleted: "minus.circle"
        case .renamed: "arrow.right.circle"
        case .conflicted: "exclamationmark.triangle"
        }
    }

    /// The branch a conflict's work is offered: "iphone-2026-12-29", and
    /// with a number when that is taken.
    static func exitBranch(device: String, date: Date, taken: Set<String>) -> String {
        let day = date.formatted(.iso8601.year().month().day().dateSeparator(.dash))
        let plain = device.lowercased().map { $0.isASCII && ($0.isLetter || $0.isNumber) ? $0 : "-" }
        let words = String(plain).split(separator: "-").joined(separator: "-")
        let base = "\(words.isEmpty ? "ferry" : words)-\(day)"
        var name = base
        var number = 2
        while taken.contains(name) {
            name = "\(base)-\(number)"
            number += 1
        }
        return name
    }

    /// Why a branch cannot have this name, or `nil`: git's own rules, the
    /// ones a person can run into.
    static func refusal(branch name: String, taken: Set<String>) -> LocalizedStringResource? {
        if name.isEmpty { return nil }
        if taken.contains(name) { return "There is already a branch with that name." }
        let bad = CharacterSet(charactersIn: " ~^:?*[\\").union(.controlCharacters)
        if name.rangeOfCharacter(from: bad) != nil || name.contains("..") || name.contains("@{")
            || name.contains("//") || name.hasPrefix("/") || name.hasSuffix("/") || name.hasPrefix("-")
            || name.hasPrefix(".") || name.contains("/.") || name.hasSuffix(".") || name.hasSuffix(".lock")
        {
            return "A branch name has no spaces and none of ~ ^ : ? * [ \\ or two dots together."
        }
        return nil
    }
}

/// An address somebody typed or pasted for a repository.
enum GitAddress {
    /// The address as git wants it: https added when it was left off. `nil`
    /// when it is not one Ferry can use (SPEC §11.1: HTTPS only).
    static func normalized(_ text: String) -> String? {
        var text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !text.contains(where: \.isWhitespace) else { return nil }
        if !text.contains("://") {
            guard !text.contains("@") else { return nil }
            text = "https://" + text
        }
        guard let url = URL(string: text), url.scheme?.lowercased() == "https", let host = url.host(), !host.isEmpty,
            url.path().count > 1, url.user() == nil, url.password() == nil
        else { return nil }
        return text
    }

    /// Whether it is an SSH address, which has an answer of its own.
    static func isSSH(_ text: String) -> Bool {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return text.hasPrefix("ssh://") || (text.contains("@") && !text.contains("://"))
    }

    /// The folder's name git would give it.
    static func folderName(_ address: String) -> String {
        var last = address.split(separator: "/").last.map(String.init) ?? ""
        if last.lowercased().hasSuffix(".git") { last = String(last.dropLast(4)) }
        return last
    }

    static func isGitHub(_ address: String) -> Bool { URL(string: address)?.host()?.lowercased() == "github.com" }
}

/// Git's status of a row in Browse, in the slot sync's has (SPEC §17.2).
enum GitMark: Int, Comparable, Sendable {
    case changed, new, conflicted

    static func < (one: GitMark, other: GitMark) -> Bool { one.rawValue < other.rawValue }

    var symbol: String {
        switch self {
        case .changed: "pencil.circle"
        case .new: "plus.circle"
        case .conflicted: "exclamationmark.triangle"
        }
    }

    var label: LocalizedStringResource {
        switch self {
        case .changed: "Changed since the last commit"
        case .new: "New, not committed yet"
        case .conflicted: "In conflict"
        }
    }

    /// The status of every changed path, and of the folders above it: a
    /// folder is changed when anything in it is, in conflict when anything
    /// in it is.
    static func all(in status: GitStatus) -> [String: GitMark] {
        var marks: [String: GitMark] = [:]
        for change in status.staged + status.unstaged where change.kind != .deleted {
            let mark: GitMark =
                switch change.kind {
                case .conflicted: .conflicted
                case .added: .new
                default: .changed
                }
            marks[change.path] = max(marks[change.path] ?? mark, mark)
        }
        for change in status.staged + status.unstaged {
            var folder = FileNames.parent(of: change.path)
            while !folder.isEmpty {
                let mark: GitMark = change.kind == .conflicted ? .conflicted : .changed
                marks[folder] = max(marks[folder] ?? mark, mark)
                folder = FileNames.parent(of: folder)
            }
        }
        return marks
    }
}

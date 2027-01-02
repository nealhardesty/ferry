import Foundation

/// The pages of the handbook (SPEC §22.5), by the stem of their file:
/// `handbook-vaults.md` is `.vaults`. A screen links to its page by case,
/// so a page that is renamed breaks the build and not the link:
///
///     HandbookLink(.vaults)
///
/// The order here is the order of the list.
enum HandbookTopic: String, CaseIterable, Identifiable, Sendable {
    case connections
    case tailscale
    case browse
    case sync
    case marks
    case leavingOut = "leaving-out"
    case nightly
    case background
    case notifications
    case shortcuts
    case conflicts
    case vaults
    case icloud
    case sharing
    case git
    case moving
    case appLock = "app-lock"
    case troubles

    var id: String { rawValue }

    /// The symbol beside the page in the list.
    var symbol: String {
        switch self {
        case .connections: "externaldrive.connected.to.line.below"
        case .browse: "folder"
        case .sync: "arrow.triangle.2.circlepath"
        case .marks: "checkmark.seal"
        case .leavingOut: "line.3.horizontal.decrease.circle"
        case .nightly: "moon.stars"
        case .background: "clock.arrow.2.circlepath"
        case .notifications: "bell.badge"
        case .shortcuts: "square.stack.3d.up"
        case .tailscale: "network"
        case .conflicts: "doc.on.doc"
        case .vaults: "lock.shield"
        case .icloud: "icloud"
        case .sharing: "wifi"
        case .git: "arrow.triangle.branch"
        case .moving: "externaldrive.badge.timemachine"
        case .appLock: "faceid"
        case .troubles: "lifepreserver"
        }
    }
}

/// One page of the handbook: a title, one sentence saying what it covers,
/// and the rest as Markdown.
struct HandbookPage: Identifiable, Hashable, Sendable {
    /// The file's stem without its prefix: `vaults`.
    let id: String
    let title: String
    /// One sentence, shown under the title in the list.
    let summary: String
    /// The page below its title and summary, as Markdown.
    let body: String

    init(id: String, title: String, summary: String, body: String) {
        self.id = id
        self.title = title
        self.summary = summary
        self.body = body
    }

    /// Reads a page as it is written: `# Title` on the first line, then one
    /// sentence in italics, then the page.
    init(id: String, markdown: String) {
        var lines = markdown.components(separatedBy: .newlines)[...]
        var title = id
        var summary = ""

        lines = lines.drop { $0.trimmingCharacters(in: .whitespaces).isEmpty }
        if let first = lines.first, first.hasPrefix("# ") {
            title = String(first.dropFirst(2)).trimmingCharacters(in: .whitespaces)
            lines = lines.dropFirst()
        }
        lines = lines.drop { $0.trimmingCharacters(in: .whitespaces).isEmpty }
        if let next = lines.first {
            let line = next.trimmingCharacters(in: .whitespaces)
            if line.count > 2, line.hasPrefix("*"), line.hasSuffix("*"), !line.hasPrefix("**") {
                summary = String(line.dropFirst().dropLast())
                lines = lines.dropFirst()
            }
        }
        lines = lines.drop { $0.trimmingCharacters(in: .whitespaces).isEmpty }

        self.init(id: id, title: title, summary: summary, body: lines.joined(separator: "\n"))
    }

    /// The page's topic, when it is one a screen can link to.
    var topic: HandbookTopic? { HandbookTopic(rawValue: id) }

    /// The symbol beside the page in the list.
    var symbol: String { topic?.symbol ?? "doc.text" }
}

/// A page that a search found, and where.
struct HandbookHit: Identifiable, Hashable, Sendable {
    let page: HandbookPage
    /// The words around the match, when it was in the page and not its title.
    let snippet: String?

    var id: String { page.id }
}

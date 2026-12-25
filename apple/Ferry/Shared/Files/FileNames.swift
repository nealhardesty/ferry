import Foundation

/// Paths and names as the core writes them: `/`-separated, relative to a
/// location's root, the root itself being the empty string.
enum FileNames {
    static func join(_ folder: String, _ name: String) -> String {
        folder.isEmpty ? name : folder + "/" + name
    }

    static func parent(of path: String) -> String {
        guard let slash = path.lastIndex(of: "/") else { return "" }
        return String(path[..<slash])
    }

    static func name(of path: String) -> String {
        guard let slash = path.lastIndex(of: "/") else { return path }
        return String(path[path.index(after: slash)...])
    }

    /// The folders from the root down to `path`, each with its own path.
    static func crumbs(of path: String) -> [(name: String, path: String)] {
        var built = ""
        return path.split(separator: "/").map { part in
            built = join(built, String(part))
            return (String(part), built)
        }
    }

    /// The extension, lower case, without the dot. A dot-file has none.
    static func `extension`(of name: String) -> String {
        guard let dot = name.lastIndex(of: "."), dot != name.startIndex else { return "" }
        return name[name.index(after: dot)...].lowercased()
    }

    /// The name without its extension, and the extension with its dot.
    static func split(_ name: String) -> (stem: String, dotExtension: String) {
        guard let dot = name.lastIndex(of: "."), dot != name.startIndex else { return (name, "") }
        return (String(name[..<dot]), String(name[dot...]))
    }

    /// `notes.md`, then `notes 2.md`, `notes 3.md` (SPEC §9.7).
    static func numbered(_ name: String, _ attempt: Int) -> String {
        guard attempt > 1 else { return name }
        let parts = split(name)
        return "\(parts.stem) \(attempt)\(parts.dotExtension)"
    }

    /// `notes (conflict, iPhone, 2026-12-22 14.32).md`, the time in UTC
    /// (SPEC §6.7, §9.7).
    static func conflictCopy(of name: String, side: String, at date: Date) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0) ?? .gmt
        let parts = calendar.dateComponents([.year, .month, .day, .hour, .minute], from: date)
        let stamp = String(
            format: "%04d-%02d-%02d %02d.%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0,
            parts.hour ?? 0, parts.minute ?? 0)
        let pieces = split(name)
        return "\(pieces.stem) (conflict, \(side), \(stamp))\(pieces.dotExtension)"
    }

    /// Why a name cannot be given to a file, or `nil` when it can.
    enum Problem: Equatable, Sendable {
        case empty
        case slash
        case dots
        case taken
    }

    /// Checks a new name the way every store would: not empty, no slash,
    /// not `.` or `..`. `taken` holds the names already in the folder; a
    /// change of case only is a rename, not a clash (SPEC §9.1).
    static func problem(with name: String, taken: Set<String>, renaming old: String? = nil) -> Problem? {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return .empty }
        if trimmed.contains("/") || trimmed.contains("\0") { return .slash }
        if trimmed == "." || trimmed == ".." { return .dots }
        if let old, old.lowercased() == trimmed.lowercased() { return nil }
        if taken.contains(trimmed) { return .taken }
        return nil
    }
}

import FerryCore
import Foundation

/// Two versions of a text file, line against line (SPEC §6.7: the Conflicts
/// inbox shows "a line comparison for text files").
///
/// The app's own shape, so that the screen does not depend on which side of
/// the boundary works the comparison out.
struct LineComparison: Equatable, Sendable {
    enum Kind: Equatable, Sendable {
        /// The same on both sides.
        case same
        /// Only the hub's version has this line.
        case onlyInHub
        /// Only the target's version has it.
        case onlyInTarget
    }

    struct Line: Equatable, Sendable, Identifiable {
        /// Its place in the comparison.
        var id: Int
        var kind: Kind
        /// The line's number in the hub's version, counted from one.
        var hubNumber: Int?
        var targetNumber: Int?
        var text: String
    }

    /// Whether there is a comparison at all (SPEC §6.22). The other two
    /// are answers, not failures: the screen says which and offers each
    /// version to open.
    enum Answer: Equatable, Sendable {
        case compared
        /// A version is over the size the core compares (1 MB).
        case tooLarge
        /// A version is not text, whatever its name says.
        case notText
    }

    var lines: [Line]
    /// Whether a version was too long to compare whole: the comparison
    /// covers its beginning.
    var truncated = false
    var answer: Answer = .compared
    /// The versions differ only in how their lines end.
    var onlyLineEndings = false
    /// The files were long and different enough that the core compared
    /// them in blocks: right, but not the smallest set of changes.
    var coarse = false

    var onlyInHub: Int { lines.count { $0.kind == .onlyInHub } }
    var onlyInTarget: Int { lines.count { $0.kind == .onlyInTarget } }
    var isIdentical: Bool { answer == .compared && !truncated && lines.allSatisfy { $0.kind == .same } }
}

/// What the Conflicts inbox asks for a text file in conflict.
///
/// The core works the comparison out (SPEC §6.22): it reads both versions
/// where they are, a vault's inside included, without bringing either to
/// the device whole. `LiveCore` maps the core's records onto
/// `LineComparison`; `PreviewCore` compares its own sample texts.
protocol CompareCore: Sendable {
    /// The two versions of a conflict's file, compared by line. Refused
    /// with `Unsupported` when the file is not text or is too large.
    func compareConflict(_ conflict: ConflictRecord) async throws -> LineComparison
}

extension ConflictRecord {
    /// Whether a line comparison is worth asking for: a file on both
    /// sides, of a kind that is text.
    var isComparableText: Bool {
        guard !isFolder, let hubSize = hub.size, let targetSize = target.size else { return false }
        guard hubSize > 0 || targetSize > 0 else { return false }
        let ext = FileNames.extension(of: FileNames.name(of: path)).lowercased()
        let kind = FileKind(extension: ext)
        // Tables kept as text read well line against line.
        return kind == .text || kind == .code || kind == .markdown || kind == .html || ["csv", "tsv"].contains(ext)
    }
}

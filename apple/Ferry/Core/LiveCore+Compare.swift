import FerryCore
import Foundation

/// The line comparison of a conflict's two versions (SPEC §6.7, §6.22):
/// the core's, mapped onto the app's own shape.
extension LiveCore {
    func compareConflict(_ conflict: ConflictRecord) async throws -> LineComparison {
        // Every line is asked for, not only those around a change: the
        // screen folds the unchanged runs itself and can unfold them. The
        // core compares nothing over 1 MB, so "every line" is bounded.
        let found = try await running().compareConflict(conflictId: conflict.id, contextLines: LineComparison.wholeFile)
        return LineComparison(found)
    }
}

extension LineComparison {
    /// More context than a file of 1 MB has lines.
    static let wholeFile: UInt32 = 2_000_000

    /// The core's left is the hub's version, its right the target's.
    init(_ found: TextComparison) {
        var lines: [Line] = []
        for hunk in found.hunks {
            for line in hunk.lines {
                let kind: Kind =
                    switch line.kind {
                    case .unchanged: .same
                    case .removed: .onlyInHub
                    case .added: .onlyInTarget
                    }
                lines.append(
                    Line(
                        id: lines.count, kind: kind, hubNumber: line.leftLine.map(Int.init),
                        targetNumber: line.rightLine.map(Int.init), text: line.text))
            }
        }
        let answer: Answer =
            switch found.status {
            case .same, .different: .compared
            case .tooLarge: .tooLarge
            case .notText: .notText
            }
        self.init(
            lines: lines, truncated: false, answer: answer, onlyLineEndings: found.onlyLineEndings,
            coarse: found.coarse)
    }
}

import FerryCore
import Foundation

/// The status strip's words (SPEC §16.1, "The status strip"): what is
/// running, and how what ran ended. Never over the top of the screen.
enum SyncStrip {
    /// One run under way.
    struct Running: Equatable, Sendable {
        var syncId: Int64
        var name: String
        var done: UInt64
        var total: UInt64
        /// How far along, as the run itself says (by bytes where it can).
        var fraction: Double?

        /// That, or by the files counted when nothing better is known;
        /// `nil` while the folders are still being compared.
        var known: Double? {
            fraction ?? (total > 0 ? min(1, Double(done) / Double(total)) : nil)
        }
    }

    /// What the strip shows.
    struct Line: Equatable, Sendable {
        var text: String
        /// How far along, when it is known. `nil`: not known yet.
        var fraction: Double?
    }

    /// "Syncing Photos · 34 of 120", or "Syncing 3 folders" with what
    /// they have done between them.
    static func line(_ runs: [Running]) -> Line? {
        guard let first = runs.first else { return nil }
        let done = runs.reduce(0) { $0 + $1.done }
        let total = runs.reduce(0) { $0 + $1.total }
        // Known only when every run has counted what it will do.
        // One run: its own figure, the same as its ring and its screen.
        // Several: what they have done between them, once all have counted.
        let fraction: Double? =
            runs.count == 1
            ? first.known
            : runs.allSatisfy({ $0.total > 0 }) ? min(1, Double(done) / Double(max(total, 1))) : nil
        if runs.count > 1 {
            return Line(text: String(localized: "Syncing \(runs.count) folders"), fraction: fraction)
        }
        let text =
            first.total > 0
            ? String(localized: "Syncing \(first.name) · \(first.done) of \(first.total)")
            : String(localized: "Syncing \(first.name)")
        return Line(text: text, fraction: fraction)
    }

    /// How a run ended, for the few seconds after it did.
    struct Ending: Equatable, Identifiable, Sendable {
        let id = UUID()
        var syncId: Int64
        var text: String
        var symbol: String
        /// It needs the person: it stays until it is seen.
        var stays: Bool

        static func == (one: Ending, other: Ending) -> Bool { one.id == other.id }
    }

    /// `waiting`: the reason a run that ended waiting gave, in words.
    static func ending(syncId: Int64, name: String, result: RunResult, counts: RunCounts, waiting: String? = nil)
        -> Ending
    {
        let moved = counts.filesToTarget + counts.filesToHub + counts.trashed + counts.renamed
        switch result {
        case .done:
            let text =
                moved == 0
                ? String(localized: "\(name): nothing to sync")
                : SyncFormat.inflected("\(name): synced ^[\(moved) file](inflect: true)")
            return Ending(syncId: syncId, text: text, symbol: "checkmark.circle", stays: false)
        case .waiting:
            let reason = waiting ?? String(localized: "waiting")
            return Ending(syncId: syncId, text: "\(name): \(reason)", symbol: "clock", stays: false)
        case .stoppedByGuard:
            return Ending(
                syncId: syncId, text: String(localized: "\(name) needs approval. Nothing was changed"),
                symbol: "hand.raised.fill", stays: true)
        case .doneWithIssues, .failed:
            return Ending(
                syncId: syncId, text: String(localized: "\(name) has problems"),
                symbol: "exclamationmark.triangle.fill", stays: true)
        }
    }
}

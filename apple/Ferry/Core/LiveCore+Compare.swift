import FerryCore
import Foundation

/// The line comparison of a conflict's two versions (SPEC §6.7).
///
/// **Not wired.** The core's call for it is being built as this is written
/// and is adopted by the next pass over the app. Forward it here; the
/// screen (`ConflictDetailView`) already shows whatever `LineComparison`
/// this returns, and shows "arrives in a later build" for the error below.
extension LiveCore {
    func compareConflict(_ conflict: ConflictRecord) async throws -> LineComparison {
        throw NotBuilt.error("line-comparison")
    }
}

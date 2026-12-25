import FerryCore
import Observation
import SwiftUI

/// The conflict inbox (SPEC §6.7): what waits for a decision, and what was
/// settled lately. One sync's, or everyone's.
@MainActor
@Observable
final class ConflictsModel {
    let core: any CoreClient
    let syncId: Int64?

    private(set) var open: [ConflictRecord] = []
    private(set) var settled: [ConflictRecord] = []
    private(set) var loaded = false
    private(set) var failure: FerryError?
    /// The conflict a choice is being carried out for.
    private(set) var resolving: Int64?
    var problem: Problem?

    init(core: any CoreClient, syncId: Int64?) {
        self.core = core
        self.syncId = syncId
    }

    func load() async {
        do {
            var all: [ConflictRecord] = []
            var after: Int64?
            repeat {
                let page = try await core.conflicts(syncId: syncId, openOnly: false, after: after, limit: 100)
                all += page.conflicts
                after = page.next
            } while after != nil && all.count < 1000
            open = all.filter(\.open)
            settled = all.filter { !$0.open }
            failure = nil
        } catch {
            failure = FerryError.from(error)
        }
        loaded = true
    }

    /// Whether a choice can be made for a conflict. Where a folder is
    /// involved, only keeping both is possible.
    static func allows(_ choice: ConflictChoice, for conflict: ConflictRecord) -> Bool {
        if conflict.isFolder { return choice == .keepBoth }
        switch choice {
        case .keepHub: return conflict.hub.size != nil
        case .keepTarget: return conflict.target.size != nil
        case .keepBoth: return true
        }
    }

    /// Carries out a choice. The files are looked at afresh by the core; the
    /// copy that is not kept goes to trash.
    func resolve(_ conflict: ConflictRecord, _ choice: ConflictChoice) async {
        guard resolving == nil else { return }
        resolving = conflict.id
        defer { resolving = nil }
        do {
            let settled = try await core.resolveConflict(id: conflict.id, choice: choice)
            if !settled {
                problem = Problem(
                    "The files changed while you were deciding.",
                    advice: "Nothing was done. The next run looks at them again, and asks again if it still has to.")
            }
        } catch {
            let error = FerryError.from(error)
            problem =
                error.code == SyncCode.conflictNeedsKeepBoth
                ? Problem(
                    "A folder is involved, so both have to be kept.",
                    advice: "Choose Keep Both. Then tidy the two by hand in Browse.", error: error) : Problem(error)
        }
        await load()
    }
}

import FerryCore
import Observation
import SwiftUI

/// What a run of a sync would do now (SPEC §16.2, "Plan preview"), and the
/// one way a plan that trips a guard is ever applied: **the person looks at
/// it and approves it** (SPEC §6.9, promise P9).
///
/// Approving works like this, so that what is applied is never more than
/// what was shown:
///
/// 1. A run is started. If the plan trips no guard, it simply runs.
/// 2. If a guard stops it, nothing has changed. The guards of that stopped
///    run are compared with the guards on screen. Only when every one of
///    them was shown, with no more removals than shown, is the run approved.
/// 3. Otherwise the preview is worked out again and the person is told the
///    plan changed. The core applies the same rule on its side once more.
@MainActor
@Observable
final class PlanPreviewModel {
    enum Phase: Equatable {
        case loading
        case loaded
        case failed(FerryError)
    }

    /// What Approve came to.
    enum Ending: Equatable {
        /// The run went ahead and ended like this.
        case ran(RunRecord)
        /// The plan was different from the one on screen: look again.
        case planChanged
    }

    let core: any CoreClient
    let syncId: Int64

    private(set) var phase: Phase = .loading
    private(set) var pairs: [PairPlan] = []
    private(set) var isEmpty = true
    /// The pair whose items are listed.
    var pairId: Int64? {
        didSet { if pairId != oldValue { Task { await loadItems(reset: true) } } }
    }
    /// Leave out the bookkeeping: files already the same, paths forgotten.
    var changesOnly = true {
        didSet { if changesOnly != oldValue { Task { await loadItems(reset: true) } } }
    }
    /// Show one kind of action only.
    var action: SyncAction?
    private(set) var items: [PlanItemRecord] = []
    private(set) var total: UInt32 = 0
    private(set) var nextOffset: UInt32?
    private(set) var approving = false
    private(set) var ending: Ending?
    var problem: Problem?

    private var preview: (any SyncPreviewProtocol)?
    private static let pageSize: UInt32 = 100

    init(core: any CoreClient, syncId: Int64) {
        self.core = core
        self.syncId = syncId
    }

    var guards: [SyncGuard] { pairs.flatMap(\.guards) }
    var needsApproval: Bool { !guards.isEmpty }
    var firstRun: Bool { pairs.contains { $0.firstRun } }
    /// Every pair is waiting: there is no plan to approve.
    var allWaiting: Bool { !pairs.isEmpty && pairs.allSatisfy { $0.waiting != nil } }
    var visibleItems: [PlanItemRecord] {
        guard let action else { return items }
        return items.filter { $0.action == action }
    }
    /// The actions this pair's loaded items hold, for the filter.
    var actions: [SyncAction] {
        var seen: [SyncAction] = []
        for item in items where !seen.contains(item.action) { seen.append(item.action) }
        return seen
    }

    func load() async {
        phase = .loading
        do {
            let preview = try await core.previewSync(id: syncId)
            self.preview = preview
            pairs = preview.pairs()
            isEmpty = preview.isEmpty()
            if pairId == nil || !pairs.contains(where: { $0.pairId == pairId }) {
                pairId = pairs.first { $0.waiting == nil }?.pairId ?? pairs.first?.pairId
            }
            await loadItems(reset: true)
            phase = .loaded
        } catch {
            phase = .failed(FerryError.from(error))
        }
    }

    func loadItems(reset: Bool) async {
        guard let preview, let pairId else {
            items = []
            return
        }
        let offset = reset ? 0 : (nextOffset ?? 0)
        if !reset && nextOffset == nil { return }
        let page = preview.items(pairId: pairId, offset: offset, limit: Self.pageSize, changesOnly: changesOnly)
        items = reset ? page.items : items + page.items
        total = page.total
        nextOffset = page.nextOffset
        if reset { action = nil }
    }

    /// Whether every guard of a stopped run was among those shown, with no
    /// more removals than shown.
    static func covered(_ stopped: [PairOutcome], by shown: [PairPlan]) -> Bool {
        stopped.allSatisfy { pair in
            let seen = shown.first { $0.pairId == pair.pairId }?.guards ?? []
            return pair.guards.allSatisfy { guardNow in
                seen.contains {
                    $0.code == guardNow.code && $0.side == guardNow.side && (guardNow.removes ?? 0) <= ($0.removes ?? 0)
                }
            }
        }
    }

    /// Runs the plan on screen, approving the guards that were shown.
    func approve(through session: SyncsSession) async {
        guard !approving, phase == .loaded else { return }
        approving = true
        defer { approving = false }
        ending = nil
        let shown = pairs
        guard var outcome = await session.run(syncId) else {
            problem = session.problem
            session.problem = nil
            return
        }
        if outcome.needsApproval {
            guard Self.covered(outcome.pairs, by: shown) else {
                await load()
                ending = .planChanged
                return
            }
            do {
                guard let approved = try await session.approve(runId: outcome.run.id, syncId: syncId) else { return }
                outcome = approved
            } catch {
                problem = Problem(FerryError.from(error))
                await load()
                return
            }
            if outcome.needsApproval {
                // The core found the plan grew between the two runs.
                await load()
                ending = .planChanged
                return
            }
        }
        ending = .ran(outcome.run)
        await load()
    }
}

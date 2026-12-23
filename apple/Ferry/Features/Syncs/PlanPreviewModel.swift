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
/// - **A run is already stopped and waiting** (`pendingApprovalDetail`).
///   The guards on screen are the ones that run recorded, read without
///   starting anything. Approve approves that run. The core plans afresh
///   and applies only a plan that trips no guard beyond those; if it has
///   grown, nothing is done and the person is told the plan changed.
/// - **No run is waiting** (a plan looked at before any run, or one that
///   trips a guard only now). A run is started. If no guard stops it, it
///   simply runs. If one does, nothing has changed, and that stopped run is
///   approved only when every guard of it was on screen, with no more
///   removals than shown. Otherwise the plan is worked out again.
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
    /// The run that stopped and waits for a yes, with the guards it
    /// recorded. `nil`: no run is waiting.
    private(set) var pending: PendingApproval?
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

    /// What stopped, or would stop, a run, each with the pair it is about:
    /// the guards the waiting run recorded, or with none waiting the guards
    /// of the plan worked out now.
    var stops: [PendingGuard] {
        if let pending { return pending.guards }
        return pairs.flatMap { pair in
            pair.guards.map { PendingGuard(pairId: pair.pairId, locationId: pair.locationId, guard: $0) }
        }
    }
    var guards: [SyncGuard] { stops.map(\.guard) }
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
            // What a stopped run recorded. Reading it starts nothing; a
            // core that cannot say leaves the plan's own guards on screen.
            pending = try? await core.pendingApprovalDetail(syncId: syncId)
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
        if let pending {
            await approve(pending, through: session)
            return
        }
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

    /// Goes ahead with the run that is waiting. No fresh run is started
    /// first: what stopped it is what was on screen.
    private func approve(_ pending: PendingApproval, through session: SyncsSession) async {
        do {
            guard let outcome = try await session.approve(runId: pending.run.id, syncId: syncId) else { return }
            if outcome.needsApproval {
                // The plan grew since that run stopped: nothing was done.
                await load()
                ending = .planChanged
                return
            }
            ending = .ran(outcome.run)
            await load()
        } catch {
            let error = FerryError.from(error)
            await load()
            // It was approved elsewhere, or ran meanwhile: the plan read
            // again is the news, and there is no failure to report.
            if error.code != SyncCode.notStopped { problem = Problem(error) }
        }
    }
}

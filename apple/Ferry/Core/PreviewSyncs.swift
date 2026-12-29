#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// The sync half of `PreviewCore`: a handful of syncs held in memory, one in
    /// each state a list has to show, behaving as the core's do in the ways the
    /// screens depend on.
    ///
    /// - A run whose plan trips a guard changes nothing and waits for
    ///   `approve`. A first run is such a run only when the two folders
    ///   disagree or share nothing, or the sync reviews its first run (D-19).
    /// - A sync with a side in a locked vault ends as waiting, never as failed.
    /// - A run sends the events a real one sends, at `pace` per item.
    /// - A stopped run records the guards that stopped it. Approving it
    ///   applies a plan only if it trips nothing beyond those.
    /// - A folder of a location can be a side (`addSyncFolder`): the sync
    ///   then reads and writes that folder's files and no others.
    /// - Resolving a conflict, restoring from trash and including an exclusion
    ///   change what the lists return next.
    ///
    /// The sample syncs (over `PreviewSetup`'s populated locations):
    ///
    /// | ID | Name | State |
    /// |---|---|---|
    /// | 1 | Notes | healthy: two-way, ran a few minutes ago, a small plan waiting |
    /// | 2 | Photos to NAS | running (two targets) |
    /// | 3 | Papers backup | waiting: its target is a locked vault |
    /// | 4 | Documents | stopped by the mass-change guard |
    /// | 5 | Travel plans | done with issues: three open conflicts, an issue |
    /// | 6 | Scans inbox | never run: set to review its first run |
    /// | 7 | Old archive | switched off |
    ///
    /// A sync made through `addSync` gets a first-run plan from the files
    /// `PreviewWorld` holds, and applying it really copies them there.
    final class PreviewSyncs: Sendable {
        /// The setup and the files a call works against: `PreviewCore`'s own.
        struct Context: Sendable {
            let setup: PreviewSetup
            let world: PreviewWorld
        }

        struct Plan: Sendable {
            var summary = PreviewSyncs.summary()
            var guards: [SyncGuard] = []
            var items: [PlanItemRecord] = []
            /// The conflicts applying the plan leaves in the inbox.
            var raises: [ConflictRecord] = []
            /// Copy the files in `PreviewWorld` when applied.
            var copiesFiles = false
        }

        struct Entry: Sendable {
            var record: SyncRecord
            var targets: [SyncTarget]
            var running = false
            var issues: [SyncIssue] = []
        }

        struct State: Sendable {
            var seeded = false
            /// Every sync has a side in a vault that is open skipping
            /// unreadable entries (SPEC §10.4): what removes for good is
            /// refused. `-FerryPreviewSkipping YES`, or `setSkipping`.
            var skipping = LaunchArguments.bool("FerryPreviewSkipping")
            var nextId: Int64 = 1000
            var utcOffset: Int32 = 0
            var syncs: [Entry] = []
            var plans: [Int64: Plan] = [:]
            var runs: [RunRecord] = []
            var items: [Int64: [RunItemRecord]] = [:]
            var conflicts: [ConflictRecord] = []
            var trash: [TrashRecord] = []
            var exclusions: [ExclusionRecord] = []
            /// Folders skipped by a file. The stand-in writes no file and
            /// marks no row: what the file does is the real core's to show.
            var skips: [SkippedFolder] = []
            /// Locations no file can be written to, for the refusal.
            var readOnly: Set<Int64> = []
            var pending: [Int64: Int64] = [:]
            /// How each run ended target by target, by run.
            var pairs: [Int64: [PairOutcome]] = [:]
            /// The runs under way, by sync.
            var active: [Int64: PreviewSyncRun] = [:]
            /// `-FerryPreviewPace <ms>`: an interface test that needs the
            /// sample run to last, or to end soon, says so and does not race it.
            var pace: Duration = .milliseconds(Int64(LaunchArguments.string("FerryPreviewPace") ?? "") ?? 450)
            var animated = false
            /// What a preview answers with next, to see a screen's error state.
            var fault: FerryError?
        }

        let state = Mutex(State())

        /// How long each item of a run takes. Zero in unit tests.
        var pace: Duration {
            get { state.withLock { $0.pace } }
            set { state.withLock { $0.pace = newValue } }
        }

        /// Makes the next list call fail, once.
        func failNext(with error: FerryError) {
            state.withLock { $0.fault = error }
        }

        /// The time "now" is for the sample data: the real one, so that "12
        /// minutes ago" reads as that whenever the preview is looked at.
        static var now: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

        // MARK: Reading and changing

        func read<T: Sendable>(_ context: Context, _ body: (State) throws -> T) throws -> T {
            try state.withLock { state in
                Self.seed(&state, context)
                if let fault = state.fault {
                    state.fault = nil
                    throw fault
                }
                return try body(state)
            }
        }

        func change<T: Sendable>(_ context: Context, _ body: (inout State) throws -> T) rethrows -> T {
            try state.withLock { state in
                Self.seed(&state, context)
                return try body(&state)
            }
        }

        static func error(_ kind: ErrorKind, _ code: String, path: String? = nil) -> FerryError {
            let detail = ErrorDetail(code: code, retryable: false, path: path, message: nil)
            switch kind {
            case .conflict: return .Conflict(detail: detail)
            case .notFound: return .NotFound(detail: detail)
            case .unsupported: return .Unsupported(detail: detail)
            case .locked: return .Locked(detail: detail)
            default: return .Internal(detail: detail)
            }
        }

        func overview(_ entry: Entry, in state: State) -> SyncOverview {
            let last = state.runs.last { $0.syncId == entry.record.id }
            return SyncOverview(
                sync: entry.record, targets: entry.targets, lastRun: last,
                openConflicts: UInt64(state.conflicts.count { $0.syncId == entry.record.id && $0.open }),
                issues: UInt64(entry.issues.count), running: entry.running,
                nextRunMs: Self.nextRun(entry.record.settings), skippingUnreadable: state.skipping)
        }

        /// Opens every sync's vault skipping unreadable entries, or ends it.
        func setSkipping(_ skipping: Bool) {
            state.withLock { $0.skipping = skipping }
        }

        /// What the core answers to anything that removes for good while
        /// a vault of the sync is open that way.
        static func refuseIfSkipping(_ state: State) throws {
            if state.skipping { throw error(.locked, "sync.locked.skipping_unreadable") }
        }

        static func marked(_ conflict: ConflictRecord, skipping: Bool) -> ConflictRecord {
            guard skipping != conflict.skippingUnreadable else { return conflict }
            return ConflictRecord(
                id: conflict.id, pairId: conflict.pairId, syncId: conflict.syncId,
                hubLocationId: conflict.hubLocationId, targetLocationId: conflict.targetLocationId,
                path: conflict.path, kind: conflict.kind, isFolder: conflict.isFolder, hub: conflict.hub,
                target: conflict.target, keptCopy: conflict.keptCopy, open: conflict.open,
                resolution: conflict.resolution, runId: conflict.runId, raisedMs: conflict.raisedMs,
                resolvedMs: conflict.resolvedMs, skippingUnreadable: skipping)
        }

        /// When a sync's schedule next asks for a run: the soonest of its
        /// daily times, for a sync that is on. Nothing else here is a
        /// schedule the stand-in can work out.
        static func nextRun(_ settings: SyncDraft, after now: Date = Date()) -> Int64? {
            guard settings.enabled else { return nil }
            let times = settings.triggers.compactMap { trigger -> Date? in
                guard case .daily(let hour, let minute) = trigger else { return nil }
                return Calendar.current.nextDate(
                    after: now, matching: DateComponents(hour: Int(hour), minute: Int(minute)),
                    matchingPolicy: .nextTime)
            }
            return times.min().map { Int64($0.timeIntervalSince1970 * 1000) }
        }

        // MARK: Folders as sides (SPEC §6.21)

        /// Where a location's files are in `PreviewWorld`: under its own ID,
        /// or for a folder of a location under the location's, below the
        /// folder.
        struct Shelf: Sendable {
            var location: Int64
            /// Empty, or the folder with a slash after it.
            var prefix = ""

            func path(_ path: String) -> String { prefix + path }
        }

        static func shelf(_ locationId: Int64, _ context: Context) -> Shelf {
            let found = context.setup.read { state in state.locations.first { $0.id == locationId } }
            guard let found, found.hidden, let parent = found.parentLocationId else {
                return Shelf(location: locationId)
            }
            let folder = SyncPlaces.folder(of: found)
            return Shelf(location: parent, prefix: folder.isEmpty ? "" : folder + "/")
        }

        /// The files a side holds, by their paths inside the side.
        static func files(_ locationId: Int64, _ context: Context) -> [String: PreviewWorld.Node] {
            let shelf = shelf(locationId, context)
            let all = context.world.state.withLock { $0.files[shelf.location] ?? [:] }
            guard !shelf.prefix.isEmpty else { return all }
            var inside: [String: PreviewWorld.Node] = [:]
            for (path, node) in all where path.hasPrefix(shelf.prefix) {
                inside[String(path.dropFirst(shelf.prefix.count))] = node
            }
            return inside
        }

        static func index(of syncId: Int64, in state: State) throws -> Int {
            guard let index = state.syncs.firstIndex(where: { $0.record.id == syncId }) else {
                throw error(.notFound, "sync.not-found")
            }
            return index
        }

        // MARK: Folders (SPEC §6.12)

        /// Whether two locations are one folder, or one inside the other.
        static func nested(_ a: LocationRecord, _ b: LocationRecord) -> Bool {
            guard a.kind == b.kind, a.connectionId == b.connectionId, a.vaultId == b.vaultId else { return false }
            if a.id == b.id || a.path == b.path { return true }
            let first = a.path.hasSuffix("/") ? a.path : a.path + "/"
            let second = b.path.hasSuffix("/") ? b.path : b.path + "/"
            return first.hasPrefix(second) || second.hasPrefix(first) || a.path.isEmpty || b.path.isEmpty
        }

        func check(_ context: Context, hub: Int64, targets: [Int64], except: Int64?) throws -> [SyncWarning] {
            let locations = context.setup.read { $0.locations }
            func location(_ id: Int64) throws -> LocationRecord {
                guard let found = locations.first(where: { $0.id == id }) else {
                    throw Self.error(.notFound, "location.not-found")
                }
                return found
            }
            // The top of all of a server's shares is no folder (SPEC §8.11).
            if ([hub] + targets).contains(where: { context.world.isShareTop(ItemPlace(locationId: $0, path: "")) }) {
                throw Self.error(.unsupported, "sync.side.all-shares")
            }
            let hubLocation = try location(hub)
            let targetLocations = try targets.map(location)
            for (index, target) in targetLocations.enumerated() {
                if Self.nested(hubLocation, target) { throw Self.error(.conflict, SyncCode.overlap, path: target.name) }
                for other in targetLocations[(index + 1)...] where Self.nested(other, target) {
                    throw Self.error(.conflict, SyncCode.overlap, path: target.name)
                }
            }
            return try read(context) { state in
                var warnings: [SyncWarning] = []
                for entry in state.syncs where entry.record.id != except {
                    let theirs = [entry.record.settings.hubLocationId] + entry.targets.map(\.locationId)
                    for id in theirs {
                        guard let other = locations.first(where: { $0.id == id }) else { continue }
                        let overlaps = ([hubLocation] + targetLocations).contains {
                            $0.id != other.id && $0.path != other.path && Self.nested($0, other)
                        }
                        if overlaps { warnings.append(SyncWarning(syncId: entry.record.id, locationId: id)) }
                    }
                }
                return warnings
            }
        }

        // MARK: Making and changing

        func add(_ context: Context, draft: SyncDraft) throws -> SyncCreated {
            let name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { throw Self.error(.unsupported, "sync.name.empty") }
            let warnings = try check(context, hub: draft.hubLocationId, targets: draft.targetLocationIds, except: nil)
            let hubFiles = Self.files(draft.hubLocationId, context)
            let targetFiles = draft.targetLocationIds.map { Self.files($0, context) }
            return change(context) { state in
                state.nextId += 1
                let id = state.nextId
                var entry = Entry(
                    record: SyncRecord(
                        id: id, settings: draft.with(name: name), needsPreview: false,
                        position: Int64(state.syncs.count),
                        createdMs: Self.now, updatedMs: Self.now), targets: [])
                for (index, location) in draft.targetLocationIds.enumerated() {
                    state.nextId += 1
                    let pair = state.nextId
                    entry.targets.append(
                        Self.target(pair: pair, sync: id, location: location, position: entry.targets.count))
                    state.plans[pair] = Self.firstRunPlan(
                        hub: hubFiles, target: targetFiles[index], mode: draft.mode, review: draft.reviewFirstRun)
                }
                state.syncs.append(entry)
                return SyncCreated(sync: overview(entry, in: state), warnings: warnings)
            }
        }

        /// The plan of a pair that has never run: copy what one side lacks,
        /// note what both hold, delete nothing (SPEC §6.10). It asks only
        /// when the sync reviews its first run, or when the two folders
        /// have nothing in common (D-19); the stand-in's files have no
        /// content to differ, so it raises no first-run conflicts.
        static func firstRunPlan(
            hub: [String: PreviewWorld.Node], target: [String: PreviewWorld.Node], mode: SyncMode, review: Bool
        ) -> Plan {
            var plan = Plan(guards: review ? [guardRecord("first_run")] : [], copiesFiles: true)
            var toTarget: UInt64 = 0
            var toHub: UInt64 = 0
            var bytesToTarget: UInt64 = 0
            var bytesToHub: UInt64 = 0
            var hubFiles: UInt64 = 0
            var targetFiles: UInt64 = 0
            for (path, node) in hub.sorted(by: { $0.key < $1.key }) where node.kind == .file {
                hubFiles += 1
                if target[path] == nil {
                    toTarget += 1
                    bytesToTarget += node.size ?? 0
                    plan.items.append(item(path, .copy, .target, node.size ?? 0, "new_on_hub"))
                } else {
                    plan.items.append(item(path, .record, nil, 0, "already_in_sync", change: false))
                }
            }
            for (path, node) in target.sorted(by: { $0.key < $1.key }) where node.kind == .file {
                targetFiles += 1
                guard hub[path] == nil, mode == .twoWay else { continue }
                toHub += 1
                bytesToHub += node.size ?? 0
                plan.items.append(item(path, .copy, .hub, node.size ?? 0, "new_on_target"))
            }
            plan.summary = summary(
                toTarget: toTarget, toHub: toHub, bytesToTarget: bytesToTarget, bytesToHub: bytesToHub,
                hubFiles: hubFiles,
                targetFiles: targetFiles)
            let shared = plan.items.contains { $0.action == .record }
            if !review, !shared, toHub > 0, toTarget > 0 {
                plan.guards = [guardRecord("unrelated_folders", toHub: toHub, toTarget: toTarget)]
            }
            return plan
        }

        // MARK: Runs

        func preview(_ context: Context, syncId: Int64) throws -> PreviewSyncPlan {
            let locked = Self.lockedLocations(context)
            return try read(context) { state in
                let entry = state.syncs[try Self.index(of: syncId, in: state)]
                var pairs: [PairPlan] = []
                var items: [Int64: [PlanItemRecord]] = [:]
                for target in entry.targets where target.enabled {
                    let plan = state.plans[target.pairId] ?? Plan()
                    let waits =
                        locked.contains(target.locationId) || locked.contains(entry.record.settings.hubLocationId)
                    pairs.append(
                        PairPlan(
                            pairId: target.pairId, locationId: target.locationId, waiting: waits ? "locked" : nil,
                            summary: waits ? Self.summary() : plan.summary, guards: waits ? [] : plan.guards,
                            firstRun: target.firstRun, items: waits ? 0 : UInt32(plan.items.count),
                            changes: waits ? 0 : UInt32(plan.items.count { $0.isChange }),
                            issues: UInt32(entry.issues.count { $0.pairId == target.pairId })))
                    items[target.pairId] = waits ? [] : plan.items
                }
                return PreviewSyncPlan(sync: syncId, plans: pairs, items: items)
            }
        }

        static func lockedLocations(_ context: Context) -> Set<Int64> {
            context.setup.read { state in
                Set(state.vaults.filter { !$0.unlocked }.compactMap(\.record.locationId))
            }
        }

        func start(_ context: Context, syncId: Int64, trigger: RunTrigger, approving: Int64? = nil) throws
            -> PreviewSyncRun
        {
            let runId = try change(context) { state -> Int64 in
                let index = try Self.index(of: syncId, in: state)
                guard state.syncs[index].record.settings.enabled else {
                    throw Self.error(.unsupported, SyncCode.disabled)
                }
                if let approving, state.pending[syncId] != approving {
                    throw Self.error(.conflict, SyncCode.notStopped)
                }
                state.nextId += 1
                state.syncs[index].running = true
                state.runs.append(Self.run(id: state.nextId, sync: syncId, trigger: trigger, started: Self.now))
                return state.nextId
            }
            let run = PreviewSyncRun(id: runId, sync: syncId, trigger: trigger)
            // What the run being approved recorded: the guards it may pass.
            let allowed = state.withLock { state -> Approved in
                state.active[syncId] = run
                guard let approving else { return .nothing }
                return .guards((state.pairs[approving] ?? []).reduce(into: [:]) { $0[$1.pairId] = $1.guards })
            }
            run.begin { [self] in
                await perform(context, run: run, syncId: syncId, trigger: trigger, approved: allowed)
            }
            return run
        }

        /// What a run may do without asking.
        enum Approved: Sendable {
            /// Any guard stops it.
            case nothing
            /// The guards an earlier run recorded, by pair: those, with no
            /// more removals, do not stop it. Anything more does (P9).
            case guards([Int64: [SyncGuard]])
            /// The sample run that is already under way.
            case everything

            func covers(_ guards: [SyncGuard], pair: Int64) -> Bool {
                switch self {
                case .nothing: return guards.isEmpty
                case .everything: return true
                case .guards(let recorded):
                    let seen = recorded[pair] ?? []
                    return guards.allSatisfy { now in
                        seen.contains {
                            $0.code == now.code && $0.side == now.side && (now.removes ?? 0) <= ($0.removes ?? 0)
                        }
                    }
                }
            }
        }

        private func perform(
            _ context: Context, run: PreviewSyncRun, syncId: Int64, trigger: RunTrigger, approved: Approved
        )
            async -> RunOutcome
        {
            let world = context.world
            let pace = self.pace
            func pause(_ parts: Int = 1) async {
                if pace > .zero { try? await Task.sleep(for: pace * parts) }
            }
            world.send(.syncsChanged)
            world.send(.syncRunStarted(runId: run.number, syncId: syncId, trigger: trigger))
            let locked = Self.lockedLocations(context)
            let (entry, plans) = state.withLock { state in
                let entry = state.syncs.first { $0.record.id == syncId }
                return (entry, state.plans)
            }
            guard let entry else { return finish(context, run: run, syncId: syncId, pairs: [], result: .failed) }
            let hub = entry.record.settings.hubLocationId
            let hubShelf = Self.shelf(hub, context)

            // Scan and plan every target before anything is applied (SPEC §6.20, 20).
            var outcomes: [PairState] = []
            var stopped = false
            for target in entry.targets where target.enabled {
                world.send(.syncPairScanning(runId: run.number, pairId: target.pairId))
                await pause(2)
                if locked.contains(target.locationId) || locked.contains(hub) {
                    outcomes.append(PairState(pairId: target.pairId, result: .waiting, detail: "locked"))
                    continue
                }
                let plan = plans[target.pairId] ?? Plan()
                world.send(
                    .syncPairPlanned(
                        runId: run.number, pairId: target.pairId, summary: plan.summary, guards: plan.guards))
                if !approved.covers(plan.guards, pair: target.pairId) { stopped = true }
                outcomes.append(PairState(pairId: target.pairId, result: .done, plan: plan))
            }
            if stopped {
                for index in outcomes.indices
                where outcomes[index].result == .done && !outcomes[index].plan.guards.isEmpty {
                    outcomes[index].result = .stoppedByGuard
                    outcomes[index].detail = outcomes[index].plan.guards.map(\.code).joined(separator: ",")
                }
                return finish(context, run: run, syncId: syncId, pairs: outcomes, result: .stoppedByGuard)
            }

            // Apply.
            var cancelled = false
            for index in outcomes.indices where outcomes[index].result == .done {
                let pairId = outcomes[index].pairId
                let plan = outcomes[index].plan
                let target = Self.shelf(entry.targets.first { $0.pairId == pairId }?.locationId ?? 0, context)
                for item in plan.items where item.isChange {
                    if run.isCancelled() {
                        cancelled = true
                        break
                    }
                    let itemId = state.withLock { state -> Int64 in
                        state.nextId += 1
                        return state.nextId
                    }
                    world.send(
                        .syncItemStarted(
                            runId: run.number, pairId: pairId, itemId: itemId, path: item.path, action: item.action,
                            side: item.side, bytes: item.bytes))
                    await pause()
                    if item.bytes > 0 {
                        world.send(
                            .syncItemProgress(
                                runId: run.number, itemId: itemId, bytesDone: item.bytes / 2, bytesTotal: item.bytes))
                        await pause()
                    }
                    apply(
                        item, plan: plan, pair: pairId, hub: hubShelf, target: target, run: run.number, itemId: itemId,
                        world)
                    world.send(
                        .syncItemFinished(
                            runId: run.number, pairId: pairId, itemId: itemId, path: item.path, state: .done, code: nil)
                    )
                    outcomes[index].done += 1
                }
                if cancelled { break }
                state.withLock { state in
                    for raised in plan.raises {
                        let conflict = raised.with(runId: run.number)
                        state.conflicts.append(conflict)
                        world.send(
                            .syncConflictRaised(
                                runId: run.number, pairId: pairId, path: conflict.path, kind: conflict.kind,
                                resolution: nil))
                    }
                    outcomes[index].openConflicts = UInt64(plan.raises.count)
                    // What was planned is done: the next plan is empty (promise P3).
                    state.plans[pairId] = Plan(
                        summary: Self.summary(hubFiles: plan.summary.hubFiles, targetFiles: plan.summary.targetFiles))
                }
                if !plan.raises.isEmpty { outcomes[index].result = .doneWithIssues }
            }
            if cancelled {
                return finish(context, run: run, syncId: syncId, pairs: outcomes, result: .failed, code: "cancelled")
            }
            let issues = outcomes.contains { $0.result == .doneWithIssues } || !entry.issues.isEmpty
            let waiting = !outcomes.isEmpty && outcomes.allSatisfy { $0.result == .waiting }
            return finish(
                context, run: run, syncId: syncId, pairs: outcomes,
                result: waiting ? .waiting : issues ? .doneWithIssues : .done)
        }

        /// Does one item: writes its row, and moves the sample files and trash.
        private func apply(
            _ item: PlanItemRecord, plan: Plan, pair: Int64, hub: Shelf, target: Shelf, run: Int64, itemId: Int64,
            _ world: PreviewWorld
        ) {
            if plan.copiesFiles, item.action == .copy, let side = item.side {
                let (from, to) = side == .target ? (hub, target) : (target, hub)
                world.state.withLock { files in
                    guard let node = files.files[from.location]?[from.path(item.path)] else { return }
                    let arrives = to.path(item.path)
                    for crumb in FileNames.crumbs(of: FileNames.parent(of: arrives))
                    where files.files[to.location]?[crumb.path] == nil {
                        files.files[to.location, default: [:]][crumb.path] = PreviewWorld.Node(
                            kind: .folder, size: nil, modifiedMs: node.modifiedMs)
                    }
                    files.files[to.location, default: [:]][arrives] = node
                }
            }
            state.withLock { state in
                let now = Self.now
                state.items[run, default: []].append(
                    RunItemRecord(
                        id: itemId, pairId: pair, path: item.path, fromPath: item.fromPath, action: item.action,
                        side: item.side, state: .done, bytes: item.bytes, bytesDone: item.bytes, attempts: 1,
                        errorCode: nil, detail: item.reason, startedMs: now, finishedMs: now))
                if item.action == .trash, let side = item.side {
                    state.trash.insert(
                        TrashRecord(
                            id: itemId, pairId: pair, side: side, originalPath: item.path,
                            trashPath: ".sync-trash/today/" + item.path, isFolder: false, size: 48_000,
                            trashedMs: now, expiresMs: now + 30 * 86_400_000), at: 0)
                }
            }
        }

        private func finish(
            _ context: Context, run: PreviewSyncRun, syncId: Int64, pairs: [PairState], result: RunResult,
            code: String? = nil
        ) -> RunOutcome {
            let record = state.withLock { state -> RunRecord in
                let now = Self.now
                let items = state.items[run.number] ?? []
                let toTarget = items.filter { $0.action == .copy && $0.side == .target }
                let toHub = items.filter { $0.action == .copy && $0.side == .hub }
                let counts = Self.counts(
                    toTarget: UInt64(toTarget.count), toHub: UInt64(toHub.count),
                    trashed: UInt64(items.count { $0.action == .trash || $0.action == .delete }),
                    conflicts: pairs.reduce(0) { $0 + $1.openConflicts },
                    bytesToTarget: toTarget.reduce(0) { $0 + $1.bytes }, bytesToHub: toHub.reduce(0) { $0 + $1.bytes })
                let detail = pairs.compactMap(\.detail).first
                var record = Self.run(id: run.number, sync: syncId, trigger: .manual, started: now)
                if let index = state.runs.firstIndex(where: { $0.id == run.number }) {
                    record = state.runs[index].ended(
                        at: now, result: result, detail: detail, error: code, counts: counts)
                    state.runs[index] = record
                }
                if let index = state.syncs.firstIndex(where: { $0.record.id == syncId }) {
                    state.syncs[index].running = false
                    if result != .stoppedByGuard {
                        state.syncs[index].record = state.syncs[index].record.with(needsPreview: false)
                    }
                    for outcome in pairs {
                        guard let at = state.syncs[index].targets.firstIndex(where: { $0.pairId == outcome.pairId })
                        else { continue }
                        let finished = outcome.result == .done || outcome.result == .doneWithIssues
                        state.syncs[index].targets[at] = state.syncs[index].targets[at].with(
                            firstRun: finished ? false : nil,
                            last: (run.number, now, outcome.result, outcome.detail), success: finished ? now : nil)
                    }
                }
                if result == .stoppedByGuard { state.pending[syncId] = run.number } else { state.pending[syncId] = nil }
                state.pairs[run.number] = pairs.map(\.outcome)
                if state.active[syncId] === run { state.active[syncId] = nil }
                run.finished()
                return record
            }
            let world = context.world
            for pair in pairs {
                world.send(
                    .syncPairFinished(runId: run.number, pairId: pair.pairId, result: pair.result, detail: pair.detail))
            }
            world.send(.syncRunFinished(runId: run.number, syncId: syncId, result: result, counts: record.counts))
            world.send(.syncsChanged)
            return RunOutcome(run: record, pairs: pairs.map(\.outcome), needsApproval: result == .stoppedByGuard)
        }

        /// Plays the sample sync that is "running" (ID 2) from where it stands,
        /// so that the list has live progress to show. Once per process.
        func animate(_ context: Context) -> PreviewSyncRun? {
            let wanted = change(context) { state -> Bool in
                guard !state.animated, state.pace > .zero,
                    state.syncs.contains(where: { $0.record.id == 2 && $0.running })
                else { return false }
                state.animated = true
                return true
            }
            guard wanted else { return nil }
            let run = PreviewSyncRun(id: 2001, sync: 2, trigger: .onOpen)
            state.withLock { $0.active[2] = run }
            run.begin { [self] in
                await perform(context, run: run, syncId: 2, trigger: .onOpen, approved: .everything)
            }
            return run
        }
    }

    /// One target of a run while the stand-in works on it.
    struct PairState: Sendable {
        var pairId: Int64
        var result: RunResult
        var detail: String?
        var plan = PreviewSyncs.Plan()
        var done: UInt64 = 0
        var openConflicts: UInt64 = 0

        var outcome: PairOutcome {
            PairOutcome(
                pairId: pairId, result: result, detail: detail, guards: result == .stoppedByGuard ? plan.guards : [],
                summary: plan.summary, done: done, failed: 0, skipped: 0, conflicts: openConflicts,
                openConflicts: openConflicts, issues: 0)
        }
    }

    // The generated records cannot be changed in place, so the stand-in, and
    // the tests, make changed copies.

    extension SyncDraft {
        func with(
            name: String? = nil, targets: [Int64]? = nil, mode: SyncMode? = nil, triggers: [SyncTrigger]? = nil,
            conditions: SyncConditions?? = nil, enabled: Bool? = nil
        ) -> SyncDraft {
            SyncDraft(
                name: name ?? self.name, hubLocationId: hubLocationId, targetLocationIds: targets ?? targetLocationIds,
                mode: mode ?? self.mode, conflictRule: conflictRule, triggers: triggers ?? self.triggers,
                conditions: conditions ?? self.conditions, filterText: filterText, includeGit: includeGit,
                maxFileSize: maxFileSize, oldestModifiedMs: oldestModifiedMs, mobileMaxSize: mobileMaxSize,
                guardPercent: guardPercent, trashDays: trashDays, useTrash: useTrash, enabled: enabled ?? self.enabled,
                reviewFirstRun: reviewFirstRun)
        }
    }

    extension SyncRecord {
        func with(
            settings: SyncDraft? = nil, needsPreview: Bool? = nil, position: Int64? = nil, updatedMs: Int64? = nil
        )
            -> SyncRecord
        {
            SyncRecord(
                id: id, settings: settings ?? self.settings, needsPreview: needsPreview ?? self.needsPreview,
                position: position ?? self.position, createdMs: createdMs, updatedMs: updatedMs ?? self.updatedMs)
        }
    }

    extension SyncTarget {
        func with(
            enabled: Bool? = nil, firstRun: Bool? = nil,
            last: (run: Int64, at: Int64, result: RunResult, detail: String?)? = nil, success: Int64? = nil
        ) -> SyncTarget {
            SyncTarget(
                pairId: pairId, syncId: syncId, locationId: locationId, position: position,
                enabled: enabled ?? self.enabled, firstRun: firstRun ?? self.firstRun,
                lastRunId: last?.run ?? lastRunId, lastRunMs: last?.at ?? lastRunMs,
                lastResult: last?.result ?? lastResult, lastDetail: last.map(\.detail) ?? lastDetail,
                lastSuccessMs: success ?? lastSuccessMs)
        }
    }

    extension RunRecord {
        func ended(at: Int64, result: RunResult, detail: String?, error: String?, counts: RunCounts) -> RunRecord {
            RunRecord(
                id: id, syncId: syncId, trigger: trigger, startedMs: startedMs, endedMs: at, result: result,
                detail: detail, errorCode: error, counts: counts, itemsPruned: itemsPruned)
        }
    }

    extension ConflictRecord {
        func with(runId: Int64? = nil, settled: (how: ConflictResolution, at: Int64)? = nil) -> ConflictRecord {
            ConflictRecord(
                id: id, pairId: pairId, syncId: syncId, hubLocationId: hubLocationId,
                targetLocationId: targetLocationId, path: path, kind: kind, isFolder: isFolder, hub: hub,
                target: target,
                keptCopy: keptCopy, open: settled == nil ? open : false, resolution: settled?.how ?? resolution,
                runId: runId ?? self.runId, raisedMs: raisedMs, resolvedMs: settled?.at ?? resolvedMs)
        }
    }

    /// A plan the stand-in worked out: the same pages the core's gives.
    final class PreviewSyncPlan: SyncPreviewProtocol {
        private let sync: Int64
        private let plans: [PairPlan]
        private let all: [Int64: [PlanItemRecord]]

        init(sync: Int64, plans: [PairPlan], items: [Int64: [PlanItemRecord]]) {
            self.sync = sync
            self.plans = plans
            self.all = items
        }

        func syncId() -> Int64 { sync }
        func pairs() -> [PairPlan] { plans }
        func isEmpty() -> Bool { plans.allSatisfy { $0.changes == 0 } }

        func items(pairId: Int64, offset: UInt32, limit: UInt32, changesOnly: Bool) -> PlanPage {
            let wanted = (all[pairId] ?? []).filter { !changesOnly || $0.isChange }
            let start = min(Int(offset), wanted.count)
            let end = min(start + Int(limit), wanted.count)
            return PlanPage(
                items: Array(wanted[start..<end]), nextOffset: end < wanted.count ? UInt32(end) : nil,
                total: UInt32(wanted.count))
        }
    }

    /// A run of the stand-in: it says which sync it is, can be cancelled,
    /// and can be waited for.
    final class PreviewSyncRun: SyncRunProtocol {
        private let run: Int64
        private let sync: Int64
        private let startedBy: RunTrigger
        private let state = Mutex<(cancelled: Bool, finished: Bool, task: Task<RunOutcome, Never>?)>(
            (false, false, nil))

        init(id: Int64, sync: Int64, trigger: RunTrigger) {
            run = id
            self.sync = sync
            startedBy = trigger
        }

        /// The run's ID, which the stand-in knows from the start.
        var number: Int64 { run }

        func begin(_ work: @escaping @Sendable () async -> RunOutcome) {
            state.withLock { $0.task = Task { await work() } }
        }

        func finished() { state.withLock { $0.finished = true } }

        func cancel() { state.withLock { $0.cancelled = true } }
        /// The core's way to stop a run whose time is up (unattended
        /// sync). The app does not call it yet; the stand-in stops as it
        /// does for a cancel.
        func expire() { cancel() }
        func id() -> UInt64 { UInt64(run) }
        func runId() -> Int64? { run }
        func syncId() -> Int64 { sync }
        func trigger() -> RunTrigger { startedBy }
        func isCancelled() -> Bool { state.withLock { $0.cancelled } }
        func isFinished() -> Bool { state.withLock { $0.finished } }

        func wait() async throws -> RunOutcome {
            guard let task = state.withLock({ $0.task }) else {
                throw PreviewSyncs.error(.internal, "preview.run.not-started")
            }
            return await task.value
        }
    }

    // MARK: Records, with everything a screen does not look at filled in

    extension PreviewSyncs {
        static func summary(
            toTarget: UInt64 = 0, toHub: UInt64 = 0, bytesToTarget: UInt64 = 0, bytesToHub: UInt64 = 0,
            removesOnTarget: UInt64 = 0, removesOnHub: UInt64 = 0, conflicts: UInt64 = 0, openConflicts: UInt64 = 0,
            skips: UInt64 = 0, hubFiles: UInt64 = 0, targetFiles: UInt64 = 0
        ) -> PlanSummary {
            PlanSummary(
                copyToTarget: toTarget, copyToHub: toHub, bytesToTarget: bytesToTarget, bytesToHub: bytesToHub,
                removesOnTarget: removesOnTarget, removesOnHub: removesOnHub, renames: 0, createDirs: 0, removeDirs: 0,
                conflicts: conflicts, openConflicts: openConflicts, skips: skips, hubFiles: hubFiles,
                targetFiles: targetFiles, changes: toTarget + toHub + removesOnTarget + removesOnHub)
        }

        static func counts(
            toTarget: UInt64 = 0, toHub: UInt64 = 0, trashed: UInt64 = 0, conflicts: UInt64 = 0, skipped: UInt64 = 0,
            failed: UInt64 = 0, bytesToTarget: UInt64 = 0, bytesToHub: UInt64 = 0
        ) -> RunCounts {
            RunCounts(
                filesToTarget: toTarget, filesToHub: toHub, trashed: trashed, renamed: 0, conflicts: conflicts,
                skipped: skipped, failed: failed, bytesToTarget: bytesToTarget, bytesToHub: bytesToHub)
        }

        static func run(
            id: Int64, sync: Int64, trigger: RunTrigger, started: Int64, took: Int64? = nil, result: RunResult? = nil,
            detail: String? = nil, error: String? = nil, counts: RunCounts = PreviewSyncs.counts()
        ) -> RunRecord {
            RunRecord(
                id: id, syncId: sync, trigger: trigger, startedMs: started, endedMs: took.map { started + $0 },
                result: result, detail: detail, errorCode: error, counts: counts, itemsPruned: false)
        }

        static func target(
            pair: Int64, sync: Int64, location: Int64, position: Int, firstRun: Bool = true, last: RunRecord? = nil,
            result: RunResult? = nil, detail: String? = nil
        ) -> SyncTarget {
            SyncTarget(
                pairId: pair, syncId: sync, locationId: location, position: Int64(position), enabled: true,
                firstRun: firstRun, lastRunId: last?.id, lastRunMs: last?.endedMs, lastResult: result ?? last?.result,
                lastDetail: detail ?? last?.detail, lastSuccessMs: result == .done ? last?.endedMs : nil)
        }

        static func item(
            _ path: String, _ action: SyncAction, _ side: SyncSide?, _ bytes: UInt64, _ reason: String,
            change: Bool = true, conflict: ConflictKind? = nil, resolution: ConflictResolution? = nil,
            skip: String? = nil
        ) -> PlanItemRecord {
            PlanItemRecord(
                path: path, action: action, side: side, bytes: bytes, reasonCode: reason,
                reason: reason.replacingOccurrences(of: "_", with: " "), fromPath: nil, conflictKind: conflict,
                resolution: resolution, skipCode: skip, isChange: change)
        }

        static func guardRecord(
            _ code: String, side: SyncSide? = nil, removes: UInt64? = nil, files: UInt64? = nil, percent: UInt8? = nil,
            needed: UInt64? = nil, available: UInt64? = nil, conflicts: UInt64? = nil, toHub: UInt64? = nil,
            toTarget: UInt64? = nil
        ) -> SyncGuard {
            SyncGuard(
                code: code, side: side, removes: removes, files: files, percent: percent, needed: needed,
                available: available, conflicts: conflicts, toHub: toHub, toTarget: toTarget,
                message: code.replacingOccurrences(of: "_", with: " "))
        }

        static func outcome(
            _ pair: Int64, _ result: RunResult, detail: String? = nil, plan: Plan = Plan(), done: UInt64 = 0,
            failed: UInt64 = 0, skipped: UInt64 = 0, conflicts: UInt64 = 0
        ) -> PairOutcome {
            PairOutcome(
                pairId: pair, result: result, detail: detail, guards: plan.guards, summary: plan.summary, done: done,
                failed: failed, skipped: skipped, conflicts: conflicts, openConflicts: conflicts, issues: 0)
        }

        static func conflict(
            id: Int64, pair: Int64, sync: Int64, hub: Int64, target: Int64, path: String, kind: ConflictKind,
            hubSize: UInt64?, targetSize: UInt64?, age: Int64, folder: Bool = false, open: Bool = true,
            resolution: ConflictResolution? = nil, keptCopy: String? = nil
        ) -> ConflictRecord {
            let now = PreviewSyncs.now
            return ConflictRecord(
                id: id, pairId: pair, syncId: sync, hubLocationId: hub, targetLocationId: target, path: path,
                kind: kind,
                isFolder: folder,
                hub: ConflictVersion(size: hubSize, modifiedMs: hubSize == nil ? nil : now - age - 86_400_000),
                target: ConflictVersion(size: targetSize, modifiedMs: targetSize == nil ? nil : now - age - 7_200_000),
                keptCopy: keptCopy, open: open, resolution: resolution, runId: nil, raisedMs: now - age,
                resolvedMs: open ? nil : now - age + 600_000)
        }
    }
#endif

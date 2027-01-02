#if DEBUG
    import FerryCore
    import Foundation

    /// The sync calls, answered from `PreviewSyncs` (PreviewSyncs.swift).
    extension PreviewCore {
        private var context: PreviewSyncs.Context { PreviewSyncs.Context(setup: setup, world: world) }

        /// A run in the history that a test makes up.
        func addRun(_ run: RunRecord) { syncWorld.change(context) { $0.runs.append(run) } }

        func setUtcOffset(minutes: Int32) async throws {
            syncWorld.change(context) { $0.utcOffset = minutes }
        }

        func runDue(appOpened: Bool) async throws -> [any SyncRunProtocol] {
            guard appOpened, let run = syncWorld.animate(context) else { return [] }
            return [run]
        }

        func runningSyncs() async -> [any SyncRunProtocol] {
            syncWorld.state.withLock { state in
                state.active.values.filter { !$0.isFinished() }.sorted { $0.number < $1.number }
            }
        }

        // MARK: Syncs

        func syncs() async throws -> [SyncOverview] {
            try await PreviewLate.wait()
            return try syncWorld.read(context) { state in
                state.syncs.sorted { $0.record.position < $1.record.position }.map { syncWorld.overview($0, in: state) }
            }
        }

        func sync(id: Int64) async throws -> SyncOverview {
            try syncWorld.read(context) { state in
                syncWorld.overview(state.syncs[try PreviewSyncs.index(of: id, in: state)], in: state)
            }
        }

        func checkSyncFolders(hub: Int64, targets: [Int64], except: Int64?) async throws -> [SyncWarning] {
            try syncWorld.check(context, hub: hub, targets: targets, except: except)
        }

        func addSync(draft: SyncDraft) async throws -> SyncCreated {
            let created = try syncWorld.add(context, draft: draft)
            send(.syncsChanged)
            return created
        }

        func updateSync(id: Int64, draft: SyncDraft) async throws -> SyncOverview {
            let overview = try syncWorld.change(context) { state -> SyncOverview in
                let index = try PreviewSyncs.index(of: id, in: state)
                let name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
                let settings = draft.with(name: name, targets: state.syncs[index].targets.map(\.locationId))
                let record = state.syncs[index].record
                // A sync that has never run has no last plan to differ
                // from: changing it asks for no preview (D-19).
                let hasRun = state.syncs[index].targets.contains { !$0.firstRun }
                let changesPlan =
                    hasRun
                    && (settings.mode != record.settings.mode || settings.filterText != record.settings.filterText)
                if !hasRun, settings.reviewFirstRun != record.settings.reviewFirstRun {
                    for target in state.syncs[index].targets {
                        var plan = state.plans[target.pairId] ?? PreviewSyncs.Plan()
                        plan.guards.removeAll { $0.code == "first_run" }
                        if settings.reviewFirstRun { plan.guards.insert(PreviewSyncs.guardRecord("first_run"), at: 0) }
                        state.plans[target.pairId] = plan
                    }
                }
                state.syncs[index].record = record.with(
                    settings: settings, needsPreview: changesPlan ? true : nil, updatedMs: PreviewSyncs.now)
                return syncWorld.overview(state.syncs[index], in: state)
            }
            send(.syncsChanged)
            return overview
        }

        func setSyncEnabled(id: Int64, enabled: Bool) async throws {
            try syncWorld.change(context) { state in
                let index = try PreviewSyncs.index(of: id, in: state)
                let record = state.syncs[index].record
                state.syncs[index].record = record.with(settings: record.settings.with(enabled: enabled))
            }
            send(.syncsChanged)
        }

        func reorderSyncs(order: [Int64]) async throws {
            syncWorld.change(context) { state in
                for index in state.syncs.indices {
                    let place = order.firstIndex(of: state.syncs[index].record.id) ?? order.count + index
                    state.syncs[index].record = state.syncs[index].record.with(position: Int64(place))
                }
            }
            send(.syncsChanged)
        }

        func resetSync(id: Int64) async throws {
            try syncWorld.change(context) { state in
                let index = try PreviewSyncs.index(of: id, in: state)
                for at in state.syncs[index].targets.indices {
                    state.syncs[index].targets[at] = state.syncs[index].targets[at].with(firstRun: true)
                    let pair = state.syncs[index].targets[at].pairId
                    var plan = state.plans[pair] ?? PreviewSyncs.Plan()
                    // A first run deletes nothing (promise P8): the removals go.
                    plan.items.removeAll { $0.action == .trash || $0.action == .delete }
                    let old = plan.summary
                    plan.summary = PreviewSyncs.summary(
                        toTarget: old.copyToTarget, toHub: old.copyToHub, bytesToTarget: old.bytesToTarget,
                        bytesToHub: old.bytesToHub, hubFiles: old.hubFiles, targetFiles: old.targetFiles)
                    plan.guards =
                        state.syncs[index].record.settings.reviewFirstRun ? [PreviewSyncs.guardRecord("first_run")] : []
                    state.plans[pair] = plan
                }
                state.pending[id] = nil
            }
            send(.syncsChanged)
        }

        func removeSync(id: Int64, emptyTrash: Bool) async throws {
            try syncWorld.change(context) { state in
                if emptyTrash { try PreviewSyncs.refuseIfSkipping(state) }
                let index = try PreviewSyncs.index(of: id, in: state)
                let pairs = Set(state.syncs[index].targets.map(\.pairId))
                state.syncs.remove(at: index)
                state.runs.removeAll { $0.syncId == id }
                state.conflicts.removeAll { $0.syncId == id }
                state.exclusions.removeAll { $0.syncId == id }
                state.skips.removeAll { $0.syncId == id }
                state.trash.removeAll { pairs.contains($0.pairId) }
                state.pending[id] = nil
            }
            send(.syncsChanged)
        }

        func addSyncTarget(syncId: Int64, locationId: Int64) async throws -> SyncTarget {
            let current = try await sync(id: syncId)
            _ = try syncWorld.check(
                context, hub: current.sync.settings.hubLocationId,
                targets: current.targets.map(\.locationId) + [locationId], except: syncId)
            let hubFiles = PreviewSyncs.files(current.sync.settings.hubLocationId, context)
            let targetFiles = PreviewSyncs.files(locationId, context)
            let target = try syncWorld.change(context) { state -> SyncTarget in
                let index = try PreviewSyncs.index(of: syncId, in: state)
                state.nextId += 1
                let target = PreviewSyncs.target(
                    pair: state.nextId, sync: syncId, location: locationId, position: state.syncs[index].targets.count)
                state.syncs[index].targets.append(target)
                let record = state.syncs[index].record
                let settings = record.settings.with(targets: state.syncs[index].targets.map(\.locationId))
                state.syncs[index].record = record.with(settings: settings)
                state.plans[target.pairId] = PreviewSyncs.firstRunPlan(
                    hub: hubFiles, target: targetFiles, mode: settings.mode, review: settings.reviewFirstRun)
                return target
            }
            send(.syncsChanged)
            return target
        }

        func removeSyncTarget(pairId: Int64) async throws {
            syncWorld.change(context) { state in
                for index in state.syncs.indices {
                    guard let at = state.syncs[index].targets.firstIndex(where: { $0.pairId == pairId }) else {
                        continue
                    }
                    state.syncs[index].targets.remove(at: at)
                    let record = state.syncs[index].record
                    state.syncs[index].record = record.with(
                        settings: record.settings.with(targets: state.syncs[index].targets.map(\.locationId)))
                }
            }
            send(.syncsChanged)
        }

        func setSyncTargetEnabled(pairId: Int64, enabled: Bool) async throws {
            syncWorld.change(context) { state in
                for index in state.syncs.indices {
                    guard let at = state.syncs[index].targets.firstIndex(where: { $0.pairId == pairId }) else {
                        continue
                    }
                    state.syncs[index].targets[at] = state.syncs[index].targets[at].with(enabled: enabled)
                }
            }
            send(.syncsChanged)
        }

        /// A folder of a location as a side (SPEC §6.21), as the core makes
        /// one: hidden, of its parent's kind, found again when asked twice,
        /// and a folder of a folder is a folder of the place both are in.
        func addSyncFolder(locationId: Int64, path: String, createFolder: Bool) async throws -> LocationRecord {
            var parent = try setup.read { state -> LocationRecord in
                guard let found = state.locations.first(where: { $0.id == locationId }) else {
                    throw PreviewSetup.error(.notFound, "location.not-found")
                }
                return found
            }
            var folder = path.split(separator: "/").joined(separator: "/")
            if parent.hidden, let above = parent.parentLocationId,
                let place = setup.read({ state in state.locations.first { $0.id == above } })
            {
                folder = FileNames.join(SyncPlaces.folder(of: parent), folder)
                parent = place
            }
            if folder.isEmpty { return parent }
            let place = parent
            let inside = folder
            if let existing = setup.read({ state in
                state.locations.first { $0.hidden && $0.parentLocationId == place.id && $0.parentPath == inside }
            }) {
                return existing
            }
            // The folder is there, or is made, before anything is written.
            try world.state.withLock { state in
                switch state.files[place.id]?[inside]?.kind {
                case .folder: break
                case nil where createFolder:
                    try PreviewWorld.refuseShareLevel(place.id, [inside], in: state)
                    for crumb in FileNames.crumbs(of: inside) where state.files[place.id]?[crumb.path] == nil {
                        state.files[place.id, default: [:]][crumb.path] = PreviewWorld.Node(
                            kind: .folder, size: nil, modifiedMs: PreviewData.now)
                    }
                case nil: throw FerryError.previewNotFound(inside)
                default: throw PreviewSyncs.error(.conflict, "location.path.not-a-folder", path: inside)
                }
            }
            let record = setup.change { state -> LocationRecord in
                state.nextId += 1
                let base = place.path.hasSuffix("/") ? String(place.path.dropLast()) : place.path
                let record = LocationRecord(
                    id: state.nextId, name: place.name + "/" + inside, kind: place.kind,
                    connectionId: place.connectionId,
                    path: place.kind == .vault ? inside : (base.isEmpty ? inside : base + "/" + inside),
                    vaultId: place.vaultId, hasBookmark: false, abilities: place.abilities, probedMs: PreviewData.now,
                    createdMs: PreviewData.now, updatedMs: PreviewData.now, hidden: true,
                    parentLocationId: place.id, parentPath: inside)
                state.locations.append(record)
                return record
            }
            send(.definitionsChanged(what: .locations))
            return record
        }

        // MARK: Runs

        func previewSync(id: Int64) async throws -> any SyncPreviewProtocol {
            let pace = syncWorld.pace
            if pace > .zero { try? await Task.sleep(for: pace) }
            return try syncWorld.preview(context, syncId: id)
        }

        func startSync(id: Int64, trigger: RunTrigger) async throws -> any SyncRunProtocol {
            try syncWorld.start(context, syncId: id, trigger: trigger)
        }

        func approveRun(runId: Int64) async throws -> any SyncRunProtocol {
            let syncId = try syncWorld.read(context) { state -> Int64 in
                guard let found = state.pending.first(where: { $0.value == runId }) else {
                    throw PreviewSyncs.error(.conflict, SyncCode.notStopped)
                }
                return found.key
            }
            return try syncWorld.start(context, syncId: syncId, trigger: .manual, approving: runId)
        }

        func pendingApproval(syncId: Int64) async throws -> RunRecord? {
            try syncWorld.read(context) { state in
                guard let run = state.pending[syncId] else { return nil }
                return state.runs.first { $0.id == run }
            }
        }

        func pendingApprovalDetail(syncId: Int64) async throws -> PendingApproval? {
            try syncWorld.read(context) { state in
                guard let runId = state.pending[syncId], let run = state.runs.first(where: { $0.id == runId }) else {
                    return nil
                }
                let pairs = state.pairs[runId] ?? []
                let targets = state.syncs.first { $0.record.id == syncId }?.targets ?? []
                let guards = pairs.flatMap { pair in
                    pair.guards.map { stop in
                        PendingGuard(
                            pairId: pair.pairId, locationId: targets.first { $0.pairId == pair.pairId }?.locationId,
                            guard: stop)
                    }
                }
                return PendingApproval(run: run, pairs: pairs, guards: guards)
            }
        }

        func syncRunPairs(runId: Int64) async throws -> [PairOutcome] {
            try syncWorld.read(context) { state in
                guard state.runs.contains(where: { $0.id == runId }) else {
                    throw PreviewSyncs.error(.notFound, "sync.run.not-found")
                }
                return state.pairs[runId] ?? []
            }
        }

        func syncRuns(syncId: Int64, after: Int64?, limit: UInt32) async throws -> RunPage {
            try syncWorld.read(context) { state in
                let runs = state.runs.filter { $0.syncId == syncId && (after == nil || $0.id < (after ?? 0)) }
                    .sorted { $0.id > $1.id }
                let page = Array(runs.prefix(Int(limit)))
                return RunPage(runs: page, next: runs.count > page.count ? page.last?.id : nil)
            }
        }

        func syncRun(id: Int64) async throws -> RunRecord {
            try syncWorld.read(context) { state in
                guard let run = state.runs.first(where: { $0.id == id }) else {
                    throw PreviewSyncs.error(.notFound, "sync.run.not-found")
                }
                return run
            }
        }

        func syncRunItems(runId: Int64, state wanted: SyncItemState?, pairId: Int64?, after: Int64?, limit: UInt32)
            async throws -> RunItemPage
        {
            try syncWorld.read(context) { state in
                let items = (state.items[runId] ?? []).filter { item in
                    (wanted == nil || item.state == wanted) && (pairId == nil || item.pairId == pairId)
                        && (after == nil || item.id > (after ?? 0))
                }
                let page = Array(items.prefix(Int(limit)))
                return RunItemPage(items: page, next: items.count > page.count ? page.last?.id : nil)
            }
        }

        func syncRunProgress(runId: Int64) async throws -> RunProgress {
            try syncWorld.read(context) { state in
                let items = state.items[runId] ?? []
                return RunProgress(
                    planned: 0, running: 0, done: UInt64(items.count { $0.state == .done }),
                    failed: UInt64(items.count { $0.state == .failed }),
                    skipped: UInt64(items.count { $0.state == .skipped }),
                    bytesTotal: items.reduce(0) { $0 + $1.bytes }, bytesDone: items.reduce(0) { $0 + $1.bytesDone })
            }
        }

        func syncIssues(syncId: Int64, after: Int64?, limit: UInt32) async throws -> IssuePage {
            try syncWorld.read(context) { state in
                IssuePage(issues: state.syncs[try PreviewSyncs.index(of: syncId, in: state)].issues, next: nil)
            }
        }

        // MARK: Conflicts

        func conflicts(syncId: Int64?, openOnly: Bool, after: Int64?, limit: UInt32) async throws -> ConflictPage {
            try syncWorld.read(context) { state in
                let found = state.conflicts.filter { conflict in
                    (syncId == nil || conflict.syncId == syncId) && (!openOnly || conflict.open)
                        && (after == nil || conflict.id < (after ?? 0))
                }
                .sorted { $0.raisedMs > $1.raisedMs }
                let page = Array(found.prefix(Int(limit)))
                    .map { PreviewSyncs.marked($0, skipping: state.skipping && $0.open) }
                return ConflictPage(conflicts: page, next: found.count > page.count ? page.last?.id : nil)
            }
        }

        func openConflictCount(syncId: Int64?) async throws -> UInt64 {
            try syncWorld.read(context) { state in
                UInt64(state.conflicts.count { $0.open && (syncId == nil || $0.syncId == syncId) })
            }
        }

        func resolveConflict(id: Int64, choice: ConflictChoice) async throws -> Bool {
            let pace = syncWorld.pace
            if pace > .zero { try? await Task.sleep(for: pace) }
            try syncWorld.change(context) { state in
                try PreviewSyncs.refuseIfSkipping(state)
                guard let index = state.conflicts.firstIndex(where: { $0.id == id }) else {
                    throw PreviewSyncs.error(.notFound, "sync.conflict.not-found")
                }
                guard state.conflicts[index].open else {
                    throw PreviewSyncs.error(.conflict, SyncCode.conflictResolved)
                }
                if state.conflicts[index].isFolder && choice != .keepBoth {
                    throw PreviewSyncs.error(.unsupported, SyncCode.conflictNeedsKeepBoth)
                }
                let how: ConflictResolution =
                    switch choice {
                    case .keepHub: .keepHub
                    case .keepTarget: .keepTarget
                    case .keepBoth: .keepBoth
                    }
                state.conflicts[index] = state.conflicts[index].with(settled: (how, PreviewSyncs.now))
            }
            send(.syncsChanged)
            return true
        }

        // MARK: Trash

        func syncTrash(pairId: Int64, after: Int64?, limit: UInt32) async throws -> TrashPage {
            try syncWorld.read(context) { state in
                TrashPage(entries: state.trash.filter { $0.pairId == pairId }, next: nil)
            }
        }

        func syncTrashSummary(syncId: Int64) async throws -> TrashSummary {
            try syncWorld.read(context) { state in
                let pairs = Set(state.syncs[try PreviewSyncs.index(of: syncId, in: state)].targets.map(\.pairId))
                let entries = state.trash.filter { pairs.contains($0.pairId) }
                return TrashSummary(entries: UInt64(entries.count), bytes: entries.reduce(0) { $0 + ($1.size ?? 0) })
            }
        }

        func restoreTrash(pairId: Int64, trashId: Int64) async throws {
            try syncWorld.change(context) { state in
                guard let index = state.trash.firstIndex(where: { $0.id == trashId && $0.pairId == pairId }) else {
                    throw PreviewSyncs.error(.notFound, "sync.trash.not-found")
                }
                // One sample entry has something where it was, to see the refusal.
                if state.trash[index].originalPath.hasSuffix("Old pier.png") {
                    throw PreviewSyncs.error(.conflict, SyncCode.trashInTheWay, path: state.trash[index].originalPath)
                }
                state.trash.remove(at: index)
            }
        }

        func emptySyncTrash(syncId: Int64) async throws -> UInt64 {
            try syncWorld.change(context) { state in
                try PreviewSyncs.refuseIfSkipping(state)
                let pairs = Set(state.syncs[try PreviewSyncs.index(of: syncId, in: state)].targets.map(\.pairId))
                let before = state.trash.count
                state.trash.removeAll { pairs.contains($0.pairId) }
                return UInt64(before - state.trash.count)
            }
        }

        // MARK: Exclusions

        func exclusions(syncId: Int64) async throws -> [ExclusionRecord] {
            try syncWorld.read(context) { state in state.exclusions.filter { $0.syncId == syncId } }
        }

        func exclude(syncId: Int64, pairId: Int64?, path: String, isFolder: Bool, removeCopies: Bool) async throws
            -> ExcludeOutcome
        {
            try syncWorld.change(context) { state in
                if removeCopies { try PreviewSyncs.refuseIfSkipping(state) }
                _ = try PreviewSyncs.index(of: syncId, in: state)
                state.nextId += 1
                let record = ExclusionRecord(
                    id: state.nextId, syncId: syncId, pairId: pairId, path: path, isFolder: isFolder,
                    keptCopies: !removeCopies, createdMs: PreviewSyncs.now)
                state.exclusions.append(record)
                return ExcludeOutcome(
                    exclusions: [record], removed: removeCopies ? (isFolder ? 12 : 1) : 0,
                    freed: removeCopies ? (isFolder ? 48_000_000 : 2_400_000) : 0, kept: [])
            }
        }

        func include(exclusionId: Int64) async throws {
            try syncWorld.change(context) { state in
                guard let index = state.exclusions.firstIndex(where: { $0.id == exclusionId }) else {
                    throw PreviewSyncs.error(.notFound, "sync.exclusion.not-found")
                }
                state.exclusions.remove(at: index)
            }
        }

        // MARK: Skipped folders

        func skippedFolders(syncId: Int64) async throws -> [SkippedFolder] {
            try syncWorld.read(context) { state in state.skips.filter { $0.syncId == syncId } }
        }

        func skipFolder(syncId: Int64, pairId: Int64?, path: String) async throws {
            try syncWorld.change(context) { state in
                let entry = state.syncs[try PreviewSyncs.index(of: syncId, in: state)]
                let hub = entry.record.settings.hubLocationId
                for target in entry.targets where pairId == nil || target.pairId == pairId {
                    let location = pairId == nil ? hub : target.locationId
                    if state.readOnly.contains(location) {
                        throw PreviewSyncs.error(.permission, SyncCode.skipReadOnly, path: path)
                    }
                    state.skips.removeAll {
                        $0.pairId == target.pairId && $0.path == path && $0.locationId == location
                    }
                    state.skips.append(
                        SkippedFolder(
                            syncId: syncId, pairId: target.pairId, side: pairId == nil ? .hub : .target,
                            locationId: location, path: path, isGone: false, sinceMs: PreviewSyncs.now))
                }
            }
            send(.syncsChanged)
        }

        func unskipFolder(syncId: Int64, pairId: Int64?, path: String) async throws -> UnskipOutcome {
            let outcome = try syncWorld.change(context) { state -> UnskipOutcome in
                _ = try PreviewSyncs.index(of: syncId, in: state)
                let files = Set(
                    state.skips.filter {
                        $0.syncId == syncId && $0.path == path && (pairId == nil || $0.pairId == pairId)
                    }.map(\.locationId))
                state.skips.removeAll { $0.syncId == syncId && $0.path == path && files.contains($0.locationId) }
                let before = state.exclusions.count
                state.exclusions.removeAll {
                    $0.syncId == syncId && $0.path == path
                        && (pairId == nil || $0.pairId == nil || $0.pairId == pairId)
                }
                let above = state.skips.first { $0.syncId == syncId && path.hasPrefix($0.path + "/") }?.path
                return UnskipOutcome(
                    files: UInt64(files.count), exclusions: UInt64(before - state.exclusions.count),
                    stillInside: above)
            }
            send(.syncsChanged)
            return outcome
        }

        func removeSkippedCopies(syncId: Int64, pairId: Int64?, path: String) async throws -> CopiesRemoved {
            try syncWorld.change(context) { state in
                try PreviewSyncs.refuseIfSkipping(state)
                _ = try PreviewSyncs.index(of: syncId, in: state)
                return CopiesRemoved(removed: 12, freed: 48_000_000, kept: [])
            }
        }

        func alreadySkipped(locationId: Int64, folders: [String]) async throws -> [String] {
            try syncWorld.read(context) { state in
                let skipped = state.skips.filter { $0.locationId == locationId }.map(\.path)
                return folders.filter { folder in
                    skipped.contains { folder == $0 || folder.hasPrefix($0 + "/") }
                }
            }
        }

        func addSync(draft: SyncDraft, skipping: [String]) async throws -> SyncCreatedSkipping {
            let created = try await addSync(draft: draft)
            for path in skipping { try await skipFolder(syncId: created.sync.sync.id, pairId: nil, path: path) }
            return SyncCreatedSkipping(created: created, byFile: skipping, byExclusion: [])
        }
    }

    // MARK: The sample syncs

    extension PreviewSyncs {
        /// Fills the state once, when the setup holds the populated locations.
        static func seed(_ state: inout State, _ context: Context) {
            guard !state.seeded else { return }
            state.seeded = true
            let have = Set(context.setup.read { $0.locations.map(\.id) })
            guard Set<Int64>([1, 2, 3, 4, 5, 6, 7]).isSubset(of: have) else { return }
            let now = PreviewSyncs.now
            let minute: Int64 = 60_000
            let hour = 60 * minute
            let day = 24 * hour

            func draft(
                _ name: String, hub: Int64, _ targets: [Int64], _ mode: SyncMode, enabled: Bool = true,
                review: Bool = false
            )
                -> SyncDraft
            {
                SyncDraft(
                    name: name, hubLocationId: hub, targetLocationIds: targets, mode: mode, conflictRule: .keepBoth,
                    triggers: [.manual, .onOpen], conditions: nil, filterText: "", includeGit: false, maxFileSize: nil,
                    oldestModifiedMs: nil, mobileMaxSize: nil, guardPercent: 25, trashDays: 30, useTrash: true,
                    enabled: enabled, reviewFirstRun: review)
            }
            func add(
                _ id: Int64, _ draft: SyncDraft, targets: [SyncTarget], running: Bool = false, issues: [SyncIssue] = []
            ) {
                state.syncs.append(
                    Entry(
                        record: SyncRecord(
                            id: id, settings: draft, needsPreview: false, position: Int64(state.syncs.count),
                            createdMs: now - 40 * day, updatedMs: now - 3 * day),
                        targets: targets, running: running, issues: issues))
            }

            // 1. Notes: healthy.
            let notes = [
                run(
                    id: 98, sync: 1, trigger: .onOpen, started: now - 2 * day, took: 4_000, result: .done,
                    counts: counts()),
                run(
                    id: 99, sync: 1, trigger: .manual, started: now - day, took: 21_000, result: .done,
                    counts: counts(toTarget: 11, toHub: 2, trashed: 1, bytesToTarget: 1_420_000, bytesToHub: 18_300)),
                run(
                    id: 101, sync: 1, trigger: .onOpen, started: now - 12 * minute, took: 9_000, result: .done,
                    counts: counts(toTarget: 3, toHub: 1, bytesToTarget: 86_200, bytesToHub: 4_100)),
            ]
            state.runs += notes
            state.items[101] = [
                runItem(1, pair: 11, "Notes/Packing list.md", .copy, .target, 2_140, "changed on the hub"),
                runItem(2, pair: 11, "Notes/Tide tables.csv", .copy, .target, 61_800, "changed on the hub"),
                runItem(3, pair: 11, "Notes/Harbour log.md", .copy, .target, 22_260, "new on the hub"),
                runItem(4, pair: 11, "Notes/Ideas.txt", .copy, .hub, 4_100, "changed on the target"),
            ]
            add(
                1, draft("Notes", hub: 1, [5], .twoWay),
                targets: [
                    target(pair: 11, sync: 1, location: 5, position: 0, firstRun: false, last: notes[2], result: .done)
                ])
            state.plans[11] = Plan(
                summary: summary(
                    toTarget: 1, toHub: 1, bytesToTarget: 2_310, bytesToHub: 5_020, hubFiles: 42, targetFiles: 42),
                items: [
                    item("Notes/Packing list.md", .copy, .target, 2_310, "changed_on_hub"),
                    item("Notes/Ideas.txt", .copy, .hub, 5_020, "changed_on_target"),
                    item("Notes/Tide tables.csv", .record, nil, 0, "same_content", change: false),
                ])

            // Only with the ssh scenario: a computer whose files come in
            // another way now.
            if have.contains(33) {
                let stopped = run(
                    id: 900, sync: 9, trigger: .onOpen, started: now - 3 * hour, took: 800, result: .failed,
                    error: SshCode.filesAnotherWay)
                state.runs.append(stopped)
                add(
                    9, draft("Drawings to Old NAS", hub: 1, [33], .twoWay),
                    targets: [
                        target(pair: 91, sync: 9, location: 33, position: 0, firstRun: false, last: stopped)
                    ])
                state.plans[91] = Plan(
                    summary: summary(toTarget: 1, bytesToTarget: 18_220, hubFiles: 2, targetFiles: 1),
                    guards: [guardRecord("first_run")],
                    items: [item("Drawings/Parts list.csv", .copy, .target, 18_220, "new_on_hub")])
            }

            // 2. Photos to NAS: running, two targets.
            let photos = [
                "Harbour at dawn.png", "Lighthouse.png", "Gulls.png", "Ferry deck.png", "Old pier.png", "Fog.png",
                "Low tide.png", "Rope.png", "Signal flags.png", "Engine room.png", "Wake.png", "Night crossing.png",
            ]
            let photoItems = photos.enumerated().map { index, name in
                item("Photos/" + name, .copy, .target, UInt64(1_200_000 + index * 310_000), "new_on_hub")
            }
            let photoBytes = photoItems.reduce(0) { $0 + $1.bytes }
            let photoPlan = Plan(
                summary: summary(
                    toTarget: UInt64(photoItems.count), bytesToTarget: photoBytes, hubFiles: 318, targetFiles: 306),
                items: photoItems)
            state.plans[21] = photoPlan
            state.plans[22] = photoPlan
            let lastPhotos = run(
                id: 201, sync: 2, trigger: .onOpen, started: now - day, took: 164_000, result: .done,
                counts: counts(toTarget: 44, trashed: 3, bytesToTarget: 96_400_000))
            state.runs += [lastPhotos, run(id: 2001, sync: 2, trigger: .onOpen, started: now - 20_000)]
            // Its last run, target by target: one place took everything,
            // the other could not be reached and waited.
            state.pairs[201] = [
                outcome(21, .done, plan: Plan(summary: summary(toTarget: 44, removesOnTarget: 3)), done: 47),
                outcome(22, .waiting, detail: "unreachable"),
            ]
            add(
                2, draft("Photos to NAS", hub: 1, [2, 4], .mirror),
                targets: [
                    target(
                        pair: 21, sync: 2, location: 2, position: 0, firstRun: false, last: lastPhotos, result: .done),
                    target(
                        pair: 22, sync: 2, location: 4, position: 1, firstRun: false, last: lastPhotos, result: .done),
                ], running: true)

            // 3. Papers backup: waiting for a locked vault.
            let papers = [
                run(
                    id: 300, sync: 3, trigger: .manual, started: now - 3 * day, took: 48_000, result: .done,
                    counts: counts(toTarget: 27, bytesToTarget: 12_800_000)),
                run(
                    id: 301, sync: 3, trigger: .onOpen, started: now - 2 * hour, took: 300, result: .waiting,
                    detail: "locked"),
            ]
            state.runs += papers
            add(
                3, draft("Papers backup", hub: 1, [3], .mirror),
                targets: [
                    target(
                        pair: 31, sync: 3, location: 3, position: 0, firstRun: false, last: papers[1], result: .waiting)
                ])
            state.plans[31] = Plan(
                summary: summary(toTarget: 2, bytesToTarget: 310_000, hubFiles: 29, targetFiles: 27),
                items: [
                    item("Papers/Lease 2027.pdf", .copy, .target, 240_000, "new_on_hub"),
                    item("Papers/Insurance.pdf", .copy, .target, 70_000, "changed_on_hub"),
                ])

            // 4. Documents: stopped by the mass-change guard.
            let held = run(
                id: 401, sync: 4, trigger: .onOpen, started: now - 35 * minute, took: 2_600, result: .stoppedByGuard,
                detail: "too_many_deletes")
            state.runs += [
                run(
                    id: 400, sync: 4, trigger: .manual, started: now - 4 * day, took: 31_000, result: .done,
                    counts: counts(toTarget: 52, bytesToTarget: 31_000_000)), held,
            ]
            state.pending[4] = 401
            add(
                4, draft("Documents", hub: 5, [2], .twoWay),
                targets: [
                    target(
                        pair: 41, sync: 4, location: 2, position: 0, firstRun: false, last: held,
                        result: .stoppedByGuard,
                        detail: "too_many_deletes")
                ])
            var documentItems = (1...38).map { number in
                item(String(format: "Projects/2019/Report %02d.docx", number), .trash, .target, 0, "deleted_on_hub")
            }
            documentItems += [
                item("Projects/2027/Outline.md", .copy, .target, 8_400, "new_on_hub"),
                item("Projects/2027/Budget.xlsx", .copy, .target, 48_200, "new_on_hub"),
                item("Readme.txt", .copy, .hub, 1_100, "changed_on_target"),
            ]
            state.plans[41] = Plan(
                summary: summary(
                    toTarget: 2, toHub: 1, bytesToTarget: 56_600, bytesToHub: 1_100, removesOnTarget: 38, hubFiles: 16,
                    targetFiles: 52),
                guards: [guardRecord("too_many_deletes", side: .target, removes: 38, files: 52, percent: 25)],
                items: documentItems)
            // What the stopped run recorded: the guard, with its numbers.
            state.pairs[401] = [
                outcome(41, .stoppedByGuard, detail: "too_many_deletes", plan: state.plans[41] ?? Plan())
            ]

            // 5. Travel plans: done with issues, conflicts waiting.
            let travel = run(
                id: 501, sync: 5, trigger: .manual, started: now - hour, took: 17_000, result: .doneWithIssues,
                counts: counts(toTarget: 6, trashed: 2, conflicts: 3, skipped: 1, failed: 1, bytesToTarget: 5_300_000))
            state.runs.append(travel)
            state.items[501] = [
                runItem(11, pair: 51, "Tickets/Ferry return.pdf", .copy, .target, 310_000, "new on the hub"),
                runItem(12, pair: 51, "Maps/Harbour chart.png", .copy, .target, 2_800_000, "new on the hub"),
                runItem(
                    13, pair: 51, "Films/Crossing.mov", .copy, .target, 1_900_000_000, "new on the hub", state: .failed,
                    error: "store.unreachable"),
                runItem(
                    14, pair: 51, "Notes/What now?.txt", .skip, .target, 0, "the destination cannot hold this name",
                    state: .skipped, error: "name_not_allowed"),
                runItem(15, pair: 51, "Old plans/Route 2024.md", .trash, .target, 0, "deleted on the hub"),
                runItem(
                    16, pair: 51, "Itinerary.md", .conflict, nil, 0, "a zero-byte file would replace a non-empty one"),
            ]
            add(
                5, draft("Travel plans", hub: 2, [7], .mirror),
                targets: [
                    target(
                        pair: 51, sync: 5, location: 7, position: 0, firstRun: false, last: travel,
                        result: .doneWithIssues)
                ],
                issues: [
                    SyncIssue(
                        id: 1, pairId: 51, path: "Notes/What now?.txt", code: "name_not_allowed", side: .target,
                        detail: nil, firstSeenMs: now - 6 * day, lastSeenMs: now - hour),
                    SyncIssue(
                        id: 2, pairId: 51, path: "Shortcuts/Harbour", code: "link", side: .hub, detail: nil,
                        firstSeenMs: now - 2 * day, lastSeenMs: now - hour),
                ])
            state.plans[51] = Plan(summary: summary(openConflicts: 3, skips: 1, hubFiles: 64, targetFiles: 63))
            state.conflicts = [
                conflict(
                    id: 1, pair: 51, sync: 5, hub: 2, target: 7, path: "Tickets/Boarding pass.pdf",
                    kind: .unknownInMirror,
                    hubSize: nil, targetSize: 184_300, age: hour),
                conflict(
                    id: 2, pair: 51, sync: 5, hub: 2, target: 7, path: "Itinerary.md", kind: .emptyReplacement,
                    // Older than the one above, not as old: each age is
                    // taken from a clock of its own, and with equal ages
                    // the two changed places when a millisecond passed.
                    hubSize: 0, targetSize: 4_210, age: 2 * hour),
                conflict(
                    id: 3, pair: 51, sync: 5, hub: 2, target: 7, path: "Maps", kind: .typeChanged, hubSize: 18_400,
                    targetSize: nil, age: 26 * hour, folder: true),
                conflict(
                    id: 4, pair: 51, sync: 5, hub: 2, target: 7, path: "Budget.csv", kind: .bothChanged, hubSize: 2_048,
                    targetSize: 2_304, age: 3 * day, open: false, resolution: .keepBoth,
                    keptCopy: "Budget (conflict, NAS, 2026-12-19 09.14).csv"),
            ]
            state.trash = [
                trash(1, pair: 51, .target, "Old plans/Route 2024.md", 6_200, age: hour),
                trash(2, pair: 51, .target, "Old plans/Packing 2024.md", 2_900, age: hour),
                trash(3, pair: 51, .target, "Photos/Old pier.png", 2_650_030, age: 9 * day),
                trash(4, pair: 11, .target, "Notes/Scratch.txt", 840, age: day),
                trash(5, pair: 11, .hub, "Notes/Draft letter.md", 3_300, age: 22 * day),
            ]
            state.exclusions = [
                ExclusionRecord(
                    id: 1, syncId: 5, pairId: nil, path: "Films", isFolder: true, keptCopies: false,
                    createdMs: now - 5 * day),
                ExclusionRecord(
                    id: 2, syncId: 2, pairId: 22, path: "Photos/Raw", isFolder: true, keptCopies: true,
                    createdMs: now - 12 * day),
            ]

            // 6. Scans inbox: never run, and set to show its first run
            // before it applies (D-19).
            add(
                6, draft("Scans inbox", hub: 6, [1], .addOnly, review: true),
                targets: [target(pair: 61, sync: 6, location: 1, position: 0)])
            let scans = (1...9).map { number in
                item(
                    String(format: "Scan %03d.pdf", number), .copy, .target, UInt64(380_000 + number * 41_000),
                    "new_on_hub"
                )
            }
            state.plans[61] = Plan(
                summary: summary(
                    toTarget: 9, bytesToTarget: scans.reduce(0) { $0 + $1.bytes }, hubFiles: 9, targetFiles: 0),
                guards: [guardRecord("first_run")], items: scans)

            // 7. Old archive: switched off.
            let old = run(
                id: 701, sync: 7, trigger: .manual, started: now - 31 * day, took: 600_000, result: .done,
                counts: counts(toTarget: 1_204, bytesToTarget: 8_400_000_000))
            state.runs.append(old)
            add(
                7, draft("Old archive", hub: 2, [4], .mirror, enabled: false),
                targets: [
                    target(pair: 71, sync: 7, location: 4, position: 0, firstRun: false, last: old, result: .done)
                ])
            state.runs.sort { $0.id < $1.id }
        }

        static func runItem(
            _ id: Int64, pair: Int64, _ path: String, _ action: SyncAction, _ side: SyncSide?, _ bytes: UInt64,
            _ detail: String, state: SyncItemState = .done, error: String? = nil
        ) -> RunItemRecord {
            RunItemRecord(
                id: id, pairId: pair, path: path, fromPath: nil, action: action, side: side, state: state, bytes: bytes,
                bytesDone: state == .done ? bytes : bytes / 3, attempts: state == .failed ? 3 : 1, errorCode: error,
                detail: detail, startedMs: PreviewSyncs.now, finishedMs: PreviewSyncs.now,
                // As the core does: its own words for the code, when it has any.
                errorMessage: error.flatMap { errorWords(code: $0) })
        }

        static func trash(_ id: Int64, pair: Int64, _ side: SyncSide, _ path: String, _ size: UInt64, age: Int64)
            -> TrashRecord
        {
            let now = PreviewSyncs.now
            return TrashRecord(
                id: id, pairId: pair, side: side, originalPath: path, trashPath: ".sync-trash/2026-12-21/" + path,
                isFolder: false, size: size, trashedMs: now - age, expiresMs: now - age + 30 * 86_400_000)
        }
    }
#endif

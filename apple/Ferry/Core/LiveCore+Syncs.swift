import FerryCore

/// The sync calls, forwarded to the generated `Core` (SPEC §5, §6).
extension LiveCore {
    func setUtcOffset(minutes: Int32) async throws {
        try running().setUtcOffsetMinutes(minutes: minutes)
    }

    func runDue(appOpened: Bool) async throws -> [any SyncRunProtocol] {
        try running().runDue(appOpened: appOpened)
    }

    func runningSyncs() async -> [any SyncRunProtocol] {
        (try? running().runningSyncs()) ?? []
    }

    // MARK: Syncs

    func syncs() async throws -> [SyncOverview] {
        try await running().syncs()
    }

    func sync(id: Int64) async throws -> SyncOverview {
        try await running().sync(syncId: id)
    }

    func checkSyncFolders(hub: Int64, targets: [Int64], except: Int64?) async throws -> [SyncWarning] {
        try await running().checkSyncFolders(hubLocationId: hub, targetLocationIds: targets, except: except)
    }

    func addSync(draft: SyncDraft) async throws -> SyncCreated {
        try await running().addSync(draft: draft)
    }

    func updateSync(id: Int64, draft: SyncDraft) async throws -> SyncOverview {
        try await running().updateSync(syncId: id, draft: draft)
    }

    func setSyncEnabled(id: Int64, enabled: Bool) async throws {
        try await running().setSyncEnabled(syncId: id, enabled: enabled)
    }

    func reorderSyncs(order: [Int64]) async throws {
        try await running().reorderSyncs(order: order)
    }

    func resetSync(id: Int64) async throws {
        try await running().resetSync(syncId: id)
    }

    func removeSync(id: Int64, emptyTrash: Bool) async throws {
        try await running().removeSync(syncId: id, emptyTrash: emptyTrash)
    }

    func addSyncTarget(syncId: Int64, locationId: Int64) async throws -> SyncTarget {
        try await running().addSyncTarget(syncId: syncId, locationId: locationId)
    }

    func removeSyncTarget(pairId: Int64) async throws {
        try await running().removeSyncTarget(pairId: pairId)
    }

    func setSyncTargetEnabled(pairId: Int64, enabled: Bool) async throws {
        try await running().setSyncTargetEnabled(pairId: pairId, enabled: enabled)
    }

    func addSyncFolder(locationId: Int64, path: String, createFolder: Bool) async throws -> LocationRecord {
        try await running().addSyncFolder(locationId: locationId, path: path, createFolder: createFolder)
    }

    // MARK: Runs

    func previewSync(id: Int64) async throws -> any SyncPreviewProtocol {
        try await running().previewSync(syncId: id)
    }

    func startSync(id: Int64, trigger: RunTrigger) async throws -> any SyncRunProtocol {
        try running().startSync(syncId: id, trigger: trigger)
    }

    func approveRun(runId: Int64) async throws -> any SyncRunProtocol {
        try running().approveRun(runId: runId)
    }

    func pendingApproval(syncId: Int64) async throws -> RunRecord? {
        try await running().pendingApproval(syncId: syncId)
    }

    func pendingApprovalDetail(syncId: Int64) async throws -> PendingApproval? {
        try await running().pendingApprovalDetail(syncId: syncId)
    }

    func syncRunPairs(runId: Int64) async throws -> [PairOutcome] {
        try await running().syncRunPairs(runId: runId)
    }

    func syncRuns(syncId: Int64, after: Int64?, limit: UInt32) async throws -> RunPage {
        try await running().syncRuns(syncId: syncId, after: after, limit: limit)
    }

    func syncRun(id: Int64) async throws -> RunRecord {
        try await running().syncRun(runId: id)
    }

    func syncRunItems(runId: Int64, state: SyncItemState?, pairId: Int64?, after: Int64?, limit: UInt32) async throws
        -> RunItemPage
    {
        try await running().syncRunItems(runId: runId, state: state, pairId: pairId, after: after, limit: limit)
    }

    func syncRunProgress(runId: Int64) async throws -> RunProgress {
        try await running().syncRunProgress(runId: runId)
    }

    func syncIssues(syncId: Int64, after: Int64?, limit: UInt32) async throws -> IssuePage {
        try await running().syncIssues(syncId: syncId, after: after, limit: limit)
    }

    // MARK: Conflicts

    func conflicts(syncId: Int64?, openOnly: Bool, after: Int64?, limit: UInt32) async throws -> ConflictPage {
        try await running().conflicts(syncId: syncId, openOnly: openOnly, after: after, limit: limit)
    }

    func openConflictCount(syncId: Int64?) async throws -> UInt64 {
        try await running().openConflictCount(syncId: syncId)
    }

    func resolveConflict(id: Int64, choice: ConflictChoice) async throws -> Bool {
        try await running().resolveConflict(conflictId: id, choice: choice)
    }

    // MARK: Trash

    func syncTrash(pairId: Int64, after: Int64?, limit: UInt32) async throws -> TrashPage {
        try await running().syncTrash(pairId: pairId, after: after, limit: limit)
    }

    func syncTrashSummary(syncId: Int64) async throws -> TrashSummary {
        try await running().syncTrashSummary(syncId: syncId)
    }

    func restoreTrash(pairId: Int64, trashId: Int64) async throws {
        try await running().restoreTrash(pairId: pairId, trashId: trashId)
    }

    func emptySyncTrash(syncId: Int64) async throws -> UInt64 {
        try await running().emptySyncTrash(syncId: syncId)
    }

    // MARK: Exclusions

    func exclusions(syncId: Int64) async throws -> [ExclusionRecord] {
        try await running().exclusions(syncId: syncId)
    }

    func exclude(syncId: Int64, pairId: Int64?, path: String, isFolder: Bool, removeCopies: Bool) async throws
        -> ExcludeOutcome
    {
        try await running().exclude(
            syncId: syncId, pairId: pairId, path: path, isFolder: isFolder, removeCopies: removeCopies)
    }

    func include(exclusionId: Int64) async throws {
        try await running().include(exclusionId: exclusionId)
    }

    // MARK: Skipped folders

    func skippedFolders(syncId: Int64) async throws -> [SkippedFolder] {
        try await running().skippedFolders(syncId: syncId)
    }

    func skipFolder(syncId: Int64, pairId: Int64?, path: String) async throws {
        try await running().skipFolder(syncId: syncId, pairId: pairId, path: path)
    }

    func unskipFolder(syncId: Int64, pairId: Int64?, path: String) async throws -> UnskipOutcome {
        try await running().unskipFolder(syncId: syncId, pairId: pairId, path: path)
    }

    func removeSkippedCopies(syncId: Int64, pairId: Int64?, path: String) async throws -> CopiesRemoved {
        try await running().removeSkippedCopies(syncId: syncId, pairId: pairId, path: path)
    }

    func alreadySkipped(locationId: Int64, folders: [String]) async throws -> [String] {
        try await running().alreadySkipped(locationId: locationId, folders: folders)
    }

    func addSync(draft: SyncDraft, skipping: [String]) async throws -> SyncCreatedSkipping {
        try await running().addSyncSkipping(draft: draft, skip: skipping)
    }
}

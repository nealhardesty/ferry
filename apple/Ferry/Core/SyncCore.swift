import FerryCore
import Foundation

/// What the Syncs place, the conflict inbox and the sync trash ask of the
/// core (ARCHITECTURE §9.2: "Syncs", "Runs", "Conflicts and trash";
/// SPEC §5, §6).
///
/// Its own protocol, composed into `CoreClient`. `LiveCore+Syncs.swift`
/// forwards to the generated `Core`; `PreviewCore+Syncs.swift` answers from
/// `PreviewSyncs`, a handful of syncs in every state a list has to show.
///
/// Three things every caller should know (ARCHITECTURE §9.7):
///
/// - A sync's first run, and any run a guard stops, **changes nothing and
///   waits**. Its outcome says `needsApproval`; show `previewSync`, then
///   call `approveRun` with that run's ID (SPEC §6.9, promise P9).
/// - A run that cannot start because a vault is locked, a server is away or
///   a condition is unmet ends as `waiting`. It is never a failure
///   (SPEC §16.3).
/// - Progress arrives as the `sync…` cases of `Event`, which carry the
///   run's ID.
protocol SyncCore: Sendable {
    // MARK: The app's hooks

    /// The local time's distance from UTC, in minutes east. Conflict copies
    /// and trash folders are named by the local date. Called before the
    /// first sync call and again when the time zone changes.
    func setUtcOffset(minutes: Int32) async throws

    /// Starts every sync that is due and returns the runs. `appOpened`: the
    /// app has just come forward, which is when "on open" syncs run.
    func runDue(appOpened: Bool) async throws -> [any SyncRunProtocol]

    /// A handle for every run under way, whoever started it: this screen,
    /// `runDue`, or anything else in this process. Each says which sync it
    /// is (`syncId()`), and `cancel()` stops it. A handle leaves the list
    /// when its run ends. Empty while the core is not running.
    func runningSyncs() async -> [any SyncRunProtocol]

    // MARK: Syncs (SPEC §5)

    func syncs() async throws -> [SyncOverview]
    func sync(id: Int64) async throws -> SyncOverview
    /// Refused with `Conflict`, code `sync.overlap`, when the hub and a
    /// target are one folder or nested. Overlaps with other syncs come back
    /// as warnings: allowed, and worth saying (SPEC §6.12).
    func checkSyncFolders(hub: Int64, targets: [Int64], except: Int64?) async throws -> [SyncWarning]
    func addSync(draft: SyncDraft) async throws -> SyncCreated
    /// The draft's targets are ignored: they have their own calls.
    func updateSync(id: Int64, draft: SyncDraft) async throws -> SyncOverview
    func setSyncEnabled(id: Int64, enabled: Bool) async throws
    func reorderSyncs(order: [Int64]) async throws
    /// Forgets what the sync knows of its folders: the next run is a first
    /// run. No file is touched (SPEC §6.18).
    func resetSync(id: Int64) async throws
    /// Deletes the sync. **Files stay where they are, on every side.**
    func removeSync(id: Int64, emptyTrash: Bool) async throws
    func addSyncTarget(syncId: Int64, locationId: Int64) async throws -> SyncTarget
    func removeSyncTarget(pairId: Int64) async throws
    func setSyncTargetEnabled(pairId: Int64, enabled: Bool) async throws
    /// A folder inside a location, as a side of a sync (SPEC §6.21). The
    /// answer is a location that is `hidden`: put its ID in the draft, never
    /// list it as a place, and name it by its parent and `parentPath`
    /// (`SyncPlaces.label`). An empty path answers with the location itself;
    /// asking twice for one folder answers with the same record. The parent
    /// can be the inside of a vault. `createFolder` makes the folder when it
    /// is not there; without it a missing folder is `NotFound`.
    func addSyncFolder(locationId: Int64, path: String, createFolder: Bool) async throws -> LocationRecord

    // MARK: Runs (SPEC §5.5)

    /// What a run would do now, target by target. Nothing is changed.
    func previewSync(id: Int64) async throws -> any SyncPreviewProtocol
    func startSync(id: Int64, trigger: RunTrigger) async throws -> any SyncRunProtocol
    /// Goes ahead with a run a guard stopped. A new run, planned afresh,
    /// applied only if it trips no guard beyond those that were shown.
    func approveRun(runId: Int64) async throws -> any SyncRunProtocol
    /// The run of a sync that waits for approval, if there is one.
    func pendingApproval(syncId: Int64) async throws -> RunRecord?
    /// The same run with what stopped it: every guard it recorded, with its
    /// numbers, target by target. Reads only; it starts nothing, so it is
    /// right after a restart and for a run nobody watched.
    func pendingApprovalDetail(syncId: Int64) async throws -> PendingApproval?
    func syncRuns(syncId: Int64, after: Int64?, limit: UInt32) async throws -> RunPage
    func syncRun(id: Int64) async throws -> RunRecord
    /// How a run ended for each target, in order: its own result, detail,
    /// guards, plan numbers and counts. Empty for a run made before the
    /// core kept them.
    func syncRunPairs(runId: Int64) async throws -> [PairOutcome]
    func syncRunItems(runId: Int64, state: SyncItemState?, pairId: Int64?, after: Int64?, limit: UInt32) async throws
        -> RunItemPage
    func syncRunProgress(runId: Int64) async throws -> RunProgress
    func syncIssues(syncId: Int64, after: Int64?, limit: UInt32) async throws -> IssuePage

    // MARK: Conflicts (SPEC §6.7)

    func conflicts(syncId: Int64?, openOnly: Bool, after: Int64?, limit: UInt32) async throws -> ConflictPage
    func openConflictCount(syncId: Int64?) async throws -> UInt64
    /// `false`: the files changed underneath and the conflict stays open.
    func resolveConflict(id: Int64, choice: ConflictChoice) async throws -> Bool

    // MARK: Trash (SPEC §6.8)

    func syncTrash(pairId: Int64, after: Int64?, limit: UInt32) async throws -> TrashPage
    func syncTrashSummary(syncId: Int64) async throws -> TrashSummary
    /// Refused with `Conflict`, code `sync.trash.in-the-way`, when something
    /// is where the entry was.
    func restoreTrash(pairId: Int64, trashId: Int64) async throws
    /// Deletes everything in a sync's trash, for good.
    @discardableResult
    func emptySyncTrash(syncId: Int64) async throws -> UInt64

    // MARK: Exclusions (SPEC §6.15)

    func exclusions(syncId: Int64) async throws -> [ExclusionRecord]
    /// `removeCopies` deletes the targets' copies **without trash**, and
    /// only those shown to be the hub's. Nothing happens on the hub.
    func exclude(syncId: Int64, pairId: Int64?, path: String, isFolder: Bool, removeCopies: Bool) async throws
        -> ExcludeOutcome
    func include(exclusionId: Int64) async throws

    // MARK: Folders skipped by a `.syncignore` in them (SPEC §6.14, §6.15)

    /// As the last run found them, and as was asked since.
    func skippedFolders(syncId: Int64) async throws -> [SkippedFolder]
    /// Puts the file in the folder: on the first folder's side when
    /// `pairId` is `nil`, on that pair's target otherwise. The copies stay.
    /// Refused with `sync.skip.read-only` where no file can be written.
    func skipFolder(syncId: Int64, pairId: Int64?, path: String) async throws
    /// Takes the file away, on the first folder and the targets asked
    /// about, and an exclusion of the folder with it.
    func unskipFolder(syncId: Int64, pairId: Int64?, path: String) async throws -> UnskipOutcome
    /// Deletes the targets' copies of a skipped folder **without trash**,
    /// and only those shown to be the first folder's.
    func removeSkippedCopies(syncId: Int64, pairId: Int64?, path: String) async throws -> CopiesRemoved
    /// Which of these folders skip themselves already, or are in one that does.
    func alreadySkipped(locationId: Int64, folders: [String]) async throws -> [String]
    /// Makes a sync whose first folder has these folders skipped before
    /// anything can run. If it fails, no file is left behind.
    func addSync(draft: SyncDraft, skipping: [String]) async throws -> SyncCreatedSkipping
}

/// The codes the core gives for what the sync screens treat specially.
enum SyncCode {
    static let overlap = "sync.overlap"
    static let disabled = "sync.sync_disabled"
    static let notStopped = "sync.not_stopped"
    static let trashInTheWay = "sync.trash.in-the-way"
    static let conflictNeedsKeepBoth = "sync.conflict_needs_keep_both"
    static let conflictResolved = "sync.conflict_resolved"
    static let skipReadOnly = "sync.skip.read-only"
}

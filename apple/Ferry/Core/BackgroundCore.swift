import FerryCore
import Foundation

/// What unattended sync asks of the core (ARCHITECTURE §9.2, "Background";
/// SPEC §5.7, §5.8, §15.4, §15.5, §21.4, §14.6).
///
/// Its own protocol, composed into `CoreClient`. `LiveCore+Background.swift`
/// forwards to the generated `Core`; `PreviewCore+Background.swift` answers
/// from `PreviewBackground`, which a test can fill and read.
///
/// **The order of one wake** is the core's (docs/handoff/core-unattended.md)
/// and lives in one place, `WakeSession`: time zone, the device's state,
/// `runDueUntil`, `expire` from the system's expiration handler, `wait`,
/// the next background task from the report, then the notices.
protocol BackgroundCore: Sendable {
    // MARK: The device (SPEC §15.4)

    /// Reads the device's circumstances now and tells the core. Conditions
    /// are judged from the last report and nothing else, so every wake
    /// begins with this. Answers what was reported; `nil` when the core is
    /// not running.
    @discardableResult
    func refreshEnvironment() async -> DeviceEnvironment?

    // MARK: What is due

    /// Starts what is owed and returns at once. `expire()` on the handle
    /// cuts every run off as *waiting*, `out_of_time`; `wait()` gives the
    /// report.
    func runDueUntil(request: DueRequest) async throws -> any DueRunProtocol
    /// The same look, starting nothing: what would run, what waits and
    /// why, and when the core next wants to be woken.
    func dueReport(request: DueRequest) async throws -> DueReport
    /// Every sync's standing, in list order: one database read per sync.
    func syncStandings() async throws -> [SyncStanding]
    func syncStanding(id: Int64) async throws -> SyncStanding
    /// A folder watcher saw something in a location (SPEC §5.7, "On change").
    func noteChanged(locationId: Int64) async

    // MARK: Notices (SPEC §21.4)

    /// Hands over the notices not yet taken. Each is given once, ever.
    func takeNotices(limit: UInt32) async throws -> [NoticeRecord]
    func noticesWaiting() async -> UInt32

    // MARK: The log (SPEC §14.6)

    func logInfo() async throws -> LogInfo
    /// Writes the whole log, oldest line first, to a path the app chooses.
    func exportLog(to destination: String) async throws -> LogExport
    func clearLog() async throws
    /// A line of the app's own, under `app.<area>`, scrubbed like any other.
    func logNote(area: String, message: String) async

    // MARK: Files the system transfers (SPEC §15.5, ARCHITECTURE §9.4)

    /// Gives the system the new files of a sync that had no time to run.
    /// Empty when the sync is running, off, held, or has nothing to hand over.
    func handOverTransfers(syncId: Int64, limit: UInt32) async throws -> [SystemTransferRecord]
    func systemTransferProgress(transferId: Int64, bytesDone: UInt64) async
    /// The system said a transfer ended. Settles it, exactly once.
    func systemTransferFinished(transferId: Int64, outcome: SystemTransferOutcome) async throws
        -> SystemTransferRecord
    func systemTransfers(syncId: Int64?, liveOnly: Bool) async throws -> [SystemTransferRecord]
    func cancelSystemTransfer(transferId: Int64) async throws -> SystemTransferRecord
}

extension DueRequest {
    /// A wake by the system: everything that is owed, until a deadline.
    static func wake(_ kind: WakeKind, deadline: Date?, inBackground: Bool) -> DueRequest {
        DueRequest(
            wake: kind, deadlineMs: deadline.map { Int64($0.timeIntervalSince1970 * 1000) }, syncId: nil,
            inBackground: inBackground)
    }

    /// One sync, due or not: Run Now, or a Shortcuts action that names it.
    static func one(_ syncId: Int64, wake: WakeKind, deadline: Date?, inBackground: Bool) -> DueRequest {
        DueRequest(
            wake: wake, deadlineMs: deadline.map { Int64($0.timeIntervalSince1970 * 1000) }, syncId: syncId,
            inBackground: inBackground)
    }
}

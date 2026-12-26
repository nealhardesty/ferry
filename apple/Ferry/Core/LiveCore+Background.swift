import FerryCore
import Foundation

/// The background calls, forwarded to the generated `Core`
/// (docs/handoff/core-unattended.md).
extension LiveCore {
    @discardableResult
    func refreshEnvironment() async -> DeviceEnvironment? {
        guard let monitor = environmentMonitor() else { return nil }
        return await monitor.reportNow()
    }

    func runDueUntil(request: DueRequest) async throws -> any DueRunProtocol {
        try running().runDueUntil(request: request)
    }

    func dueReport(request: DueRequest) async throws -> DueReport {
        try await running().dueReport(request: request)
    }

    func syncStandings() async throws -> [SyncStanding] {
        try await running().syncStandings()
    }

    func syncStanding(id: Int64) async throws -> SyncStanding {
        try await running().syncStanding(syncId: id)
    }

    func noteChanged(locationId: Int64) async {
        try? running().noteChanged(locationId: locationId)
    }

    func takeNotices(limit: UInt32) async throws -> [NoticeRecord] {
        try await running().takeNotices(limit: limit)
    }

    func noticesWaiting() async -> UInt32 {
        (try? running().noticesWaiting()) ?? 0
    }

    // MARK: The log

    func logInfo() async throws -> LogInfo {
        try running().logInfo()
    }

    func exportLog(to destination: String) async throws -> LogExport {
        try await running().exportLog(destination: destination)
    }

    func clearLog() async throws {
        try running().clearLog()
    }

    func logNote(area: String, message: String) async {
        try? running().logNote(area: area, message: message)
    }

    // MARK: System transfers

    func handOverTransfers(syncId: Int64, limit: UInt32) async throws -> [SystemTransferRecord] {
        try await running().handOverTransfers(syncId: syncId, limit: limit)
    }

    func systemTransferProgress(transferId: Int64, bytesDone: UInt64) async {
        try? running().systemTransferProgress(transferId: transferId, bytesDone: bytesDone)
    }

    func systemTransferFinished(transferId: Int64, outcome: SystemTransferOutcome) async throws
        -> SystemTransferRecord
    {
        try await running().systemTransferFinished(transferId: transferId, outcome: outcome)
    }

    func systemTransfers(syncId: Int64?, liveOnly: Bool) async throws -> [SystemTransferRecord] {
        try await running().systemTransfers(syncId: syncId, liveOnly: liveOnly)
    }

    func cancelSystemTransfer(transferId: Int64) async throws -> SystemTransferRecord {
        try await running().cancelSystemTransfer(transferId: transferId)
    }
}

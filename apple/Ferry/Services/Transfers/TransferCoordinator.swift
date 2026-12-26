import FerryCore
import Foundation
import Synchronization

/// The system's transfer session, as much of it as Ferry uses: what the
/// rules below are tested against without one.
protocol TransferBackend: Sendable {
    /// Makes the task of one request and starts it. The task carries the
    /// transfer's ID, so that a later launch can say which it was.
    /// `allowsExpensive`: whether it may go over mobile data.
    func start(_ request: SystemTransferRequest, allowsExpensive: Bool) throws
    /// Asks the system to stop a transfer's task. Its end is then told
    /// like any other, as a completion.
    func cancel(transferId: Int64)
    /// The transfers the system still holds a task for.
    func heldTransfers() async -> Set<Int64>
}

/// What the coordinator tells the core.
protocol TransferSink: Sendable {
    func progress(transferId: Int64, bytesDone: UInt64) async
    func finished(transferId: Int64, outcome: SystemTransferOutcome) async
    /// The transfers the core believes the system holds.
    func live() async -> [SystemTransferRecord]
}

/// The rules of Ferry's side of a system transfer (SPEC §15.5,
/// ARCHITECTURE §9.4; the order is docs/handoff/core-unattended.md §10),
/// apart from `URLSession` itself:
///
/// - `begin` returns when the system has **taken** the request.
/// - `cancel` returns when the system has said the task is **stopped**,
///   and not before: the core starts a run only then. A transfer the
///   system no longer holds is stopped already.
/// - Each transfer's end is told to the core **once** by this process:
///   the system may say it twice, and a cancel the core asked for is the
///   core's own to record, so it is not told at all.
/// - A downloaded file is moved, inside the delegate's call, out of the
///   place the system is about to clear and into Ferry's own staging; the
///   path goes to the core with the outcome, and the core removes it.
/// - A transfer the core believes is with the system and the system does
///   not hold is told as ended with no answer (`reconcile`).
///
/// Nothing of a request is ever logged or kept: it is a permission.
final class TransferCoordinator: SystemTransfers, Sendable {
    private struct State {
        /// Transfers whose end has been told, or need not be.
        var settled: Set<Int64> = []
        /// Transfers the core asked to stop, each with who waits for it.
        var stopping: [Int64: [CheckedContinuation<Void, Never>]] = [:]
        /// Where each finished download was put.
        var downloads: [Int64: String] = [:]
        /// When progress was last told, and how far it was.
        var told: [Int64: (at: ContinuousClock.Instant, bytes: UInt64)] = [:]
        /// Ends being told to the core at this moment, and who waits for
        /// there to be none.
        var telling = 0
        var idleWaiters: [CheckedContinuation<Void, Never>] = []
    }

    private let backend: any TransferBackend
    private let sink: any TransferSink
    private let staging: URL
    /// Whether a transfer handed over now may use mobile data: only when
    /// that is the network it was allowed on.
    private let onMobileData: @Sendable () -> Bool
    private let state = Mutex(State())

    init(
        backend: any TransferBackend, sink: any TransferSink, staging: URL,
        onMobileData: @escaping @Sendable () -> Bool = { false }
    ) {
        self.backend = backend
        self.sink = sink
        self.staging = staging
        self.onMobileData = onMobileData
    }

    // MARK: SystemTransfers: what the core calls

    func begin(request: SystemTransferRequest) async throws {
        // A number used again (it is not, but nothing here depends on that)
        // starts with a clean slate.
        state.withLock { state in
            state.settled.remove(request.transferId)
            state.downloads[request.transferId] = nil
            state.told[request.transferId] = nil
        }
        do {
            try backend.start(request, allowsExpensive: onMobileData())
        } catch {
            throw FerryError.Internal(
                detail: ErrorDetail(
                    code: "transfers.system.not_taken", retryable: true, path: nil,
                    message: Self.words(for: error)))
        }
    }

    func cancel(transferId: Int64) async throws {
        guard await backend.heldTransfers().contains(transferId) else {
            // The system holds no task for it: it is stopped already.
            state.withLock { _ = $0.settled.insert(transferId) }
            return
        }
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let already = state.withLock { state -> Bool in
                if state.settled.contains(transferId) { return true }
                state.stopping[transferId, default: []].append(continuation)
                return false
            }
            if already {
                continuation.resume()
            } else {
                backend.cancel(transferId: transferId)
            }
        }
    }

    // MARK: What the session's delegate says

    /// Bytes sent or received so far. Told to the core at most once a
    /// second for each transfer, and always when it reaches the end.
    func moved(transferId: Int64, bytes: UInt64, of total: UInt64?) {
        let now = ContinuousClock.now
        let tell = state.withLock { state -> Bool in
            if state.settled.contains(transferId) || state.stopping[transferId] != nil { return false }
            let last = state.told[transferId]
            let atEnd = total.map { bytes >= $0 } ?? false
            guard atEnd || last == nil || now - (last?.at ?? now) >= .seconds(1) else { return false }
            guard last?.bytes != bytes else { return false }
            state.told[transferId] = (now, bytes)
            return true
        }
        guard tell else { return }
        Task { await sink.progress(transferId: transferId, bytesDone: bytes) }
    }

    /// A download has arrived at a temporary place the system clears when
    /// the delegate's call returns. **Synchronous on purpose**: the move is
    /// done before this returns.
    func downloaded(transferId: Int64, at temporary: URL) {
        let fileManager = FileManager.default
        try? fileManager.createDirectory(at: staging, withIntermediateDirectories: true)
        let kept = staging.appending(path: "\(transferId).download")
        try? fileManager.removeItem(at: kept)
        guard (try? fileManager.moveItem(at: temporary, to: kept)) != nil else { return }
        state.withLock { $0.downloads[transferId] = kept.path(percentEncoded: false) }
    }

    /// The task ended, however it ended. `status`: the server's answer;
    /// `nil` when there was none. `error`: the system's words for why.
    func completed(transferId: Int64, status: Int?, error: String?) {
        let (waiting, tell, path) = state.withLock { state -> ([CheckedContinuation<Void, Never>], Bool, String?) in
            let waiting = state.stopping.removeValue(forKey: transferId) ?? []
            let first = state.settled.insert(transferId).inserted
            let path = state.downloads.removeValue(forKey: transferId)
            state.told[transferId] = nil
            // A cancel the core asked for is recorded by the core.
            return (waiting, first && waiting.isEmpty, path)
        }
        for continuation in waiting { continuation.resume() }
        let arrived = status.map { (200..<300).contains($0) } ?? false
        // What the server sent with a refusal is not the file.
        if let path, !(tell && arrived) { try? FileManager.default.removeItem(atPath: path) }
        guard tell else { return }
        let outcome = SystemTransferOutcome(
            httpStatus: status.flatMap { UInt16(exactly: $0) }, error: error,
            downloadedPath: arrived ? path : nil)
        state.withLock { $0.telling += 1 }
        Task {
            await sink.finished(transferId: transferId, outcome: outcome)
            told()
        }
    }

    private func told() {
        let waiting = state.withLock { state -> [CheckedContinuation<Void, Never>] in
            state.telling -= 1
            guard state.telling == 0 else { return [] }
            let waiting = state.idleWaiters
            state.idleWaiters = []
            return waiting
        }
        for continuation in waiting { continuation.resume() }
    }

    /// Returns when every end heard so far has been told to the core and
    /// the core has recorded it. The system is told Ferry is finished with
    /// a wake's events only after this: it may suspend the app at once.
    func quiet() async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let idle = state.withLock { state -> Bool in
                if state.telling == 0 { return true }
                state.idleWaiters.append(continuation)
                return false
            }
            if idle { continuation.resume() }
        }
    }

    /// After a launch: what the core believes the system holds, against
    /// what it does hold. A transfer the system lost is told as ended with
    /// no answer; the core records nothing for it, and the next run treats
    /// the file like any other (SPEC §15.5).
    @discardableResult
    func reconcile() async -> Int {
        let live = await sink.live()
        guard !live.isEmpty else { return 0 }
        let held = await backend.heldTransfers()
        var lost = 0
        for record in live where !held.contains(record.id) {
            let first = state.withLock { $0.settled.insert(record.id).inserted }
            guard first else { continue }
            lost += 1
            await sink.finished(
                transferId: record.id, outcome: SystemTransferOutcome(httpStatus: nil, error: nil, downloadedPath: nil))
        }
        return lost
    }

    /// An error in words that hold no address: the domain, the number and
    /// the system's sentence, never the request (`NSURLError` keeps the
    /// address in its user info, which is not read).
    static func words(for error: any Error) -> String {
        let error = error as NSError
        return "\(error.domain) \(error.code): \(error.localizedDescription)"
    }
}

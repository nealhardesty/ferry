import FerryCore
import Foundation
import Synchronization
import UIKit

/// Ferry's one background `URLSession` (SPEC §15.5, §19.4): the system
/// carries a single upload or download while Ferry is suspended or not
/// running, and tells Ferry, starting it if need be, when it has ended.
///
/// The rules are `TransferCoordinator`'s. This is the session: its
/// configuration, its tasks made from the core's requests **exactly as
/// given**, and its delegate, which translates.
final class SystemTransferService: NSObject, Sendable {
    /// Stable across launches: it is how the system finds the session's
    /// tasks again for a new process.
    static let sessionIdentifier = "com.roadwaffle.ferry.transfers"

    /// How the session is configured.
    enum Mode: Sendable {
        /// The background session. One to a process: the live app's.
        case background
        /// An ordinary session behind the same code: the unit tests, which
        /// make many cores in one process and cannot be relaunched by the
        /// system.
        case foreground
    }

    let coordinator: TransferCoordinator
    private let backend: SessionBackend

    private init(coordinator: TransferCoordinator, backend: SessionBackend) {
        self.coordinator = coordinator
        self.backend = backend
    }

    /// Makes the session and hands the service to the core. In every
    /// launch, straight after `Core.start` (ARCHITECTURE §9.4).
    static func attach(to core: Core, mode: Mode? = nil) async -> SystemTransferService {
        let mode = mode ?? defaultMode()
        let delegate = SessionDelegate()
        let backend = SessionBackend(mode: mode, delegate: delegate)
        let staging = URL(filePath: core.config().supportDir).appending(path: "SystemTransfers")
        let coordinator = TransferCoordinator(
            backend: backend, sink: CoreSink(core: core), staging: staging,
            onMobileData: { core.environment().network == .cellular })
        delegate.coordinator.withLock { $0 = coordinator }
        let service = SystemTransferService(coordinator: coordinator, backend: backend)
        core.setSystemTransfers(service: coordinator)
        // What the session finished while Ferry was away is delivered to
        // the delegate first; what it lost is looked for after that.
        Task.detached(priority: .utility) {
            try? await Task.sleep(for: .seconds(mode == .background ? 3 : 0))
            _ = await coordinator.reconcile()
        }
        return service
    }

    private static func defaultMode() -> Mode {
        // The host of the unit tests, and the tests' own cores.
        ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil ? .foreground : .background
    }

    // MARK: Woken for the session's events

    private static let wakeCompletion = Mutex<(@Sendable () -> Void)?>(nil)

    /// The system started Ferry to be told what the session finished
    /// (`handleEventsForBackgroundURLSession`). The completion is kept and
    /// called when the delegate has heard everything.
    static func wokenForEvents(session identifier: String, completion: @escaping @Sendable () -> Void) {
        guard identifier == sessionIdentifier else { return completion() }
        let earlier = wakeCompletion.withLock { held -> (@Sendable () -> Void)? in
            let earlier = held
            held = completion
            return earlier
        }
        earlier?()
    }

    fileprivate static func eventsDelivered(_ coordinator: TransferCoordinator?) {
        Task {
            // The core records each end before the system is told Ferry
            // has finished: it may suspend the app the moment it is.
            await coordinator?.quiet()
            callWakeCompletion()
        }
    }

    private static func callWakeCompletion() {
        let completion = wakeCompletion.withLock { held -> (@Sendable () -> Void)? in
            let completion = held
            held = nil
            return completion
        }
        guard let completion else { return }
        // The system wants it on the main thread.
        DispatchQueue.main.async { completion() }
    }
}

/// Tells the core, and asks it what it believes is with the system.
private struct CoreSink: TransferSink {
    let core: Core

    func progress(transferId: Int64, bytesDone: UInt64) async {
        core.systemTransferProgress(transferId: transferId, bytesDone: bytesDone)
    }

    func finished(transferId: Int64, outcome: SystemTransferOutcome) async {
        // The record is the core's; an error here (a transfer it no longer
        // knows) changes nothing the app could act on.
        _ = try? await core.systemTransferFinished(transferId: transferId, outcome: outcome)
    }

    func live() async -> [SystemTransferRecord] {
        (try? await core.systemTransfers(syncId: nil, liveOnly: true)) ?? []
    }
}

/// The `URLSession` behind the coordinator.
private final class SessionBackend: TransferBackend {
    private let session: URLSession

    init(mode: SystemTransferService.Mode, delegate: SessionDelegate) {
        let configuration: URLSessionConfiguration
        switch mode {
        case .background:
            configuration = .background(withIdentifier: SystemTransferService.sessionIdentifier)
            // Start Ferry to be told when a transfer has ended.
            configuration.sessionSendsLaunchEvents = true
            // The user asked for these files to be synced: not "whenever
            // convenient". The system still chooses the moment.
            configuration.isDiscretionary = false
        case .foreground:
            configuration = .ephemeral
        }
        // A pre-signed address is good for twelve hours (SPEC §15.5); the
        // core ends a transfer that outlives it.
        configuration.timeoutIntervalForResource = 12 * 3600
        configuration.waitsForConnectivity = true
        configuration.httpCookieStorage = nil
        configuration.urlCache = nil
        configuration.urlCredentialStorage = nil
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        queue.name = "ferry.transfers.delegate"
        session = URLSession(configuration: configuration, delegate: delegate, delegateQueue: queue)
    }

    func start(_ request: SystemTransferRequest, allowsExpensive: Bool) throws {
        guard let url = URL(string: request.url) else {
            throw NSError(domain: NSURLErrorDomain, code: NSURLErrorBadURL)
        }
        var made = URLRequest(url: url)
        made.httpMethod = request.method
        // Exactly these, and nothing of Ferry's own.
        for header in request.headers { made.setValue(header.value, forHTTPHeaderField: header.name) }
        // A transfer allowed on Wi-Fi does not move to mobile data because
        // the system got round to it there (SPEC §15.5).
        made.allowsCellularAccess = allowsExpensive
        made.allowsExpensiveNetworkAccess = allowsExpensive
        made.allowsConstrainedNetworkAccess = allowsExpensive
        let task: URLSessionTask
        if request.upload {
            guard let path = request.localPath else {
                throw NSError(domain: NSCocoaErrorDomain, code: NSFileNoSuchFileError)
            }
            task = session.uploadTask(with: made, fromFile: URL(filePath: path))
            task.countOfBytesClientExpectsToSend = Int64(clamping: request.size)
        } else {
            task = session.downloadTask(with: made)
            task.countOfBytesClientExpectsToReceive = Int64(clamping: request.size)
        }
        // How a later launch knows which transfer a task is.
        task.taskDescription = String(request.transferId)
        task.resume()
    }

    func cancel(transferId: Int64) {
        let wanted = String(transferId)
        session.getAllTasks { tasks in
            for task in tasks where task.taskDescription == wanted { task.cancel() }
        }
    }

    func heldTransfers() async -> Set<Int64> {
        let tasks = await session.allTasks
        return Set(tasks.filter { $0.state != .completed }.compactMap { $0.taskDescription.flatMap(Int64.init) })
    }
}

/// The session's delegate: each callback becomes one call on the
/// coordinator. It says nothing of a task's request anywhere.
private final class SessionDelegate: NSObject, URLSessionDataDelegate, URLSessionDownloadDelegate, Sendable {
    let coordinator = Mutex<TransferCoordinator?>(nil)

    private func transferId(of task: URLSessionTask) -> Int64? {
        task.taskDescription.flatMap(Int64.init)
    }

    private var rules: TransferCoordinator? { coordinator.withLock { $0 } }

    func urlSession(
        _ session: URLSession, task: URLSessionTask, didSendBodyData bytesSent: Int64, totalBytesSent: Int64,
        totalBytesExpectedToSend: Int64
    ) {
        guard let id = transferId(of: task), totalBytesSent >= 0 else { return }
        rules?.moved(
            transferId: id, bytes: UInt64(totalBytesSent),
            of: totalBytesExpectedToSend > 0 ? UInt64(totalBytesExpectedToSend) : nil)
    }

    func urlSession(
        _ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64,
        totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64
    ) {
        guard let id = transferId(of: downloadTask), totalBytesWritten >= 0 else { return }
        rules?.moved(
            transferId: id, bytes: UInt64(totalBytesWritten),
            of: totalBytesExpectedToWrite > 0 ? UInt64(totalBytesExpectedToWrite) : nil)
    }

    func urlSession(
        _ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL
    ) {
        guard let id = transferId(of: downloadTask) else { return }
        rules?.downloaded(transferId: id, at: location)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
        guard let id = transferId(of: task) else { return }
        let status = (task.response as? HTTPURLResponse)?.statusCode
        rules?.completed(transferId: id, status: status, error: error.map(TransferCoordinator.words(for:)))
    }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        SystemTransferService.eventsDelivered(rules)
    }
}

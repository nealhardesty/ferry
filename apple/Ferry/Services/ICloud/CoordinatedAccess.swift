import FerryCore
import Foundation
import Synchronization

/// Coordinated access to files that another process also reads and writes:
/// iCloud's own (SPEC §8.2, "Reading and writing").
///
/// The core asks for an access, does its work with plain file calls, and
/// says when it is done, possibly much later and from another thread: a
/// read holds its access until its last byte. The system's file
/// coordinator grants an access only for the length of a block. So each
/// access is a thread that sits inside the coordinator's block until
/// `end` lets it go.
///
/// Every coordinator made here carries one purpose identifier. The system
/// never makes two accesses with the same purpose wait for each other, so
/// the core cannot deadlock against itself: it lists a folder under a read
/// and, inside that, has a held-back version written into the same folder.
/// The order of Ferry's own reads and writes is the core's business
/// (SPEC §6.12); coordination here is about the *other* process.
///
/// Works on any folder, in iCloud or not, which is how it is tested.
/// Whether iCloud's daemon honours it as documented is ⚠ V-24.
final class CoordinatedAccesses: Sendable {
    /// The same for every access Ferry makes, in the app and its extensions.
    static let purpose = "com.roadwaffle.ferry.core"

    private struct State {
        var next: UInt64 = 1
        var held: [UInt64: Held] = [:]
    }

    /// One access that has been granted and not yet given back.
    private final class Held: Sendable {
        let release = DispatchSemaphore(value: 0)
    }

    /// What one request shares between the thread that waits in the
    /// coordinator and the task that asked.
    private final class Request: @unchecked Sendable {
        // NSFileCoordinator is documented as usable from any thread;
        // `cancel` in particular is meant to be called from another one.
        let coordinator: NSFileCoordinator
        let answered = Mutex(false)

        init() {
            coordinator = NSFileCoordinator(filePresenter: nil)
            coordinator.purposeIdentifier = CoordinatedAccesses.purpose
        }
    }

    private let state = Mutex(State())

    /// How many accesses are open now. For Diagnostics and tests.
    var open: Int { state.withLock { $0.held.count } }

    /// Opens an access and returns the number that names it. Returns when
    /// the system has granted it: for `.read` of a file in iCloud, when its
    /// content is on the device.
    func begin(_ access: CloudAccess, path: String, otherPath: String?) async throws -> UInt64 {
        let request = Request()
        let token = try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt64, any Error>) in
                let thread = Thread { [self] in
                    wait(request, access, path: path, otherPath: otherPath, continuation)
                }
                thread.name = "ferry.cloud.access"
                // It only waits: the default half megabyte is not needed.
                thread.stackSize = 128 * 1024
                thread.qualityOfService = .userInitiated
                thread.start()
            }
        } onCancel: {
            // An access still waiting for its grant gives up; one already
            // granted is not affected, and is given back just below.
            request.coordinator.cancel()
        }
        if Task.isCancelled {
            // Granted in the moment the caller stopped wanting it: nobody
            // would ever give it back.
            end(token)
            throw FerryError.Cancelled(
                detail: ErrorDetail(code: "cloud.cancelled", retryable: false, path: path, message: nil))
        }
        return token
    }

    /// Gives an access back. An unknown number is ignored: it is called
    /// exactly once for each, and never fails.
    func end(_ token: UInt64) {
        let held = state.withLock { $0.held.removeValue(forKey: token) }
        held?.release.signal()
    }

    /// Runs on the access's own thread: asks the coordinator, and inside
    /// its block answers the caller and waits to be let go.
    private func wait(
        _ request: Request, _ access: CloudAccess, path: String, otherPath: String?,
        _ continuation: CheckedContinuation<UInt64, any Error>
    ) {
        let url = URL(fileURLWithPath: path)
        let isFolder = (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true
        let exists = FileManager.default.fileExists(atPath: path)
        let granted: () -> Void = { [self] in
            let held = Held()
            let token = state.withLock { state -> UInt64 in
                let token = state.next
                state.next += 1
                state.held[token] = held
                return token
            }
            request.answered.withLock { $0 = true }
            continuation.resume(returning: token)
            held.release.wait()
        }
        var failure: NSError?
        switch access {
        case .read:
            request.coordinator.coordinate(
                readingItemAt: url, options: Self.reading(isFolder: isFolder), error: &failure
            ) { _ in granted() }
        case .write:
            request.coordinator.coordinate(
                writingItemAt: url, options: Self.writing(isFolder: isFolder, exists: exists), error: &failure
            ) { _ in granted() }
        case .delete:
            request.coordinator.coordinate(writingItemAt: url, options: .forDeleting, error: &failure) { _ in
                granted()
            }
        case .move:
            guard let otherPath else {
                request.coordinator.coordinate(writingItemAt: url, options: .forMoving, error: &failure) { _ in
                    granted()
                }
                break
            }
            let destination = URL(fileURLWithPath: otherPath)
            request.coordinator.coordinate(
                writingItemAt: url, options: .forMoving, writingItemAt: destination, options: .forReplacing,
                error: &failure
            ) { _, _ in
                granted()
                // The core has moved it, or has not: other presenters of
                // the item are told only what happened.
                if !FileManager.default.fileExists(atPath: path), FileManager.default.fileExists(atPath: otherPath) {
                    request.coordinator.item(at: url, didMoveTo: destination)
                }
            }
        }
        // The block never ran: the access was refused, or given up.
        if !request.answered.withLock({ $0 }) {
            continuation.resume(throwing: Self.refusal(failure, path: path))
        }
    }

    /// A folder is only listed, so nothing in it is brought down for the
    /// asking. A file is read: the system brings its content down first
    /// and grants the access when it is here.
    static func reading(isFolder: Bool) -> NSFileCoordinator.ReadingOptions {
        isFolder ? [.immediatelyAvailableMetadataOnly] : []
    }

    /// A file that is there is replaced, never merged: asking to merge
    /// makes the system download what is about to be written over
    /// (SPEC §8.2, "Changes act on the file, downloaded or not").
    static func writing(isFolder: Bool, exists: Bool) -> NSFileCoordinator.WritingOptions {
        exists && !isFolder ? [.forReplacing] : []
    }

    /// Why the system would not grant an access, as the core understands it.
    static func refusal(_ error: NSError?, path: String) -> FerryError {
        guard let error else {
            return .Unreachable(
                detail: ErrorDetail(
                    code: "cloud.access.refused", retryable: true, path: path,
                    message: "the file coordinator returned without granting access"))
        }
        return CloudFailure.error(error, path: path)
    }
}

/// The system's errors about files in iCloud, as the core's kinds
/// (ARCHITECTURE §5.1). The text is the system's own and goes under
/// Details; nothing is decided from it.
enum CloudFailure {
    static func error(_ error: any Error, path: String) -> FerryError {
        if let already = error as? FerryError { return already }
        let ns = error as NSError
        let detail = { (code: String, retryable: Bool) in
            ErrorDetail(code: code, retryable: retryable, path: path, message: ns.localizedDescription)
        }
        guard ns.domain == NSCocoaErrorDomain else {
            if ns.domain == NSURLErrorDomain {
                return .Unreachable(detail: detail("cloud.network", true))
            }
            if ns.domain == NSPOSIXErrorDomain, ns.code == Int(ENOENT) {
                return .NotFound(detail: detail("store.not_found", false))
            }
            return .Unreachable(detail: detail("cloud.failed", true))
        }
        switch CocoaError.Code(rawValue: ns.code) {
        case .userCancelled:
            return .Cancelled(detail: detail("cloud.cancelled", false))
        case .fileNoSuchFile, .fileReadNoSuchFile:
            return .NotFound(detail: detail("store.not_found", false))
        case .fileReadNoPermission, .fileWriteNoPermission:
            return .Permission(detail: detail("cloud.permission", false))
        case .fileWriteOutOfSpace:
            return .Quota(detail: detail("cloud.device-full", false))
        case .ubiquitousFileNotUploadedDueToQuota:
            return .Quota(detail: detail("cloud.quota", false))
        case .ubiquitousFileUnavailable, .ubiquitousFileUbiquityServerNotAvailable:
            // Not downloaded and no way to download it now: worth trying
            // again, and never "the file is gone" (SPEC §8.2).
            return .Unreachable(detail: detail("cloud.unavailable", true))
        default:
            return .Unreachable(detail: detail("cloud.failed", true))
        }
    }
}

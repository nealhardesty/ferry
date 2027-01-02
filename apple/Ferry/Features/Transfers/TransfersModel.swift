import FerryCore
import Observation
import SwiftUI

/// The transfer queue as the app shows it (SPEC §9.2): every job, how far
/// each has got, the questions waiting for an answer, and what failed.
///
/// One for the whole app. It reads the queue once and then follows the
/// core's events; after `Missed` it reads again.
@MainActor
@Observable
final class TransfersModel {
    private let core: any CoreClient

    /// Every job the queue lists, newest first.
    private(set) var records: [TransferRecord] = []
    /// The newest progress of each running job. Kept beside the records
    /// because progress arrives ten times a second and a record does not.
    private(set) var progress: [Int64: TransferProgress] = [:]
    /// Items that failed, by job, as they were reported.
    private(set) var failures: [Int64: [TransferFailure]] = [:]
    /// The queue in one line, for the indicator in Browse.
    private(set) var summary: QueueSummary?
    /// Why the queue could not be read, when it could not.
    private(set) var loadError: FerryError?
    /// A job that has just finished well, for a quiet flourish (SPEC §22.6).
    private(set) var justFinished: TransferRecord?
    /// Counted up as jobs end, well or badly: what the haptics follow.
    private(set) var finishedWell = 0
    private(set) var finishedBadly = 0
    /// What an action on a job could not do.
    var problem: FerryError?

    private var follower: Task<Void, Never>?

    init(core: any CoreClient) {
        self.core = core
    }

    // MARK: What the screens read

    var active: [TransferRecord] { records.filter { !Self.isFinished($0.state) } }
    var finished: [TransferRecord] { records.filter { Self.isFinished($0.state) } }

    /// Jobs waiting on a name clash, oldest first: the one to ask about now
    /// is the first.
    var questions: [ClashQuestion] {
        records.reversed().compactMap { record in
            guard !Self.isFinished(record.state) else { return nil }
            if record.phase == .asking, let question = record.question { return question }
            return asked[record.id]
        }
    }

    /// Large transfers waiting to be told that they may use mobile data,
    /// oldest first (SPEC §9.7). A job's record always says so itself.
    var mobileQuestions: [MobileDataQuestion] {
        records.reversed().compactMap { $0.state == .running ? $0.mobileData : nil }
    }

    /// Whether any job waits for an answer.
    var needsAnswer: Bool { !questions.isEmpty || !mobileQuestions.isEmpty }

    /// Questions as the core announced them (`TransferNeedsAnswer`), until
    /// each is answered: the job's own record may not say it is asking.
    private var asked: [Int64: ClashQuestion] = [:]

    var failedCount: Int { records.filter { $0.state == .failed }.count }

    /// Whether Browse should show the indicator at all.
    var hasSomethingToShow: Bool { !active.isEmpty || failedCount > 0 }

    /// How far the unfinished jobs are, from 0 to 1, when every one knows
    /// its size.
    var overallFraction: Double? {
        let open = active
        guard !open.isEmpty else { return nil }
        var done: UInt64 = 0
        var total: UInt64 = 0
        for record in open {
            let now = progress[record.id]
            guard let size = now?.bytesTotal ?? record.bytesTotal else { return nil }
            total += size
            done += now?.bytesDone ?? record.bytesDone
        }
        guard total > 0 else { return Self.countFraction(open, progress) }
        return min(1, Double(done) / Double(total))
    }

    func fraction(of record: TransferRecord) -> Double? {
        let now = progress[record.id]
        let bytes = now?.bytesDone ?? record.bytesDone
        if let total = now?.bytesTotal ?? record.bytesTotal, total > 0 {
            return min(1, Double(bytes) / Double(total))
        }
        let files = now?.filesDone ?? record.filesDone
        if let total = now?.filesTotal ?? record.filesTotal, total > 0 {
            return min(1, Double(files) / Double(total))
        }
        return nil
    }

    func current(of record: TransferRecord) -> String? {
        (progress[record.id]?.current ?? record.current).map(FileNames.name(of:))
    }

    func counts(of record: TransferRecord) -> (done: UInt64, total: UInt64?) {
        let now = progress[record.id]
        return (now?.filesDone ?? record.filesDone, now?.filesTotal ?? record.filesTotal)
    }

    static func isFinished(_ state: TransferState) -> Bool {
        state == .done || state == .failed || state == .cancelled
    }

    private static func countFraction(_ open: [TransferRecord], _ progress: [Int64: TransferProgress]) -> Double? {
        var done: UInt64 = 0
        var total: UInt64 = 0
        for record in open {
            guard let count = progress[record.id]?.filesTotal ?? record.filesTotal else { return nil }
            total += count
            done += progress[record.id]?.filesDone ?? record.filesDone
        }
        return total > 0 ? min(1, Double(done) / Double(total)) : nil
    }

    // MARK: Following the queue

    /// Reads the queue and follows it. Safe to call again.
    func start() {
        guard follower == nil else { return }
        let events = core.events()
        follower = Task { [weak self] in
            await self?.reload()
            for await event in events {
                await self?.apply(event)
            }
        }
    }

    func reload() async {
        do {
            var all: [TransferRecord] = []
            var after: Int64?
            repeat {
                let page = try await core.transfers(after: after, limit: 100)
                all += page.transfers
                after = page.next
            } while after != nil && all.count < 500
            records = all.sorted { $0.id > $1.id }
            summary = try await core.queueSummary()
            loadError = nil
            let known = Set(all.map(\.id))
            progress = progress.filter { known.contains($0.key) }
            failures = failures.filter { known.contains($0.key) }
        } catch let error as FerryError {
            loadError = error
        } catch {
            loadError = .unexpected(error)
        }
    }

    private func apply(_ event: Event) async {
        switch event {
        case .transferChanged(let record):
            let before = records.first { $0.id == record.id }
            if let index = records.firstIndex(where: { $0.id == record.id }) {
                records[index] = record
            } else {
                records.insert(record, at: records.firstIndex { $0.id < record.id } ?? records.endIndex)
            }
            if Self.isFinished(record.state) {
                progress[record.id] = nil
                asked[record.id] = nil
            }
            if record.state == .done, before?.state != .done, before != nil {
                justFinished = record
                finishedWell += 1
            }
            if record.state == .failed, before?.state != .failed, before != nil { finishedBadly += 1 }
        case .transferNeedsAnswer(let question):
            asked[question.transferId] = question
            if !records.contains(where: { $0.id == question.transferId }) { await reload() }
        case .transferProgress(let now):
            progress[now.transferId] = now
        case .transferItemFailed(let id, let failure):
            failures[id, default: []].append(failure)
        case .queueProgress(let summary):
            self.summary = summary
        case .missed, .vaultLocked:
            // A locked vault's finished jobs leave the list (ARCHITECTURE §9.7).
            await reload()
        default:
            break
        }
    }

    /// What failed in a job: what was reported while it ran, or, for a job
    /// that ran before this screen was open, the core's own report.
    func failures(of record: TransferRecord) async -> (count: UInt64, list: [TransferFailure]) {
        if let report = await core.transferReport(id: record.id), report.failureCount > 0 {
            return (report.failureCount, report.failures)
        }
        let seen = failures[record.id] ?? []
        return (UInt64(seen.count), seen)
    }

    func clearFlourish() {
        justFinished = nil
    }

    // MARK: Acting on a job

    func pause(_ record: TransferRecord) async {
        await attempt { _ = try await self.core.pauseTransfer(id: record.id) }
    }

    func resume(_ record: TransferRecord) async {
        await attempt {
            self.failures[record.id] = nil
            _ = try await self.core.resumeTransfer(id: record.id)
        }
    }

    func cancel(_ record: TransferRecord) async {
        await attempt { _ = try await self.core.cancelTransfer(id: record.id) }
    }

    func remove(_ record: TransferRecord) async {
        await attempt {
            try await self.core.removeTransfer(id: record.id)
            self.records.removeAll { $0.id == record.id }
        }
    }

    func clearFinished() async {
        await attempt {
            _ = try await self.core.clearFinishedTransfers()
            await self.reload()
        }
    }

    func answer(_ question: ClashQuestion, _ choice: ClashChoice, applyToRest: Bool) async {
        // Forgotten before the answer goes, not after: the job's next
        // question can arrive while the answer is still on its way.
        let held = asked[question.transferId]
        if held?.incoming.path == question.incoming.path { asked[question.transferId] = nil }
        await attempt {
            try await self.core.answerClash(id: question.transferId, choice: choice, applyToRest: applyToRest)
        }
        if problem != nil, asked[question.transferId] == nil { asked[question.transferId] = held }
    }

    /// "Continue": the job may use mobile data.
    func useMobileData(_ question: MobileDataQuestion) async {
        do {
            try await core.useMobileData(id: question.transferId)
        } catch {
            // Wi-Fi may have come back a moment ago, and the job gone on by
            // itself: only a question that is still there is a problem.
            await reload()
            guard mobileQuestions.contains(where: { $0.transferId == question.transferId }) else { return }
            problem = (error as? FerryError) ?? .unexpected(error)
        }
    }

    /// "Cancel": nothing of the job has moved, and nothing will.
    func cancel(_ question: MobileDataQuestion) async {
        guard let record = records.first(where: { $0.id == question.transferId }) else { return }
        await cancel(record)
    }

    private func attempt(_ work: () async throws -> Void) async {
        do {
            try await work()
        } catch let error as FerryError {
            problem = error
        } catch {
            problem = .unexpected(error)
        }
    }
}

/// A job in words.
enum TransferWords {
    /// What a large transfer asks on mobile data: how much, and how sure
    /// that is (SPEC §9.7).
    static func ask(_ question: MobileDataQuestion) -> LocalizedStringResource {
        let size = FileFormat.size(question.bytes)
        if question.bytes == 0 {
            return "You are on mobile data, and the server does not say how large this is."
        }
        if question.unknownFiles > 0 {
            return "You are on mobile data. This is at least \(size); the server does not say how large every file is."
        }
        if question.resumed {
            return "You are on mobile data. This is at most \(size); files already copied in full are skipped."
        }
        return "You are on mobile data. This is \(size)."
    }

    /// "Copying 3 items", "Moving “Photos”", "Deleted 12 items".
    static func title(_ record: TransferRecord) -> LocalizedStringResource {
        let finished = record.state == .done
        let count = record.sourcePaths.count
        let name = record.sourcePaths.first.map(FileNames.name(of:)) ?? ""
        let single = count == 1
        // A job in or out of a vault keeps no names (SPEC §10.5): it is
        // told by what it does, not as "0 items".
        if count == 0 { return unnamed(record.kind, finished) }
        switch (record.kind, finished) {
        case (.copy, false): return single ? "Copying “\(name)”" : "Copying \(count) items"
        case (.copy, true): return single ? "Copied “\(name)”" : "Copied \(count) items"
        case (.move, false): return single ? "Moving “\(name)”" : "Moving \(count) items"
        case (.move, true): return single ? "Moved “\(name)”" : "Moved \(count) items"
        case (.delete, false): return single ? "Deleting “\(name)”" : "Deleting \(count) items"
        case (.delete, true): return single ? "Deleted “\(name)”" : "Deleted \(count) items"
        case (.compress, false): return single ? "Compressing “\(name)”" : "Compressing \(count) items"
        case (.compress, true): return single ? "Compressed “\(name)”" : "Compressed \(count) items"
        case (.extract, false): return "Extracting “\(name)”"
        case (.extract, true): return "Extracted “\(name)”"
        case (.verify, false): return "Comparing “\(name)”"
        case (.verify, true): return "Compared “\(name)”"
        case (.download, false): return "Downloading “\(name)”"
        case (.download, true): return "Downloaded “\(name)”"
        case (.upload, false): return "Uploading “\(name)”"
        case (.upload, true): return "Uploaded “\(name)”"
        }
    }

    private static func unnamed(_ kind: TransferKind, _ finished: Bool) -> LocalizedStringResource {
        switch kind {
        case .copy: finished ? "Copied files" : "Copying files"
        case .move: finished ? "Moved files" : "Moving files"
        case .delete: finished ? "Deleted files" : "Deleting files"
        case .compress: finished ? "Compressed files" : "Compressing files"
        case .extract: finished ? "Extracted an archive" : "Extracting an archive"
        case .verify: finished ? "Compared files" : "Comparing files"
        case .download: finished ? "Downloaded files" : "Downloading files"
        case .upload: finished ? "Uploaded files" : "Uploading files"
        }
    }

    static func symbol(_ kind: TransferKind) -> String {
        switch kind {
        case .copy: "doc.on.doc"
        case .move: "folder"
        case .delete: "trash"
        case .compress: "doc.zipper"
        case .extract: "shippingbox"
        case .verify: "checkmark.seal"
        case .download: "arrow.down.circle"
        case .upload: "arrow.up.circle"
        }
    }

    /// The state in a word or two. A job that waits is never called failed
    /// (SPEC §16.3).
    static func state(_ record: TransferRecord) -> LocalizedStringResource {
        switch record.state {
        case .queued: "Waiting for its turn"
        case .running:
            switch record.phase {
            case .preparing: "Counting"
            case .asking: "Needs an answer"
            case .idle, .working: "Working"
            }
        case .paused: "Paused"
        case .interrupted: "Interrupted"
        case .done: "Done"
        case .failed: "Finished with problems"
        case .cancelled: "Canceled"
        }
    }

    /// Why a job waits for a person, when it was not a person who paused
    /// it: an import whose connection or folder was changed (SPEC §6.19).
    static func whyItWaits(_ record: TransferRecord) -> LocalizedStringResource? {
        guard record.state == .paused, record.errorCode == LedElsewhere.code else { return nil }
        return
            "Its connection or folder was changed, so it waits. Resume puts the files where that leads now; Cancel leaves them out."
    }
}

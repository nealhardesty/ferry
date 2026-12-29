#if DEBUG
    import FerryCore
    import Foundation

    /// The preview's transfer queue. It keeps the rules of SPEC §9.2 that a
    /// screen can see: two jobs at once, a plan with totals before the first
    /// byte, a question when a file meets a file, pause, resume and cancel, and
    /// a folder that changes when the job is done.
    extension PreviewWorld {
        /// What a queued operation does.
        enum Work: Sendable {
            case copy(to: ItemPlace)
            case move(to: ItemPlace)
            case delete
            case duplicate
            case compress
            case extract
        }

        /// An import as the queue records it once it has ended: the
        /// stand-in writes the files at once, and the job is there to be
        /// seen in Transfers.
        func imported(_ paths: [String], bytes: UInt64, to folder: ItemPlace) -> TransferRecord {
            let record = state.withLock { state -> TransferRecord in
                state.nextID += 1
                let now = Self.tick(&state)
                var draft = Draft(
                    id: state.nextID, kind: .upload, sourceLocationId: nil, sourcePaths: paths,
                    destLocationId: folder.locationId, destPath: folder.path, createdMs: now)
                draft.state = .done
                draft.bytesDone = bytes
                draft.bytesTotal = bytes
                draft.filesDone = UInt64(paths.count)
                draft.filesTotal = UInt64(paths.count)
                draft.startedMs = now
                draft.finishedMs = now
                state.jobs[draft.id] = Job(record: draft, rule: .ask)
                return draft.frozen
            }
            send(.transferChanged(transfer: record))
            return record
        }

        func enqueue(_ work: Work, location: Int64, paths: [String], clash: ClashPolicy) throws -> TransferRecord {
            let record = try state.withLock { state -> TransferRecord in
                try Self.checkLocked(location, in: state)
                switch work {
                case .copy(let to):
                    if to.path.isEmpty { try Self.refuseShareLevel(to.locationId, [""], in: state) }
                case .move(let to):
                    if to.path.isEmpty { try Self.refuseShareLevel(to.locationId, [""], in: state) }
                    try Self.refuseShareLevel(location, paths, in: state)
                case .delete, .duplicate, .compress, .extract:
                    try Self.refuseShareLevel(location, paths, in: state)
                }
                state.nextID += 1
                let now = Self.tick(&state)
                var job = Job(
                    record: Self.record(id: state.nextID, work: work, location: location, paths: paths, now: now),
                    rule: clash)
                job.record.clash = clash
                Self.plan(&job, work: work, location: location, paths: paths, in: state)
                state.jobs[job.record.id] = job
                return job.record.frozen
            }
            send(.transferChanged(transfer: record))
            pump()
            return record
        }

        func transfers() -> [TransferRecord] {
            state.withLock { $0.jobs.values.map(\.record.frozen).sorted { $0.id > $1.id } }
        }

        func report(_ id: Int64) -> TransferReport? {
            state.withLock { $0.reports[id] }
        }

        func summary() -> QueueSummary {
            state.withLock { Self.summary(of: $0) }
        }

        func pause(_ id: Int64) throws -> TransferRecord {
            let record = try change(id) { job in
                switch job.record.state {
                case .running where job.record.mobileData != nil:
                    job.record.mobileData = nil
                    job.record.phase = .idle
                    job.record.state = .paused
                case .running: job.wantsPause = true
                case .queued: job.record.state = .paused
                default: break
                }
                job.record.canResume = true
            }
            return record
        }

        func resume(_ id: Int64) throws -> TransferRecord {
            let record = try change(id) { job in
                guard job.record.canResume else { return }
                job.wantsPause = false
                job.record.state = .queued
                job.record.errorCode = nil
                job.record.errorPath = nil
                if job.record.finishedMs != nil {
                    // A failed job runs again from the top (SPEC §9.7).
                    job.next = 0
                    job.failures = []
                    job.record.finishedMs = nil
                    job.record.filesDone = 0
                    job.record.bytesDone = 0
                }
            }
            pump()
            return record
        }

        func cancel(_ id: Int64) throws -> TransferRecord {
            var waiting: CheckedContinuation<(ClashChoice, Bool), Never>?
            let record = try change(id) { job in
                guard [.queued, .running, .paused, .interrupted].contains(job.record.state) else { return }
                waiting = job.answer
                job.answer = nil
                job.record.state = .cancelled
                job.record.phase = .idle
                job.record.question = nil
                job.record.mobileData = nil
                job.record.canResume = false
            }
            waiting?.resume(returning: (.skip, true))
            pump()
            return record
        }

        func answer(_ id: Int64, choice: ClashChoice, applyToRest: Bool) throws {
            let waiting = try state.withLock { state -> CheckedContinuation<(ClashChoice, Bool), Never>? in
                guard var job = state.jobs[id] else { throw FerryError.previewNotFound("transfer \(id)") }
                let waiting = job.answer
                job.answer = nil
                state.jobs[id] = job
                return waiting
            }
            waiting?.resume(returning: (choice, applyToRest))
        }

        func removeTransfer(_ id: Int64) {
            state.withLock { state in
                state.jobs[id] = nil
                state.reports[id] = nil
            }
        }

        func clearFinished() -> UInt64 {
            state.withLock { state in
                let finished = state.jobs.values.filter { Self.isFinished($0.record.state) }.map(\.record.id)
                for id in finished {
                    state.jobs[id] = nil
                    state.reports[id] = nil
                }
                return UInt64(finished.count)
            }
        }

        /// Waits until no job is queued or running. For tests.
        func settle() async {
            while state.withLock({ $0.jobs.values.contains { [.queued, .running].contains($0.record.state) } }) {
                try? await Task.sleep(for: .milliseconds(5))
            }
        }

        // MARK: Running

        private func change(_ id: Int64, _ body: (inout Job) -> Void) throws -> TransferRecord {
            let record = try state.withLock { state -> TransferRecord in
                guard var job = state.jobs[id] else { throw FerryError.previewNotFound("transfer \(id)") }
                body(&job)
                state.jobs[id] = job
                return job.record.frozen
            }
            send(.transferChanged(transfer: record))
            send(.queueProgress(summary: summary()))
            return record
        }

        /// Starts queued jobs while fewer than two are running (SPEC §9.2).
        private func pump() {
            let starting = state.withLock { state -> [TransferRecord] in
                var started: [TransferRecord] = []
                var running = state.jobs.values.filter { $0.record.state == .running }.count
                for id in state.jobs.keys.sorted() where running < 2 {
                    guard var job = state.jobs[id], job.record.state == .queued else { continue }
                    job.record.state = .running
                    // Before any of it moves (SPEC §9.7).
                    job.record.mobileData = Self.mobileQuestion(of: job, in: state)
                    job.record.phase = job.record.mobileData == nil ? .working : .asking
                    job.record.startedMs = job.record.startedMs ?? Self.tick(&state)
                    state.jobs[id] = job
                    started.append(job.record.frozen)
                    running += 1
                }
                return started
            }
            for record in starting {
                send(.transferChanged(transfer: record))
                if record.mobileData == nil { Task { await self.run(record.id) } }
            }
            send(.queueProgress(summary: summary()))
        }

        /// What a job asks before it uses mobile data, if it must.
        private static func mobileQuestion(of job: Job, in state: State) -> MobileDataQuestion? {
            guard let limit = state.asksAbove, !job.agreed else { return nil }
            var question = (bytes: UInt64(0), files: UInt64(0))
            for step in job.steps {
                guard case .copyFile = step.action, let from = step.from, let to = step.to,
                    from.locationId != to.locationId
                else { continue }
                let crossings = [from, to].filter { state.remote.contains($0.locationId) }.count
                guard crossings > 0 else { continue }
                question.bytes += step.bytes * UInt64(crossings)
                question.files += 1
            }
            guard question.bytes > limit else { return nil }
            return MobileDataQuestion(
                transferId: job.record.id, bytes: question.bytes, files: question.files, unknownFiles: 0,
                resumed: job.next > 0)
        }

        func useMobileData(_ id: Int64) throws {
            let asked = state.withLock { state in
                guard state.jobs[id]?.record.mobileData != nil else { return false }
                state.jobs[id]?.agreed = true
                return true
            }
            guard asked else { throw FerryError.previewNotFound("transfer \(id)") }
            letGo()
        }

        /// Starts the jobs that no longer have anything to ask.
        func letGo() {
            let free = state.withLock { state -> [TransferRecord] in
                var free: [TransferRecord] = []
                for (id, job) in state.jobs
                where job.record.mobileData != nil && Self.mobileQuestion(of: job, in: state) == nil {
                    state.jobs[id]?.record.mobileData = nil
                    state.jobs[id]?.record.phase = .working
                    if let record = state.jobs[id]?.record.frozen { free.append(record) }
                }
                return free
            }
            for record in free {
                send(.transferChanged(transfer: record))
                Task { await self.run(record.id) }
            }
        }

        private enum Outcome {
            case step(Step, ClashPolicy)
            case stop
        }

        private func run(_ id: Int64) async {
            while true {
                let pace = pace
                if pace > .zero { try? await Task.sleep(for: pace) } else { await Task.yield() }
                let outcome = state.withLock { state -> Outcome in
                    guard var job = state.jobs[id], job.record.state == .running else { return .stop }
                    if job.wantsPause {
                        job.wantsPause = false
                        job.record.state = .paused
                        job.record.phase = .idle
                        state.jobs[id] = job
                        return .stop
                    }
                    guard job.next < job.steps.count else {
                        Self.finish(&job, in: &state)
                        state.jobs[id] = job
                        return .stop
                    }
                    return .step(job.steps[job.next], job.rule)
                }
                guard case .step(let step, let rule) = outcome else { break }
                var choice: ClashPolicy = rule
                if rule == .ask, let question = clash(for: step, job: id) {
                    let (answer, rest) = await ask(id, question)
                    choice =
                        switch answer {
                        case .replace: .replace
                        case .keepBoth: .keepBoth
                        case .skip: .skip
                        }
                    if rest { state.withLock { $0.jobs[id]?.rule = choice } }
                }
                let progress = state.withLock { state -> TransferProgress? in
                    guard var job = state.jobs[id], job.record.state == .running else { return nil }
                    Self.apply(step, choice, job: &job, in: &state)
                    job.next += 1
                    job.record.phase = .working
                    job.record.question = nil
                    job.record.bytesDone += step.bytes
                    if case .makeFolder = step.action {} else { job.record.filesDone += 1 }
                    job.record.current = (step.to ?? step.from)?.path
                    state.jobs[id] = job
                    return TransferProgress(
                        transferId: id, phase: .working, bytesDone: job.record.bytesDone,
                        bytesTotal: job.record.bytesTotal, filesDone: job.record.filesDone,
                        filesTotal: job.record.filesTotal, current: job.record.current)
                }
                if let progress {
                    send(.transferProgress(progress: progress))
                    send(.queueProgress(summary: summary()))
                }
            }
            let (record, touched) = state.withLock { state -> (TransferRecord?, [ItemPlace]) in
                guard let job = state.jobs[id] else { return (nil, []) }
                var folders = Set<ItemPlace>()
                for step in job.steps.prefix(job.next) {
                    for place in [step.from, step.to].compactMap({ $0 }) {
                        folders.insert(ItemPlace(locationId: place.locationId, path: FileNames.parent(of: place.path)))
                    }
                }
                return (job.record.frozen, Array(folders))
            }
            if let record {
                send(.transferChanged(transfer: record))
                if record.state != .running {
                    for folder in touched { send(.folderChanged(locationId: folder.locationId, path: folder.path)) }
                }
            }
            pump()
        }

        /// The question a step raises: a file arriving where a file already is.
        private func clash(for step: Step, job id: Int64) -> ClashQuestion? {
            state.withLock { state in
                guard case .copyFile = step.action, let from = step.from, let to = step.to,
                    let incoming = state.files[from.locationId]?[from.path],
                    let existing = state.files[to.locationId]?[to.path], existing.kind == .file, from != to
                else { return nil }
                return ClashQuestion(
                    transferId: id, incoming: Self.item(from.locationId, from.path, incoming),
                    existing: Self.item(to.locationId, to.path, existing))
            }
        }

        private func ask(_ id: Int64, _ question: ClashQuestion) async -> (ClashChoice, Bool) {
            await withCheckedContinuation { continuation in
                let record = state.withLock { state -> TransferRecord? in
                    guard var job = state.jobs[id], job.record.state == .running else { return nil }
                    job.answer = continuation
                    job.record.phase = .asking
                    job.record.question = question
                    state.jobs[id] = job
                    return job.record.frozen
                }
                guard let record else {
                    continuation.resume(returning: (.skip, true))
                    return
                }
                send(.transferChanged(transfer: record))
                send(.transferNeedsAnswer(question: question))
                send(.queueProgress(summary: summary()))
            }
        }

        // MARK: Planning and doing

        private static func record(id: Int64, work: Work, location: Int64, paths: [String], now: Int64)
            -> Draft
        {
            let (kind, dest): (TransferKind, ItemPlace?) =
                switch work {
                case .copy(let to): (.copy, to)
                case .move(let to): (.move, to)
                case .delete: (.delete, nil)
                case .duplicate: (.copy, ItemPlace(locationId: location, path: FileNames.parent(of: paths.first ?? "")))
                case .compress: (.compress, nil)
                case .extract: (.extract, nil)
                }
            return Draft(
                id: id, kind: kind, sourceLocationId: location, sourcePaths: paths, destLocationId: dest?.locationId,
                destPath: dest?.path, createdMs: now)
        }

        /// Walks the selection and counts it, so progress has a total from the
        /// first byte (SPEC §9.7).
        private static func plan(_ job: inout Job, work: Work, location: Int64, paths: [String], in state: State) {
            let files = state.files[location] ?? [:]
            func tree(_ root: String) -> [(String, Node)] {
                files.filter { $0.key == root || $0.key.hasPrefix(root + "/") }
                    .sorted { $0.key < $1.key }
                    .map { ($0.key, $0.value) }
            }
            func free(_ name: String, in folder: ItemPlace, taken: inout Set<String>) -> String {
                var attempt = 1
                while true {
                    let candidate = FileNames.numbered(name, attempt)
                    let path = FileNames.join(folder.path, candidate)
                    if state.files[folder.locationId]?[path] == nil, !taken.contains(path) {
                        taken.insert(path)
                        return candidate
                    }
                    attempt += 1
                }
            }
            var steps: [Step] = []
            var taken = Set<String>()
            switch work {
            case .copy(let to), .move(let to):
                let isMove: Bool = if case .move = work { true } else { false }
                for root in paths {
                    var top = FileNames.name(of: root)
                    let sameFolder = to.locationId == location && to.path == FileNames.parent(of: root)
                    // A move onto itself does nothing; a copy onto itself is a
                    // duplicate (SPEC §9.7).
                    if sameFolder, isMove { continue }
                    if sameFolder { top = free(top, in: to, taken: &taken) }
                    for (path, node) in tree(root) {
                        let target = ItemPlace(
                            locationId: to.locationId,
                            path: FileNames.join(to.path, top + path.dropFirst(root.count)))
                        steps.append(
                            Step(
                                action: node.kind == .folder ? .makeFolder : .copyFile,
                                from: ItemPlace(locationId: location, path: path), to: target, bytes: node.size ?? 0))
                    }
                    if isMove {
                        for (path, _) in tree(root).reversed() {
                            steps.append(Step(action: .remove, from: ItemPlace(locationId: location, path: path)))
                        }
                    }
                }
            case .delete:
                for root in paths {
                    for (path, node) in tree(root).reversed() {
                        steps.append(
                            Step(
                                action: .remove, from: ItemPlace(locationId: location, path: path),
                                bytes: node.size ?? 0))
                    }
                }
            case .duplicate:
                for root in paths {
                    let folder = ItemPlace(locationId: location, path: FileNames.parent(of: root))
                    let top = free(FileNames.numbered(FileNames.name(of: root), 2), in: folder, taken: &taken)
                    job.created = ItemPlace(locationId: location, path: FileNames.join(folder.path, top))
                    for (path, node) in tree(root) {
                        steps.append(
                            Step(
                                action: node.kind == .folder ? .makeFolder : .copyFile,
                                from: ItemPlace(locationId: location, path: path),
                                to: ItemPlace(
                                    locationId: location,
                                    path: FileNames.join(folder.path, top + path.dropFirst(root.count))),
                                bytes: node.size ?? 0))
                    }
                }
            case .compress:
                let folder = ItemPlace(locationId: location, path: FileNames.parent(of: paths.first ?? ""))
                let base = paths.count == 1 ? FileNames.split(FileNames.name(of: paths[0])).stem : "Archive"
                let name = free(base + ".zip", in: folder, taken: &taken)
                let total = paths.flatMap(tree).reduce(UInt64(0)) { $0 + ($1.1.size ?? 0) }
                let place = ItemPlace(locationId: location, path: FileNames.join(folder.path, name))
                job.created = place
                steps.append(Step(action: .write(nil), to: place, bytes: total * 7 / 10))
            case .extract:
                for archive in paths {
                    let folder = ItemPlace(locationId: location, path: FileNames.parent(of: archive))
                    let name = free(FileNames.split(FileNames.name(of: archive)).stem, in: folder, taken: &taken)
                    let root = FileNames.join(folder.path, name)
                    job.created = ItemPlace(locationId: location, path: root)
                    steps.append(Step(action: .makeFolder, to: ItemPlace(locationId: location, path: root)))
                    for entry in PreviewSeed.archiveEntries where !entry.isFolder {
                        steps.append(
                            Step(
                                action: .write(nil),
                                to: ItemPlace(locationId: location, path: FileNames.join(root, entry.path)),
                                bytes: entry.size ?? 0))
                    }
                }
            }
            job.steps = steps
            job.record.bytesTotal = steps.reduce(0) { $0 + $1.bytes }
            job.record.filesTotal = UInt64(
                steps.filter { if case .makeFolder = $0.action { false } else { true } }.count)
        }

        private static func apply(_ step: Step, _ rule: ClashPolicy, job: inout Job, in state: inout State) {
            let now = tick(&state)
            switch step.action {
            case .makeFolder:
                guard let to = step.to else { return }
                ensureFolders(to, now: now, in: &state)
            case .copyFile:
                guard let from = step.from, var to = step.to, var node = state.files[from.locationId]?[from.path]
                else {
                    job.failures.append(
                        TransferFailure(path: step.from?.path ?? "", error: .previewNotFound(step.from?.path ?? "")))
                    return
                }
                if state.damaged.contains(from) {
                    // A file cut short is not copied; the rest goes on
                    // (SPEC §10.4).
                    job.failures.append(TransferFailure(path: from.path, error: damagedError(from.path)))
                    return
                }
                if state.locked.contains(to.locationId) {
                    job.failures.append(
                        TransferFailure(
                            path: from.path,
                            error: .Locked(
                                detail: ErrorDetail(code: "vault.locked", retryable: true, path: nil, message: nil))))
                    return
                }
                if let existing = state.files[to.locationId]?[to.path], from != to {
                    if existing.kind == .folder {
                        // A folder is never replaced by a file (SPEC §9.7).
                        job.failures.append(TransferFailure(path: from.path, error: .previewExists(to.path)))
                        return
                    }
                    switch rule {
                    case .skip: return
                    case .replace, .ask: break
                    case .keepBoth:
                        var attempt = 2
                        let folder = FileNames.parent(of: to.path)
                        let name = FileNames.name(of: to.path)
                        while state.files[to.locationId]?[FileNames.join(folder, FileNames.numbered(name, attempt))]
                            != nil
                        {
                            attempt += 1
                        }
                        to = ItemPlace(
                            locationId: to.locationId, path: FileNames.join(folder, FileNames.numbered(name, attempt)))
                    }
                }
                ensureFolders(
                    ItemPlace(locationId: to.locationId, path: FileNames.parent(of: to.path)), now: now, in: &state)
                node.version = 1
                state.files[to.locationId, default: [:]][to.path] = node
            case .remove:
                guard let from = step.from else { return }
                // Emptied folders go last, and only when empty (SPEC §9.7).
                let hasChildren = (state.files[from.locationId] ?? [:]).keys.contains { $0.hasPrefix(from.path + "/") }
                if !hasChildren { state.files[from.locationId]?[from.path] = nil }
            case .write(let content):
                guard let to = step.to else { return }
                ensureFolders(
                    ItemPlace(locationId: to.locationId, path: FileNames.parent(of: to.path)), now: now, in: &state)
                state.files[to.locationId, default: [:]][to.path] = Node(
                    kind: .file, size: content.map { UInt64($0.count) } ?? step.bytes, modifiedMs: now, content: content
                )
            }
        }

        private static func ensureFolders(_ place: ItemPlace, now: Int64, in state: inout State) {
            for crumb in FileNames.crumbs(of: place.path)
            where state.files[place.locationId]?[crumb.path] == nil {
                state.files[place.locationId, default: [:]][crumb.path] = Node(
                    kind: .folder, size: nil, modifiedMs: now)
            }
        }

        private static func finish(_ job: inout Job, in state: inout State) {
            let now = tick(&state)
            job.record.phase = .idle
            job.record.current = nil
            job.record.finishedMs = now
            // Done only if every item was handled (SPEC §9.7).
            if let first = job.failures.first {
                job.record.state = .failed
                job.record.errorCode = first.error.code
                job.record.errorPath = first.path
                job.record.canResume = true
            } else {
                job.record.state = .done
                job.record.canResume = false
            }
            state.reports[job.record.id] = TransferReport(
                handled: UInt64(job.next - job.failures.count), skipped: 0, failureCount: UInt64(job.failures.count),
                failures: job.failures, differenceCount: 0, differences: [], same: 0, created: job.created)
        }

        static func isFinished(_ state: TransferState) -> Bool {
            [.done, .failed, .cancelled].contains(state)
        }

        private static func summary(of state: State) -> QueueSummary {
            let open = state.jobs.values.map(\.record).filter { !isFinished($0.state) }
            let totals = open.map(\.bytesTotal)
            let counts = open.map(\.filesTotal)
            return QueueSummary(
                running: UInt32(open.filter { $0.state == .running && $0.phase != .asking }.count),
                queued: UInt32(open.filter { $0.state == .queued }.count),
                held: UInt32(
                    open.filter { [.paused, .interrupted].contains($0.state) || $0.phase == .asking }.count),
                bytesDone: open.reduce(0) { $0 + $1.bytesDone },
                bytesTotal: totals.contains(nil) ? nil : totals.reduce(0) { $0 + ($1 ?? 0) },
                filesDone: open.reduce(0) { $0 + $1.filesDone },
                filesTotal: counts.contains(nil) ? nil : counts.reduce(0) { $0 + ($1 ?? 0) })
        }
    }

    extension PreviewWorld {
        /// A job's record while it changes. The generated `TransferRecord` is
        /// immutable, so the queue keeps this and freezes it to send.
        struct Draft: Sendable {
            var id: Int64
            var kind: TransferKind
            var state: TransferState = .queued
            var phase: TransferPhase = .idle
            var sourceLocationId: Int64?
            var sourcePaths: [String]
            var destLocationId: Int64?
            var destPath: String?
            var clash: ClashPolicy = .ask
            var bytesDone: UInt64 = 0
            var bytesTotal: UInt64?
            var filesDone: UInt64 = 0
            var filesTotal: UInt64?
            var current: String?
            var question: ClashQuestion?
            var mobileData: MobileDataQuestion?
            var errorCode: String?
            var errorPath: String?
            var createdMs: Int64
            var startedMs: Int64?
            var finishedMs: Int64?
            var canResume = false

            var frozen: TransferRecord {
                TransferRecord(
                    id: id, kind: kind, state: state, phase: phase, sourceLocationId: sourceLocationId,
                    sourcePaths: sourcePaths, destLocationId: destLocationId, destPath: destPath, clash: clash,
                    bytesDone: bytesDone, bytesTotal: bytesTotal, filesDone: filesDone, filesTotal: filesTotal,
                    current: current, question: question, mobileData: mobileData, errorCode: errorCode,
                    errorPath: errorPath, createdMs: createdMs, startedMs: startedMs, finishedMs: finishedMs,
                    canResume: canResume)
            }
        }
    }
#endif

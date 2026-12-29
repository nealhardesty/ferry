import BackgroundTasks
import FerryCore
import Foundation
import Synchronization

/// Continued processing (SPEC §19.4): a run somebody started carries on
/// after Ferry leaves the screen. When such a run begins, Ferry asks the
/// system for a continued-processing task named for the sync; the system
/// then lets the app go on working in the background while the task
/// lives, and shows its progress.
///
/// The task is tied to the run, both ways: it is completed when the run
/// ends, and when the system takes the time away the run is told to
/// *expire*, so it ends waiting with `out_of_time`, keeps what it copied,
/// and is owed the rest (SPEC §15.4).
enum ContinuedRuns {
    /// The core the handlers follow runs in, and the identifiers a handler
    /// has been registered for in this process.
    private static let state = Mutex<(core: (any CoreClient)?, registered: Set<String>)>((nil, []))

    /// The runs a person started that may still be under way, by sync,
    /// with the sync's name: what `leaving` asks for.
    private static let begun = Mutex<[Int64: String]>([:])

    /// A run a person started has begun. Nothing is asked of the system
    /// yet: its progress display comes down over the top of the screen,
    /// over the very controls in use, while Ferry's own strip already
    /// says the same at the foot (SPEC §16.1). The task is asked for when
    /// Ferry is about to leave the screen (`leaving`), which is when it
    /// is wanted.
    static func began(syncId: Int64, name: String) {
        begun.withLock { $0[syncId] = name }
    }

    /// Ferry is leaving the screen (the scene went inactive): asks for a
    /// continued task for each run a person started that is still going.
    /// Still in front at that moment, which is what the system requires.
    static func leaving() async {
        let noted = begun.withLock { $0 }
        guard !noted.isEmpty, let core = state.withLock({ $0.core }) else { return }
        let running = Set(await core.runningSyncs().filter { !$0.isFinished() }.map { $0.syncId() })
        begun.withLock { begun in begun = begun.filter { running.contains($0.key) } }
        for (syncId, name) in noted where running.contains(syncId) {
            await ask(syncId: syncId, name: name)
        }
    }

    /// Says which core the runs are in. Nothing is registered yet: the
    /// permitted identifier is a pattern (`….sync.now.*`), and a handler is
    /// registered for each whole identifier the first time it is asked for.
    /// The system stops the app, with an assertion, when a request is
    /// submitted under an identifier nothing was registered for, and a
    /// handler registered for the pattern itself does not count (SPEC §27,
    /// 2026-12-26).
    static func register(core: any CoreClient) {
        state.withLock { $0.core = core }
    }

    /// Registers the handler for one sync's identifier, once. False when
    /// there is no core to follow or the system would not take it; then
    /// nothing may be submitted.
    private static func registered(_ identifier: String, syncId: Int64) -> Bool {
        state.withLock { state in
            if state.registered.contains(identifier) { return true }
            guard let core = state.core else { return false }
            let taken = BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: nil) { task in
                guard let task = task as? BGContinuedProcessingTask else {
                    task.setTaskCompleted(success: false)
                    return
                }
                let box = Unchecked(task)
                Task { await follow(box, syncId: syncId, core: core) }
            }
            if taken { state.registered.insert(identifier) }
            return taken
        }
    }

    /// Asks for a continued task for a run that is under way. The
    /// system refuses when Ferry is not in front, or when it has no room;
    /// either way the run goes on as it would have without.
    static func ask(syncId: Int64, name: String) async {
        let identifier = BackgroundTaskID.continued(syncId: syncId)
        guard registered(identifier, syncId: syncId) else { return }
        let request = BGContinuedProcessingTaskRequest(
            identifier: identifier,
            title: String(localized: "Syncing “\(name)”"),
            subtitle: String(localized: "Comparing the two folders"))
        // Now or not at all: a run that has ended needs no task later.
        request.strategy = .fail
        try? await BGTaskScheduler.shared.submitTaskRequest(request)
    }

    private static func follow(_ box: Unchecked<BGContinuedProcessingTask>, syncId: Int64, core: any CoreClient) async {
        let task = box.value
        guard let run = await core.runningSyncs().first(where: { $0.syncId() == syncId && !$0.isFinished() }) else {
            // It ended before the system got round to the task.
            task.setTaskCompleted(success: true)
            return
        }
        task.expirationHandler = { run.expire() }
        task.progress.totalUnitCount = 1000
        let follower = RunFollower(core: core, syncId: syncId) { live in
            guard let live else { return }
            let task = box.value
            if let fraction = live.fraction {
                task.progress.completedUnitCount = Int64(fraction * 1000)
                task.updateTitle(
                    task.title, subtitle: String(localized: "\(live.itemsDone) of \(live.itemsTotal) files"))
            }
        }
        let outcome = try? await run.wait()
        follower.stop()
        task.progress.completedUnitCount = 1000
        task.setTaskCompleted(success: outcome != nil)
    }
}

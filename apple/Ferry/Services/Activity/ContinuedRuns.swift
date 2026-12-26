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
    /// Registers the handler. Unlike the two wake tasks this may be done
    /// at any time, but launch is where the others are.
    static func register(core: any CoreClient) {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: BackgroundTaskID.continuedWildcard, using: nil) { task in
            guard let task = task as? BGContinuedProcessingTask,
                let syncId = Int64(task.identifier.dropFirst(BackgroundTaskID.continuedPrefix.count + 1))
            else {
                task.setTaskCompleted(success: false)
                return
            }
            let box = Unchecked(task)
            Task { await follow(box, syncId: syncId, core: core) }
        }
    }

    /// Asks for a continued task for a run that has just begun. The
    /// system refuses when Ferry is not in front, or when it has no room;
    /// either way the run goes on as it would have without.
    static func ask(syncId: Int64, name: String) async {
        let request = BGContinuedProcessingTaskRequest(
            identifier: BackgroundTaskID.continued(syncId: syncId),
            title: String(localized: "Syncing “\(name)”"),
            subtitle: String(localized: "Comparing the two sides"))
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

import FerryCore
import Foundation
import Synchronization

/// Follows one sync's run through the core's events and says how far it
/// has got: for a Shortcuts action's progress and for the Live Activity,
/// neither of which has a screen's session to read. `nil` is told when the
/// run has ended.
final class RunFollower: Sendable {
    private let task: Task<Void, Never>

    init(core: any CoreClient, syncId: Int64, onChange: @escaping @Sendable (LiveRun?) -> Void) {
        let events = core.events()
        task = Task {
            var live: LiveRun?
            for await event in events {
                if Task.isCancelled { return }
                switch event {
                case .syncRunStarted(let runId, let started, _) where started == syncId:
                    live = LiveRun(runId: runId, syncId: syncId)
                    onChange(live)
                case .syncRunFinished(_, let finished, _, _) where finished == syncId:
                    live = nil
                    onChange(nil)
                default:
                    guard let runId = event.syncRunId, runId == live?.runId else { continue }
                    let before = live
                    live?.apply(event)
                    if live != before { onChange(live) }
                }
            }
        }
    }

    func stop() {
        task.cancel()
    }
}

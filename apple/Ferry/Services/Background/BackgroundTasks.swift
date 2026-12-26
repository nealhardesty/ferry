import BackgroundTasks
import FerryCore
import Foundation
import UIKit

/// Ferry's background tasks, registered with the system (SPEC §19.4).
///
/// Everything here is deliberately outside the main actor: the system
/// calls a task's launch handler and its expiration handler on queues of
/// its own, and a closure made in main-actor code would be checked against
/// the main queue and end the app.
enum BackgroundTasks {
    /// Registers the handler of each identifier in
    /// `BGTaskSchedulerPermittedIdentifiers`. **Once, and before the app
    /// has finished launching**: the system ends an app that registers an
    /// identifier twice, and ignores one registered late.
    static func register(parts: WakeSession.Parts) {
        let scheduler = BGTaskScheduler.shared
        scheduler.register(forTaskWithIdentifier: BackgroundTaskID.refresh, using: nil) { task in
            handle(task, source: .refresh, parts: parts)
        }
        scheduler.register(forTaskWithIdentifier: BackgroundTaskID.processing, using: nil) { task in
            handle(task, source: .processing, parts: parts)
        }
    }

    /// The whole of a background task: one wake (`WakeSession.run`), cut
    /// off the moment the system says so, and completed when it returns.
    static func handle(_ task: BGTask, source: WakeSource, parts: WakeSession.Parts) {
        let session = WakeSession(source: source, parts: parts)
        task.expirationHandler = { session.expire() }
        let done = Unchecked(task)
        Task {
            let entry = await session.run()
            done.value.setTaskCompleted(success: entry.failure == nil)
        }
    }
}

/// Carries a value the compiler cannot prove safe to pass between threads
/// and that is: an object the system hands over to be used from anywhere
/// (`BGTask`, a completion handler).
struct Unchecked<Value>: @unchecked Sendable {
    let value: Value

    init(_ value: Value) {
        self.value = value
    }
}

/// Files the shared parcels that say where they go (SPEC §21.6), with
/// nobody to ask: the half of the share inbox a background wake can do.
/// A parcel with no place, or whose place is gone or refuses it, is left
/// for the next time Ferry is in front of its user.
enum ShareInboxFiler {
    static func fileDecided(core: any CoreClient, container: URL? = ShareInbox.container()) async -> Int {
        guard let container else { return 0 }
        let parcels = ShareInbox.parcels(in: container)
        guard !parcels.isEmpty, let locations = try? await core.locations() else { return 0 }
        var filed = 0
        for parcel in parcels {
            guard let destination = parcel.manifest.destination,
                locations.contains(where: { $0.id == destination.locationId && $0.kind != .vault })
            else { continue }
            let files = parcel.files
            guard !files.isEmpty else { continue }
            let place = ItemPlace(locationId: destination.locationId, path: destination.path)
            // `importFiles` copies into Ferry's own staging before it
            // returns: from there the queue owns the files.
            guard (try? await core.importFiles(files, to: place)) != nil else { continue }
            ShareInbox.remove(parcel)
            filed += files.count
        }
        return filed
    }
}

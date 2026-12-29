import FerryCore
import Foundation

/// Watches the device folders of the syncs that run on change
/// (SPEC §5.7, "On change"), and tells the core when something in one
/// changed. The core does the rest: it waits for the change to go quiet
/// for the trigger's delay and runs the sync.
///
/// **What iOS lets an app observe.** A file presenter on a folder hears of
/// changes below it that another process made through file coordination:
/// the Files app, an app editing a document in place, iCloud. It does not
/// hear of everything (a program that writes without coordinating is
/// silent), and it hears nothing while Ferry is suspended. So on change is
/// a convenience while Ferry is open, and the sync's next scheduled or
/// on-open run finds whatever it missed.
///
/// Only folders in Ferry's own storage are watched. A folder picked from
/// another app needs its permission opened to be watched at all, and a
/// server has no watcher: both are left to the other triggers.
@MainActor
final class FolderWatchers {
    private var presenters: [Int64: WatchedFolder] = [:]
    private let onChange: @Sendable (Int64) -> Void

    init(onChange: @escaping @Sendable (Int64) -> Void) {
        self.onChange = onChange
    }

    /// The folders to watch: each device location, without a bookmark, on
    /// either side of an enabled sync that has the on-change trigger, or
    /// holding a repository that syncs after changes (SPEC §11.3).
    nonisolated static func wanted(
        syncs: [SyncOverview], locations: [LocationRecord], repositoryLocations: Set<Int64> = []
    ) -> [Int64: String] {
        let byId = Dictionary(locations.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var wanted: [Int64: String] = [:]
        for sync in syncs where sync.sync.settings.enabled {
            guard
                sync.sync.settings.triggers.contains(where: {
                    if case .onChange = $0 { return true }
                    return false
                })
            else { continue }
            let sides = [sync.sync.settings.hubLocationId] + sync.targets.filter(\.enabled).map(\.locationId)
            for id in sides {
                guard let location = byId[id], location.kind == .device, !location.hasBookmark, !location.path.isEmpty
                else { continue }
                wanted[id] = location.path
            }
        }
        for id in repositoryLocations {
            guard let location = byId[id], location.kind == .device, !location.hasBookmark, !location.path.isEmpty
            else { continue }
            wanted[id] = location.path
        }
        return wanted
    }

    /// Watches exactly these, dropping what is no longer wanted.
    func watch(_ wanted: [Int64: String]) {
        for (id, presenter) in presenters where wanted[id] != presenter.path {
            NSFileCoordinator.removeFilePresenter(presenter)
            presenters[id] = nil
        }
        for (id, path) in wanted where presenters[id] == nil {
            let presenter = WatchedFolder(locationId: id, path: path, onChange: onChange)
            NSFileCoordinator.addFilePresenter(presenter)
            presenters[id] = presenter
        }
    }

    /// The app left the screen: a presenter left registered can hold up
    /// other apps' writes while Ferry is suspended.
    func pause() {
        watch([:])
    }

    var watched: Set<Int64> { Set(presenters.keys) }
}

/// One watched folder. Several changes close together are told once.
final class WatchedFolder: NSObject, NSFilePresenter, @unchecked Sendable {
    let locationId: Int64
    let path: String
    let presentedItemURL: URL?
    let presentedItemOperationQueue: OperationQueue
    private let onChange: @Sendable (Int64) -> Void
    /// Touched only on `presentedItemOperationQueue`, which is serial.
    private var pending: DispatchWorkItem?

    init(locationId: Int64, path: String, onChange: @escaping @Sendable (Int64) -> Void) {
        self.locationId = locationId
        self.path = path
        presentedItemURL = URL(filePath: path, directoryHint: .isDirectory)
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        queue.name = "ferry.folder-watcher"
        presentedItemOperationQueue = queue
        self.onChange = onChange
    }

    func presentedSubitemDidChange(at url: URL) { changed() }
    func presentedSubitemDidAppear(at url: URL) { changed() }
    func presentedSubitem(at oldURL: URL, didMoveTo newURL: URL) { changed() }
    func presentedItemDidChange() { changed() }

    // The completion-handler form on purpose: the async form of this
    // requirement crashes the compiler (Swift 6.4.4, in the thunk it
    // makes for Objective-C).
    func accommodatePresentedSubitemDeletion(
        at url: URL, completionHandler: @escaping @Sendable ((any Error)?) -> Void
    ) {
        changed()
        completionHandler(nil)
    }

    /// Called by the system on the presenter's queue, and by a test.
    func changed() {
        presentedItemOperationQueue.addOperation { [self] in
            pending?.cancel()
            let id = locationId
            let tell = onChange
            let work = DispatchWorkItem { tell(id) }
            pending = work
            DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 0.5, execute: work)
        }
    }
}

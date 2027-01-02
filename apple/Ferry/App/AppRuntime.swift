import FerryCore
import Foundation
import UIKit
import UserNotifications

/// What the app has one of for as long as the process lives, whether or not
/// it has a window: the core, the model above the screens, and the parts
/// unattended sync is made of (SPEC §15, §19.4).
///
/// **A background launch has no scene.** The system starts Ferry for a
/// background task, a notification's button or a finished transfer, and
/// nothing of SwiftUI runs; so what those need is made here, at launch, and
/// not in a view.
@MainActor
final class AppRuntime {
    static let shared = AppRuntime()

    let core: any CoreClient
    let model: AppModel
    let notifications: any NotificationCentre
    let scheduler: BackgroundScheduler
    let notifier: Notifier
    let wakeLog: BackgroundRunLog
    let wakeParts: WakeSession.Parts
    /// The Live Activity of a run somebody started (SPEC §21.5).
    let activities: SyncActivityCentre
    /// The folders of on-change syncs, watched while Ferry is open.
    let watchers: FolderWatchers
    /// The locations of the repositories that sync after changes.
    private var repositoryLocations: Set<Int64> = []
    /// Kept: the notification centre holds its delegate weakly.
    private var notificationDelegate: NotificationDelegate?
    private var scheduling: Task<Void, Never>?
    /// What Ferry last asked the system for, and when: shown in
    /// Diagnostics beside what the system says it holds.
    private(set) var lastAsked: [WakeEntry.Asked] = []
    private(set) var lastAskedAt: Date?

    private init() {
        let core = Self.makeCore()
        self.core = core
        model = AppModel(core: core, launch: .fromProcess())
        let stoodIn = !(core is LiveCore)
        notifications = Self.makeNotifications(stoodIn: stoodIn)
        scheduler = BackgroundScheduler(system: Self.makeScheduler(stoodIn: stoodIn))
        notifier = Notifier(centre: notifications, core: core, problems: ToldProblems(kept: !stoodIn))
        wakeLog = stoodIn ? BackgroundRunLog(file: nil) : .shared
        wakeParts = WakeSession.Parts(
            core: core, scheduler: scheduler, notifier: notifier, log: wakeLog,
            fileShares: { await ShareInboxFiler.fileDecided(core: core) },
            backUp: {
                // Over the stand-in core nothing wakes Ferry.
                guard !stoodIn else { return false }
                return await BackupMaker(core: core, defaults: .standard, icloud: ICloud.account)
                    .makeIfDue(.background)
            })
        activities = Self.makeActivities(core: core)
        watchers = FolderWatchers { locationId in
            Task { await core.noteChanged(locationId: locationId) }
        }
    }

    /// Live Activities are the system's own, over the real core and over
    /// the stand-in alike: the stand-in's sample runs are how the Lock
    /// Screen and the island are looked at in a simulator. Only the host
    /// of the unit tests shows nothing.
    private static func makeActivities(core: any CoreClient) -> SyncActivityCentre {
        #if DEBUG
            if ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil {
                return SyncActivityCentre(core: core, presenter: RecordingActivities())
            }
        #endif
        let live = core is LiveCore
        return SyncActivityCentre(core: core, presenter: SystemActivities()) { syncId, name in
            // Over the stand-in there is no run for the system to continue.
            // Noted now, asked for when Ferry leaves the screen.
            if live { ContinuedRuns.began(syncId: syncId, name: name) }
        }
    }

    /// The real core. A debug build launched with `-FerryPreviewCore YES`
    /// runs over the stand-in and its sample files instead: that is how the
    /// interface tests and the screenshots see every screen with no store.
    /// So does the app when it is only the host of the unit tests, which
    /// start a real core of their own on the same database: two at once
    /// made that test fail with "database is locked".
    private static func makeCore() -> any CoreClient {
        #if DEBUG
            FreshStart.forgetPlacesIfAsked()
            let hostsUnitTests = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
            if hostsUnitTests || LaunchArguments.bool("FerryPreviewCore") {
                // It remembers nothing of the run before, and neither may
                // the caches of what was read in it.
                for folder in [PDFScanStore.folder, ReadingPictures.folder] {
                    try? FileManager.default.removeItem(at: folder)
                }
                return PreviewCore()
            }
            FreshStart.applyIfAsked()
        #endif
        return LiveCore()
    }

    /// The system's notification centre. Over the stand-in core, and when
    /// a test says so (`-FerryNotifications allowed|ask|denied`), one that
    /// posts nothing and remembers everything: the system's question cannot
    /// be answered by a test.
    private static func makeNotifications(stoodIn: Bool) -> any NotificationCentre {
        #if DEBUG
            let asked = LaunchArguments.string("FerryNotifications")
            if stoodIn || asked != nil {
                let permission: NotificationPermission =
                    switch asked {
                    case "allowed": .allowed
                    case "denied": .denied
                    default: .notAsked
                    }
                return RecordingNotificationCentre(permission: permission)
            }
        #endif
        return SystemNotificationCentre()
    }

    private static func makeScheduler(stoodIn: Bool) -> any TaskScheduling {
        #if DEBUG
            if stoodIn { return RecordingTaskScheduler() }
        #endif
        return SystemTaskScheduler()
    }

    /// Whether a core is the app's own and not a preview's or a test's:
    /// only that one drives what the system is asked for.
    static func isLive(_ core: any CoreClient) -> Bool {
        (core as AnyObject) === (shared.core as AnyObject)
    }

    // MARK: Launch

    /// What must be done before the app has finished launching: the
    /// background tasks' handlers, and the notifications' delegate, which a
    /// tap that launched the app is delivered to at once.
    func launched() {
        BackgroundTasks.register(parts: wakeParts)
        SystemNotificationCentre.registerCategories()
        let delegate = NotificationDelegate(parts: wakeParts)
        notificationDelegate = delegate
        UNUserNotificationCenter.current().delegate = delegate
        let core = core
        if core is LiveCore { ContinuedRuns.register(core: core) }
        // Stop, on the Live Activity: the run is told to stop as Cancel
        // does, and ends as cancelled, with what it copied kept.
        SyncActivityHooks.onStop { syncId in
            for run in await core.runningSyncs() where run.syncId() == syncId { run.cancel() }
        }
        let notifier = notifier
        let events = core.events()
        Task {
            for await event in events {
                guard case .syncRunFinished(let runId, let syncId, let result, _) = event else { continue }
                await notifier.finished(syncId: syncId, runId: runId, result: result)
            }
        }
        let activities = activities
        Task {
            await activities.start()
            #if DEBUG
                await SyncActivityDemo.showIfAsked()
            #endif
        }
    }

    // MARK: The next wake

    /// Asks the core when it next wants to be woken and asks the system
    /// for that (SPEC §19.4). Called when the app goes to the background
    /// and whenever the syncs change; several calls close together are one.
    func scheduleNextWake() {
        scheduling?.cancel()
        scheduling = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            await self?.scheduleNextWakeNow()
        }
    }

    /// The same, at once: the app is on its way to the background and has
    /// seconds left.
    func scheduleNextWakeNow() async {
        scheduling?.cancel()
        let request = DueRequest.wake(.backgroundProcessing, deadline: nil, inBackground: true)
        guard let report = try? await core.dueReport(request: request) else { return }
        lastAsked = await scheduler.schedule(WakeWish(report))
        lastAskedAt = Date()
    }

    /// The app left the screen: the next wake is asked for while there is
    /// still time, under a short background assertion so that the request
    /// is not cut off half-made.
    func enteredBackground() {
        watchers.pause()
        let application = UIApplication.shared
        var assertion = UIBackgroundTaskIdentifier.invalid
        assertion = application.beginBackgroundTask(withName: "ferry.schedule") {
            application.endBackgroundTask(assertion)
            assertion = .invalid
        }
        Task {
            await scheduleNextWakeNow()
            await core.logNote(area: "wake", message: "went to the background; \(lastAsked.count) wake(s) asked for")
            application.endBackgroundTask(assertion)
            assertion = .invalid
        }
    }

    /// The syncs or their standings changed: the overdue notices, the
    /// badge and the next wake follow.
    func syncsChanged(standings: [SyncStanding], names: [Int64: String]) {
        scheduleNextWake()
        watchFolders()
        let notifier = notifier
        Task { await notifier.refresh(standings: standings, names: names) }
    }

    /// Which repositories sync by themselves changed (SPEC §11.3): their
    /// folders are watched, and the next wake follows.
    func repositoriesChanged(watching locations: Set<Int64>) {
        guard locations != repositoryLocations else { return }
        repositoryLocations = locations
        watchFolders()
    }

    private func watchFolders() {
        Task {
            guard let syncs = try? await core.syncs(), let locations = try? await core.locations() else { return }
            // Not while the app is in the background: see `enteredBackground`.
            guard UIApplication.shared.applicationState != .background else { return }
            watchers.watch(
                FolderWatchers.wanted(syncs: syncs, locations: locations, repositoryLocations: repositoryLocations))
        }
    }

    /// Runs one wake by hand, as the system would: for Diagnostics, and
    /// for `-FerryWake <source>` in a debug build.
    @discardableResult
    func wakeNow(_ source: WakeSource, syncId: Int64? = nil) async -> WakeEntry {
        await WakeSession(source: source, syncId: syncId, parts: wakeParts).run()
    }
}

/// Hears taps on notifications and on their buttons (SPEC §21.4).
final class NotificationDelegate: NSObject, UNUserNotificationCenterDelegate, Sendable {
    private let parts: WakeSession.Parts

    init(parts: WakeSession.Parts) {
        self.parts = parts
    }

    /// With Ferry in front, a notice is still shown: the sync it is about
    /// may be three screens away. Quietly, since the app is being looked at.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list]
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let action: String? =
            response.actionIdentifier == UNNotificationDefaultActionIdentifier ? nil : response.actionIdentifier
        guard action != UNNotificationDismissActionIdentifier else { return }
        let userInfo = response.notification.request.content.userInfo
        guard let asked = NoticeResponse.response(action: action, userInfo: userInfo) else { return }
        switch asked {
        case .run(let syncId):
            // Run Now, without opening Ferry: one wake for one sync, in
            // the half-minute the system gives a notification's button.
            await WakeSession(source: .notification, syncId: syncId, parts: parts).run()
        case .go(let destination):
            await MainActor.run { AppRouter.shared.go(destination) }
        }
    }
}

#if DEBUG
    import Synchronization

    /// A scheduler that asks the system for nothing and remembers what it
    /// was asked: over the stand-in core, and in the unit tests.
    final class RecordingTaskScheduler: TaskScheduling {
        private let state = Mutex<(asks: [TaskAsk], submitted: Int, refuse: (any Error)?)>(([], 0, nil))

        var asks: [TaskAsk] { state.withLock { $0.asks } }
        var submitted: Int { state.withLock { $0.submitted } }

        /// Makes every later request fail with this.
        func refuse(with error: (any Error)?) { state.withLock { $0.refuse = error } }

        func submit(_ ask: TaskAsk) async throws {
            try state.withLock { state in
                if let refuse = state.refuse { throw refuse }
                state.submitted += 1
                state.asks.removeAll { $0.kind == ask.kind }
                state.asks.append(ask)
            }
        }

        func cancel(identifier: String) async {
            state.withLock { state in state.asks.removeAll { $0.identifier == identifier } }
        }

        func pending() async -> [TaskAsk] { asks }
    }
#endif

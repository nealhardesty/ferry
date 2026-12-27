import Observation
import UIKit

/// The actions on the app's icon (SPEC §21.6): a long press on Ferry on the
/// Home Screen offers Syncs, Recents and Transfers, and each opens Ferry
/// there. They are declared in Info.plist (`UIApplicationShortcutItems`),
/// so they are offered before the app has ever run.
enum QuickAction: String, Sendable, CaseIterable {
    case syncs = "com.roadwaffle.ferry.open.syncs"
    case recents = "com.roadwaffle.ferry.open.recents"
    case transfers = "com.roadwaffle.ferry.open.transfers"

    /// The place it opens, and whether it also shows Transfers.
    var place: Place {
        switch self {
        case .syncs: .syncs
        case .recents: .recents
        case .transfers: .browse
        }
    }
}

/// Carries an action from the system to the interface, which may not exist
/// yet when the action arrives: at a cold launch the scene is connected
/// before any view is.
@MainActor
@Observable
final class QuickActionInbox {
    static let shared = QuickActionInbox()

    /// The action waiting to be done. Whoever does it sets it back to nil.
    var pending: QuickAction?

    @discardableResult
    func take(_ item: UIApplicationShortcutItem) -> Bool {
        guard let action = QuickAction(rawValue: item.type) else { return false }
        pending = action
        return true
    }
}

/// Only here to hand each scene a delegate that hears about quick actions:
/// SwiftUI's app life cycle has no call for them.
final class FerryAppDelegate: NSObject, UIApplicationDelegate {
    /// Before the app has finished launching: the background tasks'
    /// handlers and the notifications' delegate (SPEC §19.4, §21.4). A
    /// launch by the system for a background task comes through here and
    /// through nothing of SwiftUI's.
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        AppRuntime.shared.launched()
        return true
    }

    /// The system's transfer session finished something while Ferry was
    /// not running, and started it to be told (SPEC §15.5).
    func application(
        _ application: UIApplication, handleEventsForBackgroundURLSession identifier: String,
        completionHandler: @escaping @Sendable () -> Void
    ) {
        SystemTransferService.wokenForEvents(session: identifier, completion: completionHandler)
        // The session's delegate is attached when the core starts, and a
        // background launch has no scene to start it.
        Task { await AppRuntime.shared.model.start() }
    }

    func application(
        _ application: UIApplication, configurationForConnecting session: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = FerrySceneDelegate.self
        return configuration
    }
}

final class FerrySceneDelegate: NSObject, UIWindowSceneDelegate {
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        // A cold launch from the icon's menu.
        if let item = options.shortcutItem { QuickActionInbox.shared.take(item) }
    }

    func windowScene(_ windowScene: UIWindowScene, performActionFor shortcutItem: UIApplicationShortcutItem) async
        -> Bool
    {
        QuickActionInbox.shared.take(shortcutItem)
    }
}

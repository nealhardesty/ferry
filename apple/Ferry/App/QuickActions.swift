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

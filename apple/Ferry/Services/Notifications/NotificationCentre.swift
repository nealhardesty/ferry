import Foundation
import Synchronization
import UserNotifications

/// Whether Ferry may post notifications.
enum NotificationPermission: Equatable, Sendable {
    /// Never asked. Ferry asks when a sync is first given a schedule, and
    /// never at first launch (SPEC §22.3).
    case notAsked
    case allowed
    case denied
}

/// The system's notification centre, as much of it as Ferry uses.
protocol NotificationCentre: Sendable {
    func permission() async -> NotificationPermission
    /// Puts the system's question. Answers what the user said.
    func request() async -> NotificationPermission
    /// Posts, or sets for later, replacing one with the same identifier.
    func add(_ notice: LocalNotice) async
    func pendingIdentifiers() async -> [String]
    func deliveredIdentifiers() async -> [String]
    func removePending(_ identifiers: [String]) async
    func removeDelivered(_ identifiers: [String]) async
    func setBadge(_ count: Int) async
}

/// `UNUserNotificationCenter`, behind the protocol.
struct SystemNotificationCentre: NotificationCentre {
    private var centre: UNUserNotificationCenter { .current() }

    /// The categories and their buttons (SPEC §21.4). Set once at launch.
    static func registerCategories() {
        let categories = NoticeCategory.allCases.map { category -> UNNotificationCategory in
            let actions = [category.action].compactMap { action -> UNNotificationAction? in
                guard let action else { return nil }
                return UNNotificationAction(
                    identifier: action.rawValue, title: action.title,
                    options: action.opensApp ? [.foreground] : [])
            }
            return UNNotificationCategory(
                identifier: category.rawValue, actions: actions, intentIdentifiers: [], options: [])
        }
        UNUserNotificationCenter.current().setNotificationCategories(Set(categories))
    }

    func permission() async -> NotificationPermission {
        switch await centre.notificationSettings().authorizationStatus {
        case .notDetermined: .notAsked
        case .authorized, .provisional, .ephemeral: .allowed
        case .denied: .denied
        @unknown default: .denied
        }
    }

    func request() async -> NotificationPermission {
        let granted = (try? await centre.requestAuthorization(options: [.alert, .sound, .badge])) ?? false
        return granted ? .allowed : .denied
    }

    func add(_ notice: LocalNotice) async {
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        content.categoryIdentifier = notice.category.rawValue
        content.userInfo = notice.userInfo
        if let thread = notice.thread { content.threadIdentifier = thread }
        // A finished run is news, not a call: it arrives quietly.
        content.sound = notice.category == .runFinished ? nil : .default
        var trigger: UNNotificationTrigger?
        if let fireAt = notice.fireAt {
            let seconds = fireAt.timeIntervalSinceNow
            // A moment that has passed is now.
            if seconds > 1 { trigger = UNTimeIntervalNotificationTrigger(timeInterval: seconds, repeats: false) }
        }
        let request = UNNotificationRequest(identifier: notice.identifier, content: content, trigger: trigger)
        try? await centre.add(request)
    }

    func pendingIdentifiers() async -> [String] {
        await centre.pendingNotificationRequests().map(\.identifier)
    }

    func deliveredIdentifiers() async -> [String] {
        await centre.deliveredNotifications().map(\.request.identifier)
    }

    func removePending(_ identifiers: [String]) async {
        centre.removePendingNotificationRequests(withIdentifiers: identifiers)
    }

    func removeDelivered(_ identifiers: [String]) async {
        centre.removeDeliveredNotifications(withIdentifiers: identifiers)
    }

    func setBadge(_ count: Int) async {
        try? await centre.setBadgeCount(count)
    }
}

#if DEBUG
    /// A notification centre that posts nothing and remembers everything:
    /// what the unit tests read, and what `-FerryNotifications record` puts
    /// under the interface tests, where the system's question cannot be
    /// answered.
    final class RecordingNotificationCentre: NotificationCentre {
        struct State: Sendable {
            var permission: NotificationPermission
            /// What asking will be answered with.
            var answer: NotificationPermission = .allowed
            var asked = 0
            var pending: [LocalNotice] = []
            var delivered: [LocalNotice] = []
            var badge = 0
        }

        let state: Mutex<State>

        init(permission: NotificationPermission = .allowed) {
            state = Mutex(State(permission: permission))
        }

        var pending: [LocalNotice] { state.withLock { $0.pending } }
        var delivered: [LocalNotice] { state.withLock { $0.delivered } }
        var badge: Int { state.withLock { $0.badge } }
        var timesAsked: Int { state.withLock { $0.asked } }

        func permission() async -> NotificationPermission { state.withLock { $0.permission } }

        func request() async -> NotificationPermission {
            state.withLock { state in
                state.asked += 1
                if state.permission == .notAsked { state.permission = state.answer }
                return state.permission
            }
        }

        func add(_ notice: LocalNotice) async {
            state.withLock { state in
                guard state.permission == .allowed else { return }
                state.pending.removeAll { $0.identifier == notice.identifier }
                state.delivered.removeAll { $0.identifier == notice.identifier }
                if notice.fireAt.map({ $0 > Date() }) ?? false {
                    state.pending.append(notice)
                } else {
                    state.delivered.append(notice)
                }
            }
        }

        func pendingIdentifiers() async -> [String] { pending.map(\.identifier) }
        func deliveredIdentifiers() async -> [String] { delivered.map(\.identifier) }

        func removePending(_ identifiers: [String]) async {
            state.withLock { state in state.pending.removeAll { identifiers.contains($0.identifier) } }
        }

        func removeDelivered(_ identifiers: [String]) async {
            state.withLock { state in state.delivered.removeAll { identifiers.contains($0.identifier) } }
        }

        func setBadge(_ count: Int) async { state.withLock { $0.badge = count } }
    }
#endif

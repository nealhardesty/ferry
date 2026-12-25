import FerryCore
import Observation
import SwiftUI

/// The app lock (SPEC §14.3): off by default; when on, Ferry asks for Face
/// ID, Touch ID or the device passcode after a set time away.
///
/// It guards the interface and is not a second layer of encryption. When it
/// applies, the core is told, which locks every vault at once (SPEC §10.5),
/// and the app's picture in the app switcher is blanked.
@MainActor
@Observable
final class AppLockModel {
    /// What the lock screen says went wrong, when something did.
    enum Problem: Equatable, Sendable {
        /// Face ID or the passcode was refused.
        case refused
        /// The device has no passcode, so there is nothing to ask for.
        case noPasscode
    }

    private let core: any SetupCore
    private let settings: SettingsStore
    private let authenticator: any DeviceAuthenticator
    private let now: @MainActor () -> Date

    /// Whether the lock screen is up.
    private(set) var isLocked = false
    /// Whether the app's content is hidden because it is not in front: what
    /// the app switcher shows instead of the user's files.
    private(set) var isShielded = false
    /// Whether the system's prompt is up.
    private(set) var isAuthenticating = false
    private(set) var problem: Problem?

    private var leftAt: Date?

    init(
        core: any SetupCore, settings: SettingsStore, authenticator: any DeviceAuthenticator,
        now: @escaping @MainActor () -> Date = { Date() }
    ) {
        self.core = core
        self.settings = settings
        self.authenticator = authenticator
        self.now = now
    }

    /// Whether the setting is on.
    var isEnabled: Bool { settings.value(.appLock) }
    /// Seconds away before the lock applies. Zero: immediately.
    var delay: Int { settings.value(.appLockAfterSecs) }
    var biometry: BiometryKind { authenticator.biometry() }

    /// At launch: a locked app starts locked.
    func start() async {
        if isEnabled { await lock() }
    }

    /// Follows the scene as it leaves and returns.
    func scenePhaseChanged(to phase: ScenePhase) async {
        switch phase {
        case .inactive:
            // The app switcher takes its picture now.
            isShielded = isEnabled
        case .background:
            isShielded = isEnabled
            if leftAt == nil { leftAt = now() }
            // With no delay the vaults are locked as the app leaves, not
            // when it comes back: nothing stays open behind a locked door.
            if isEnabled, delay == 0 { await lock() }
        case .active:
            isShielded = false
            if let leftAt, isEnabled, !isLocked, now().timeIntervalSince(leftAt) >= TimeInterval(delay) {
                await lock()
            }
            leftAt = nil
            if isLocked { await unlock() }
        @unknown default:
            break
        }
    }

    /// Applies the lock now.
    func lock() async {
        guard !isLocked else { return }
        isLocked = true
        problem = nil
        try? await core.reportAppLock(locked: true)
    }

    /// Asks the device to confirm its owner, and lifts the lock if it does.
    func unlock() async {
        guard isLocked, !isAuthenticating else { return }
        isAuthenticating = true
        defer { isAuthenticating = false }
        switch await authenticator.authenticate(reason: String(localized: "Unlock Ferry")) {
        case .success:
            isLocked = false
            problem = nil
            try? await core.reportAppLock(locked: false)
        case .cancelled:
            break
        case .unavailable:
            // The passcode was removed after the lock was switched on. There
            // is nothing left to ask for, so the lock cannot hold.
            problem = .noPasscode
        case .failed:
            problem = .refused
        }
    }

    /// The device has no passcode any more: lets the user back in, and
    /// switches the lock off, since it can no longer protect anything.
    func giveUpWithoutPasscode() async {
        guard problem == .noPasscode else { return }
        await settings.set(.appLock, to: false)
        isLocked = false
        problem = nil
        try? await core.reportAppLock(locked: false)
    }

    /// Switches the app lock on or off from Settings. Either way the device
    /// confirms its owner first, so the lock cannot be set by someone who
    /// could not open it, or cleared by someone passing by.
    @discardableResult
    func setEnabled(_ enabled: Bool) async -> AuthenticationResult {
        let reason =
            enabled
            ? String(localized: "Confirm it is you to switch on the app lock")
            : String(localized: "Confirm it is you to switch off the app lock")
        let result = await authenticator.authenticate(reason: reason)
        if result == .success {
            await settings.set(.appLock, to: enabled)
        }
        return result
    }

    /// The core said the lock changed: another window of the app did it.
    func coreReported(locked: Bool) {
        if locked, isEnabled { isLocked = true }
        if !locked { isLocked = false }
    }
}

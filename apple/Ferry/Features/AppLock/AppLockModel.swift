import FerryCore
import Observation
import SwiftUI

/// The app lock (SPEC §14.3): off by default; when on, Ferry asks for Face
/// ID or Touch ID after a set time away, with the device passcode or a PIN
/// of Ferry's own behind them.
///
/// It guards the interface and is not a second layer of encryption. When it
/// applies, the core is told, which locks every vault at once (SPEC §10.5),
/// and the app's picture in the app switcher is blanked.
///
/// The model is a state machine with four inputs: the scene coming and
/// going, the device's answer, a PIN typed, and a change made in Settings.
/// `AppLockTests` drives each with a clock of its own.
@MainActor
@Observable
final class AppLockModel {
    /// What stands behind Face ID and Touch ID.
    enum Fallback: String, Sendable {
        /// The device passcode (D-16).
        case passcode
        /// A PIN of Ferry's own, so that someone who knows the phone's
        /// passcode still cannot open Ferry.
        case pin
    }

    /// What the lock screen says went wrong, when something did.
    enum Problem: Equatable, Sendable {
        /// Face ID or the passcode was refused.
        case refused
        /// The device has no passcode, so there is nothing to ask for.
        case noPasscode
        /// The PIN was wrong. `triesLeft` before a wait, while it is worth
        /// saying.
        case wrongPin(triesLeft: Int?)
        /// The settings say a PIN is in force and this device holds none:
        /// Ferry's data came here in a backup, and the PIN's record never
        /// leaves the device it was made on. The device passcode stands in.
        case pinMissing
    }

    /// A change to the lock that the PIN has to confirm.
    enum GuardedChange: Equatable, Sendable {
        case switchOff
        case usePasscode
        case newPin(String)
    }

    private let core: any SetupCore
    private let settings: SettingsStore
    private let authenticator: any DeviceAuthenticator
    private let verifier: any PinVerifier
    private let now: @MainActor () -> Date

    /// Whether the lock screen is up.
    private(set) var isLocked = false
    /// Whether the app's content is hidden because it is not in front: what
    /// the app switcher shows instead of the user's files.
    private(set) var isShielded = false
    /// Whether the system's prompt is up, or a PIN is being checked.
    private(set) var isAuthenticating = false
    /// Whether the lock has been decided since launch. Until it has, the
    /// app's content is covered: a locked app never shows a frame of it.
    private(set) var hasStarted = false
    private(set) var problem: Problem?
    /// When the PIN may be tried again, while it may not.
    private(set) var pinWaitEnds: Date?

    private var leftAt: Date?

    init(
        core: any SetupCore, settings: SettingsStore, authenticator: any DeviceAuthenticator,
        verifier: any PinVerifier, now: @escaping @MainActor () -> Date = { Date() }
    ) {
        self.core = core
        self.settings = settings
        self.authenticator = authenticator
        self.verifier = verifier
        self.now = now
    }

    /// Whether the setting is on.
    var isEnabled: Bool { settings.value(.appLock) }
    /// Seconds away before the lock applies. Zero: immediately.
    var delay: Int { settings.value(.appLockAfterSecs) }
    var biometry: BiometryKind { authenticator.biometry() }

    /// What stands behind biometrics now.
    var fallback: Fallback {
        settings.value(.appLockFallback) == Fallback.pin.rawValue && verifier.hasPin() ? .pin : .passcode
    }

    /// Whether the lock screen shows Ferry's own keypad.
    var asksForPin: Bool { isLocked && fallback == .pin }

    /// Whether Face ID or Touch ID can open Ferry now. With a PIN they
    /// cannot once a face or finger has been enrolled since the PIN was last
    /// entered: enrolling one takes only the phone's passcode, which is
    /// exactly what the PIN is there to outrank.
    var offersBiometrics: Bool {
        guard biometry.hasBiometrics else { return false }
        return fallback == .passcode || verifier.biometryState() == authenticator.biometryState()
    }

    /// At launch: a locked app starts locked.
    func start() async {
        defer { hasStarted = true }
        guard settings.loaded else { return }
        if settings.value(.appLockFallback) == Fallback.pin.rawValue, !verifier.hasPin() {
            await settings.set(.appLockFallback, to: Fallback.passcode.rawValue)
            if isEnabled { problem = .pinMissing }
        } else if !isEnabled || settings.value(.appLockFallback) != Fallback.pin.rawValue {
            // A record with no setting behind it: Ferry was deleted and
            // installed again, and the Keychain outlived it.
            if verifier.hasPin() { verifier.clearPin() }
        }
        if isEnabled {
            let kept = problem
            await lock()
            problem = kept
        }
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
            refreshWait()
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
        refreshWait()
        try? await core.reportAppLock(locked: true)
    }

    /// Asks the device to confirm its owner, and lifts the lock if it does.
    /// With a PIN this asks for a face or a finger only; the keypad is
    /// already on screen for everything else.
    func unlock() async {
        guard isLocked, !isAuthenticating else { return }
        switch fallback {
        case .passcode:
            isAuthenticating = true
            defer { isAuthenticating = false }
            switch await authenticator.authenticate(reason: String(localized: "Unlock Ferry")) {
            case .success:
                await lift()
            case .cancelled:
                break
            case .unavailable:
                // The passcode was removed after the lock was switched on.
                // There is nothing left to ask for, so the lock cannot hold.
                problem = .noPasscode
            case .failed:
                problem = .refused
            }
        case .pin:
            guard offersBiometrics else { return }
            isAuthenticating = true
            defer { isAuthenticating = false }
            let result = await authenticator.authenticateWithBiometrics(
                reason: String(localized: "Unlock Ferry"), fallbackTitle: String(localized: "Enter Ferry PIN"))
            switch result {
            case .success:
                verifier.forgetFailures()
                await lift()
            case .failed:
                problem = .refused
            case .cancelled, .fallback, .unavailable:
                break
            }
        }
    }

    /// Tries a PIN typed on the lock screen.
    @discardableResult
    func submit(pin: String) async -> PinOutcome {
        guard isLocked, fallback == .pin, !isAuthenticating else { return .noPin }
        isAuthenticating = true
        defer { isAuthenticating = false }
        let outcome = await check(pin)
        if outcome == .accepted { await lift() }
        return outcome
    }

    /// The device has no passcode any more: lets the user back in, and
    /// switches the lock off, since it can no longer protect anything.
    func giveUpWithoutPasscode() async {
        guard problem == .noPasscode else { return }
        await settings.set(.appLock, to: false)
        await lift()
    }

    // MARK: Changes from Settings

    /// Switches the app lock on or off from Settings while the device
    /// passcode is the fallback. Either way the device confirms its owner
    /// first, so the lock cannot be set by someone who could not open it, or
    /// cleared by someone passing by. With a PIN in force this refuses:
    /// `apply(_:confirmedBy:)` is the only way to change anything then.
    @discardableResult
    func setEnabled(_ enabled: Bool) async -> AuthenticationResult {
        guard fallback == .passcode else { return .failed }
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

    /// Sets a first PIN, in place of the device passcode. The device
    /// confirms its owner first. The lock must be on.
    func adoptPin(_ pin: String) async -> AuthenticationResult {
        guard isEnabled, fallback == .passcode, PinRules.isAcceptable(pin) else { return .failed }
        let result = await authenticator.authenticate(
            reason: String(localized: "Confirm it is you to set a PIN for Ferry"))
        guard result == .success else { return result }
        guard await verifier.setPin(pin, biometryState: authenticator.biometryState()) else { return .failed }
        guard await settings.set(.appLockFallback, to: Fallback.pin.rawValue) else {
            verifier.clearPin()
            return .failed
        }
        return .success
    }

    /// Makes a change that the PIN guards: switching the lock off, going
    /// back to the device passcode, or a new PIN. Only the PIN confirms it;
    /// a face, a finger or the phone's passcode never does. A wrong PIN
    /// here counts as one on the lock screen does.
    func apply(_ change: GuardedChange, confirmedBy pin: String) async -> PinOutcome {
        guard fallback == .pin else { return .noPin }
        if case .newPin(let new) = change, !PinRules.isAcceptable(new) { return .noPin }
        let outcome = await check(pin)
        guard outcome == .accepted else { return outcome }
        switch change {
        case .switchOff:
            // Nothing is left behind for a later owner of the setting to
            // be surprised by: off means no PIN either.
            await settings.set(.appLock, to: false)
            await settings.set(.appLockFallback, to: Fallback.passcode.rawValue)
            verifier.clearPin()
        case .usePasscode:
            await settings.set(.appLockFallback, to: Fallback.passcode.rawValue)
            verifier.clearPin()
        case .newPin(let new):
            guard await verifier.setPin(new, biometryState: authenticator.biometryState()) else { return .noPin }
        }
        problem = nil
        return .accepted
    }

    /// The core said the lock changed: another window of the app did it.
    func coreReported(locked: Bool) {
        if locked, isEnabled { isLocked = true }
        if !locked { isLocked = false }
    }

    /// Reads again whether the PIN is waiting. The lock screen calls this
    /// when its countdown runs out.
    func refreshWait() {
        pinWaitEnds = verifier.waitEnds(now: now())
    }

    // MARK: Inside

    private func check(_ pin: String) async -> PinOutcome {
        let outcome = await verifier.verify(pin, now: now())
        switch outcome {
        case .accepted:
            // The owner is here: the faces and fingers enrolled now are theirs.
            verifier.noteBiometryState(authenticator.biometryState())
            pinWaitEnds = nil
            problem = nil
        case .wrong(let triesLeft):
            problem = .wrongPin(triesLeft: triesLeft)
            pinWaitEnds = nil
        case .waiting(let until):
            problem = nil
            pinWaitEnds = until
        case .noPin:
            break
        }
        return outcome
    }

    private func lift() async {
        isLocked = false
        problem = nil
        pinWaitEnds = nil
        try? await core.reportAppLock(locked: false)
    }
}

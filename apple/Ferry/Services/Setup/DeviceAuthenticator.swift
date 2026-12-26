import Foundation
import LocalAuthentication

/// What the device can use to prove the user is present.
enum BiometryKind: Sendable, Equatable {
    case faceID
    case touchID
    case opticID
    /// No biometrics enrolled, but the device has a passcode.
    case passcodeOnly
    /// No passcode at all: nothing to ask for.
    case none

    var hasBiometrics: Bool {
        switch self {
        case .faceID, .touchID, .opticID: true
        case .passcodeOnly, .none: false
        }
    }

    /// The system's name for it, for a button or a switch.
    var name: LocalizedStringResource {
        switch self {
        case .faceID: "Face ID"
        case .touchID: "Touch ID"
        case .opticID: "Optic ID"
        case .passcodeOnly, .none: "Passcode"
        }
    }

    var symbol: String {
        switch self {
        case .faceID: "faceid"
        case .touchID: "touchid"
        case .opticID: "opticid"
        case .passcodeOnly, .none: "lock.fill"
        }
    }
}

/// How asking went.
enum AuthenticationResult: Sendable, Equatable {
    case success
    /// The user dismissed the prompt. Nothing is said about it.
    case cancelled
    /// The device has no passcode, so there is nothing to ask for.
    case unavailable
    /// Refused, or failed too often.
    case failed
}

/// How asking for a face or a finger alone went, with no passcode behind it.
enum BiometricResult: Sendable, Equatable {
    case success
    /// The user dismissed the prompt.
    case cancelled
    /// The user chose the other way in: Ferry's own PIN.
    case fallback
    /// No biometrics to ask for: none enrolled, or the system has locked
    /// them after too many failures.
    case unavailable
    case failed
}

/// Asks the device to confirm its owner is present (SPEC §14.3): Face ID or
/// Touch ID, with the device passcode as the fallback (D-16).
protocol DeviceAuthenticator: Sendable {
    func biometry() -> BiometryKind
    func authenticate(reason: String) async -> AuthenticationResult
    /// Face ID or Touch ID only: the device passcode is never offered.
    /// `fallbackTitle` names the other way in on the system's prompt.
    func authenticateWithBiometrics(reason: String, fallbackTitle: String) async -> BiometricResult
    /// Changes whenever a face or a finger is enrolled or removed. `nil`
    /// when the device has no biometrics.
    func biometryState() -> Data?
}

/// The real one, on the LocalAuthentication framework.
struct SystemAuthenticator: DeviceAuthenticator {
    func biometry() -> BiometryKind {
        let context = LAContext()
        var error: NSError?
        if context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) {
            switch context.biometryType {
            case .faceID: return .faceID
            case .touchID: return .touchID
            case .opticID: return .opticID
            default: return .passcodeOnly
            }
        }
        return context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) ? .passcodeOnly : .none
    }

    func authenticate(reason: String) async -> AuthenticationResult {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            return .unavailable
        }
        do {
            let passed = try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            return passed ? .success : .failed
        } catch let error as LAError {
            switch error.code {
            case .userCancel, .appCancel, .systemCancel: return .cancelled
            case .passcodeNotSet: return .unavailable
            default: return .failed
            }
        } catch {
            return .failed
        }
    }

    func authenticateWithBiometrics(reason: String, fallbackTitle: String) async -> BiometricResult {
        let context = LAContext()
        context.localizedFallbackTitle = fallbackTitle
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {
            return .unavailable
        }
        do {
            let passed = try await context.evaluatePolicy(
                .deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)
            return passed ? .success : .failed
        } catch let error as LAError {
            switch error.code {
            case .userCancel, .appCancel, .systemCancel: return .cancelled
            case .userFallback: return .fallback
            case .biometryNotAvailable, .biometryNotEnrolled, .biometryLockout, .passcodeNotSet: return .unavailable
            default: return .failed
            }
        } catch {
            return .failed
        }
    }

    func biometryState() -> Data? {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else { return nil }
        return context.domainState.biometry.stateHash
    }
}

#if DEBUG
    /// A stand-in for previews and tests: answers what it was told to.
    final class PreviewAuthenticator: DeviceAuthenticator {
        let kind: BiometryKind
        let result: AuthenticationResult
        let biometric: BiometricResult
        let state: Data?

        init(
            kind: BiometryKind = .faceID, result: AuthenticationResult = .success,
            biometric: BiometricResult? = nil, state: Data? = Data([1])
        ) {
            self.kind = kind
            self.result = result
            self.biometric =
                biometric
                ?? {
                    switch result {
                    case .success: .success
                    case .cancelled: .cancelled
                    case .unavailable: .unavailable
                    case .failed: .failed
                    }
                }()
            self.state = kind.hasBiometrics ? state : nil
        }

        func biometry() -> BiometryKind { kind }
        func authenticate(reason: String) async -> AuthenticationResult { result }
        func authenticateWithBiometrics(reason: String, fallbackTitle: String) async -> BiometricResult {
            kind.hasBiometrics ? biometric : .unavailable
        }
        func biometryState() -> Data? { state }

        /// `-FerryBiometrics none|refuse|pin`: a device with a passcode and
        /// no Face ID, one whose owner is not there, or one whose owner
        /// chooses the PIN on the system's prompt. Otherwise Face ID that
        /// always passes.
        static func fromLaunch() -> PreviewAuthenticator {
            switch LaunchArguments.string("FerryBiometrics") {
            case "none": PreviewAuthenticator(kind: .passcodeOnly)
            case "refuse": PreviewAuthenticator(result: .failed)
            case "pin": PreviewAuthenticator(biometric: .fallback)
            default: PreviewAuthenticator()
            }
        }
    }
#endif

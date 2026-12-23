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

/// Asks the device to confirm its owner is present (SPEC §14.3): Face ID or
/// Touch ID, with the device passcode as the fallback (D-16).
protocol DeviceAuthenticator: Sendable {
    func biometry() -> BiometryKind
    func authenticate(reason: String) async -> AuthenticationResult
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
}

#if DEBUG
    /// A stand-in for previews and tests: answers what it was told to.
    final class PreviewAuthenticator: DeviceAuthenticator {
        let kind: BiometryKind
        let result: AuthenticationResult

        init(kind: BiometryKind = .faceID, result: AuthenticationResult = .success) {
            self.kind = kind
            self.result = result
        }

        func biometry() -> BiometryKind { kind }
        func authenticate(reason: String) async -> AuthenticationResult { result }
    }
#endif

import FerryCore
import Foundation
import LocalAuthentication
import Security

/// The core's secrets, kept in the Keychain (ARCHITECTURE §9.3, SPEC §14.2).
///
/// The core calls this from its own threads whenever it needs a password or
/// a token; nothing secret is stored anywhere else, and nothing is logged.
/// Items are readable after the first unlock following a restart, so a
/// scheduled sync on a locked phone can sign in (SPEC §19.5), and they stay
/// on this device: they are not synced by iCloud Keychain and not restored
/// to another phone.
///
/// A vault's kept password (`vault.<id>.password`) is different: it is the
/// convenience behind "Unlock with Face ID" (SPEC §10.5), so its item can
/// only be read after the device's owner has been recognised, by biometry
/// or the device passcode. The system asks; Ferry never sees how.
final class KeychainSecretStore: SecretStore {
    private let service: String

    init(service: String = "com.roadwaffle.ferry.secrets") {
        self.service = service
    }

    func get(name: String) async throws -> String? {
        var query = base(name)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        if Self.isGuarded(name) {
            let context = LAContext()
            context.localizedReason = String(localized: "Unlock your vault")
            query[kSecUseAuthenticationContext as String] = context
        }
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        switch status {
        case errSecSuccess:
            guard let data = item as? Data else { return nil }
            return String(data: data, encoding: .utf8)
        case errSecItemNotFound:
            return nil
        default:
            throw Self.error(status, doing: "get")
        }
    }

    func set(name: String, value: String) async throws {
        let data = Data(value.utf8)
        if Self.isGuarded(name) {
            try setGuarded(name: name, data: data)
            return
        }
        let update = [kSecValueData as String: data]
        var status = SecItemUpdate(base(name) as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var item = base(name)
            item[kSecValueData as String] = data
            item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(item as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Self.error(status, doing: "set") }
    }

    /// Stores an item that only the device's owner can read back. It is
    /// replaced, not updated: updating a guarded item would itself ask for
    /// Face ID. A device with no passcode cannot hold one, and says so.
    private func setGuarded(name: String, data: Data) throws {
        guard
            let access = SecAccessControlCreateWithFlags(
                nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .userPresence, nil)
        else { throw Self.error(errSecParam, doing: "set") }
        SecItemDelete(base(name) as CFDictionary)
        var item = base(name)
        item[kSecValueData as String] = data
        item[kSecAttrAccessControl as String] = access
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else { throw Self.error(status, doing: "set") }
    }

    /// Whether a secret is one only the device's owner may read: a vault's
    /// kept password.
    static func isGuarded(_ name: String) -> Bool {
        name.hasPrefix("vault.") && name.hasSuffix(".password")
    }

    func delete(name: String) async throws {
        let status = SecItemDelete(base(name) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw Self.error(status, doing: "delete")
        }
    }

    private func base(_ name: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: name,
        ]
    }

    /// A Keychain status as the core's typed error. The message is the
    /// system's description of the status, never the secret.
    private static func error(_ status: OSStatus, doing action: String) -> FerryError {
        let message = SecCopyErrorMessageString(status, nil) as String?
        let detail = ErrorDetail(
            code: "app.keychain.\(action).\(status)",
            retryable: status == errSecInteractionNotAllowed,
            path: nil,
            message: message
        )
        switch status {
        case errSecUserCanceled:
            // The owner dismissed Face ID: not a failure (ARCHITECTURE §5.1).
            return .Cancelled(detail: detail)
        case errSecInteractionNotAllowed:
            // The device has not been unlocked since it restarted.
            return .Locked(detail: detail)
        case errSecMissingEntitlement, errSecAuthFailed:
            return .Permission(detail: detail)
        default:
            return .Internal(detail: detail)
        }
    }
}

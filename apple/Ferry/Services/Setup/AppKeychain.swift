import Foundation
import Security

/// The app's own few Keychain items, apart from the secrets the core names
/// (`KeychainSecretStore`). Today that is one: the Google client ID the user
/// supplies (D-10; SPEC §8.5: "The client ID lives in the Keychain").
///
/// A client ID is not a password, but it is the user's own and must never
/// reach the repository or a log (SPEC §25).
protocol ClientIDStore: Sendable {
    func googleClientID() -> String?
    func setGoogleClientID(_ value: String?)
}

struct KeychainClientIDStore: ClientIDStore {
    private let service = "com.roadwaffle.ferry.app"
    private let account = "google.client-id"

    func googleClientID() -> String? {
        var query = base()
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess, let data = item as? Data else {
            return nil
        }
        return String(data: data, encoding: .utf8)
    }

    func setGoogleClientID(_ value: String?) {
        SecItemDelete(base() as CFDictionary)
        guard let value, !value.isEmpty else { return }
        var item = base()
        item[kSecValueData as String] = Data(value.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(item as CFDictionary, nil)
    }

    private func base() -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }
}

#if DEBUG
    /// A stand-in for previews and tests.
    final class PreviewClientIDStore: ClientIDStore, @unchecked Sendable {
        private let lock = NSLock()
        private var value: String?

        func googleClientID() -> String? {
            lock.lock()
            defer { lock.unlock() }
            return value
        }

        func setGoogleClientID(_ value: String?) {
            lock.lock()
            defer { lock.unlock() }
            self.value = (value ?? "").isEmpty ? nil : value
        }
    }
#endif

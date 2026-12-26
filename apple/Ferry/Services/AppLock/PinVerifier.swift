import Foundation
import Security

/// The rules of the Ferry PIN (SPEC §14.3) that are only arithmetic.
enum PinRules {
    static let minimumDigits = 6
    /// Long enough for anyone, short enough for the dots to fit a small
    /// phone at the largest text size.
    static let maximumDigits = 12
    /// Wrong tries allowed before the first wait.
    static let freeTries = 5
    static let firstWait: TimeInterval = 60
    static let longestWait: TimeInterval = 3600

    /// Whether text can be a PIN: digits only, six or more.
    static func isAcceptable(_ pin: String) -> Bool {
        (minimumDigits...maximumDigits).contains(pin.count) && pin.allSatisfy { $0.isASCII && $0.isNumber }
    }

    /// How long Ferry waits after this many wrong tries in a row: nothing
    /// for the first four, a minute after the fifth, and double that with
    /// each further try, up to an hour.
    static func wait(afterFailures failures: Int) -> TimeInterval {
        guard failures >= freeTries else { return 0 }
        let doublings = min(failures - freeTries, 10)
        return min(longestWait, firstWait * TimeInterval(1 << doublings))
    }
}

/// Wrong tries in a row and when the last one was: what decides whether the
/// PIN may be tried now. A value, so that the rule can be tested with no
/// clock and no Keychain.
struct PinAttempts: Equatable, Sendable, Codable {
    var failures = 0
    /// Seconds since 1970 of the last wrong try.
    var lastFailure: TimeInterval?

    /// When the PIN may be tried again. `nil`: now.
    func waitEnds(now: Date) -> Date? {
        let wait = PinRules.wait(afterFailures: failures)
        guard wait > 0, let lastFailure else { return nil }
        let end = Date(timeIntervalSince1970: lastFailure + wait)
        return end > now ? end : nil
    }

    /// Tries left before the next wrong one brings a wait. `nil` once every
    /// wrong try brings one.
    var triesBeforeWait: Int? {
        failures < PinRules.freeTries ? PinRules.freeTries - failures : nil
    }

    mutating func recordFailure(now: Date) {
        failures += 1
        lastFailure = now.timeIntervalSince1970
    }

    /// The clock was set back to before the last wrong try: the wait starts
    /// again from now, so that turning the clock back never shortens it
    /// and never leaves the user waiting for a day that is years away.
    mutating func heal(now: Date) {
        if let lastFailure, now.timeIntervalSince1970 < lastFailure {
            self.lastFailure = now.timeIntervalSince1970
        }
    }
}

/// The salted hash of the PIN, as it is kept: never the PIN (SPEC §14.3).
///
/// The form is written down in SPEC §14.3 so that the core can take over
/// checking it: version, scrypt's three numbers, the salt and the hash.
struct PinRecord: Equatable, Sendable, Codable {
    var version = 1
    var cost: Scrypt.Cost
    var salt: Data
    var hash: Data
    /// What the device said of its enrolled faces and fingers when the PIN
    /// was last entered. When it differs, someone has enrolled a new one,
    /// and biometrics do not open Ferry until the PIN has been entered.
    var biometryState: Data?

    static let hashBytes = 32
    static let saltBytes = 16

    static func make(pin: String, cost: Scrypt.Cost, biometryState: Data?) -> PinRecord? {
        var salt = Data(count: saltBytes)
        let made = salt.withUnsafeMutableBytes { raw -> Int32 in
            guard let base = raw.baseAddress else { return errSecParam }
            return SecRandomCopyBytes(kSecRandomDefault, saltBytes, base)
        }
        guard made == errSecSuccess,
            let hash = Scrypt.derive(password: Data(pin.utf8), salt: salt, cost: cost, length: hashBytes)
        else { return nil }
        return PinRecord(cost: cost, salt: salt, hash: hash, biometryState: biometryState)
    }

    /// Whether `pin` is the one the record was made from. The comparison
    /// takes the same time whatever differs.
    func matches(_ pin: String) -> Bool {
        guard let candidate = Scrypt.derive(password: Data(pin.utf8), salt: salt, cost: cost, length: hash.count),
            candidate.count == hash.count
        else { return false }
        var difference: UInt8 = 0
        for (a, b) in zip(candidate, hash) { difference |= a ^ b }
        return difference == 0
    }
}

/// How a try at the PIN went.
enum PinOutcome: Equatable, Sendable {
    case accepted
    /// Wrong. `triesLeft`: how many more before a wait, while that is still
    /// a number worth saying.
    case wrong(triesLeft: Int?)
    /// Not looked at: too many wrong tries, and the wait is not over.
    case waiting(until: Date)
    /// There is no PIN to check against.
    case noPin
}

/// Where the Ferry PIN's hash and the count of wrong tries are kept, and the
/// one place a PIN is checked.
///
/// **This is the seam for the core.** SPEC §14.3 gives the check to the
/// core; the core has no call for it yet, so `KeychainPinVerifier` does it
/// here, to the same rules. When the core exports the call, a `CorePinVerifier`
/// that forwards these five methods replaces it in `SetupServices.live()`,
/// and nothing else changes.
protocol PinVerifier: Sendable {
    /// Whether a PIN is set.
    func hasPin() -> Bool
    /// Sets the PIN, replacing any there was, and forgets every wrong try.
    /// `false`: it is not a PIN by the rules, or it could not be kept.
    func setPin(_ pin: String, biometryState: Data?) async -> Bool
    /// Removes the PIN and the count of wrong tries.
    func clearPin()
    /// Checks a PIN, counting the try.
    func verify(_ pin: String, now: Date) async -> PinOutcome
    /// When the PIN may next be tried. `nil`: now.
    func waitEnds(now: Date) -> Date?
    /// What the device said of its biometrics when the PIN was last entered.
    func biometryState() -> Data?
    /// The PIN was just accepted: remember the device's biometrics as they
    /// are now.
    func noteBiometryState(_ state: Data?)
    /// The owner came in by Face ID or Touch ID: the wrong tries are
    /// forgotten, as after a right PIN.
    func forgetFailures()
}

/// A place for two small blobs. The Keychain in the app; memory in tests.
protocol PinVault: Sendable {
    func read(_ account: String) -> Data?
    func write(_ data: Data?, to account: String)
}

/// The verifier, over any `PinVault`.
final class StoredPinVerifier: PinVerifier, @unchecked Sendable {
    static let recordAccount = "app-lock.pin"
    static let attemptsAccount = "app-lock.pin-attempts"

    private let vault: any PinVault
    private let cost: Scrypt.Cost
    private let lock = NSLock()
    /// The end of the wait on a clock the user cannot set, for a wrong try
    /// made by this process. Changing the phone's date while Ferry is open
    /// does not end a wait early.
    private var steadyWaitEnds: TimeInterval?
    /// Seconds on a clock that only goes forward.
    private let steady: @Sendable () -> TimeInterval

    private static let origin = ContinuousClock.now

    init(
        vault: any PinVault, cost: Scrypt.Cost = .pin,
        steady: @escaping @Sendable () -> TimeInterval = {
            let passed = StoredPinVerifier.origin.duration(to: .now).components
            return TimeInterval(passed.seconds) + TimeInterval(passed.attoseconds) / 1e18
        }
    ) {
        self.vault = vault
        self.cost = cost
        self.steady = steady
    }

    func hasPin() -> Bool { record() != nil }

    func setPin(_ pin: String, biometryState: Data?) async -> Bool {
        guard PinRules.isAcceptable(pin) else { return false }
        let cost = cost
        // Off the main thread: the hash is made to be slow.
        let made = await Task.detached(priority: .userInitiated) {
            PinRecord.make(pin: pin, cost: cost, biometryState: biometryState)
        }.value
        guard let made, let data = try? JSONEncoder().encode(made) else { return false }
        lock.withLock {
            vault.write(data, to: Self.recordAccount)
            vault.write(nil, to: Self.attemptsAccount)
            steadyWaitEnds = nil
        }
        return record() == made
    }

    func clearPin() {
        lock.withLock {
            vault.write(nil, to: Self.recordAccount)
            vault.write(nil, to: Self.attemptsAccount)
            steadyWaitEnds = nil
        }
    }

    func verify(_ pin: String, now: Date) async -> PinOutcome {
        guard let record = record() else { return .noPin }
        if let end = waitEnds(now: now) { return .waiting(until: end) }
        // A wrong try is counted before the answer is known, so that ending
        // the app while it works cannot make a try free.
        let attempts = lock.withLock { () -> PinAttempts in
            var attempts = self.attempts()
            attempts.heal(now: now)
            attempts.recordFailure(now: now)
            self.store(attempts)
            return attempts
        }
        let right = await Task.detached(priority: .userInitiated) { record.matches(pin) }.value
        if right {
            forgetFailures()
            return .accepted
        }
        let wait = PinRules.wait(afterFailures: attempts.failures)
        if wait > 0 {
            lock.withLock { steadyWaitEnds = steady() + wait }
            return .waiting(until: now.addingTimeInterval(wait))
        }
        return .wrong(triesLeft: attempts.triesBeforeWait)
    }

    func waitEnds(now: Date) -> Date? {
        lock.withLock {
            var attempts = self.attempts()
            let before = attempts
            attempts.heal(now: now)
            if attempts != before { store(attempts) }
            let byDate = attempts.waitEnds(now: now)
            if let ends = steadyWaitEnds {
                let left = ends - steady()
                if left > 0 {
                    let bySteady = now.addingTimeInterval(left)
                    return max(byDate ?? bySteady, bySteady)
                }
                steadyWaitEnds = nil
            }
            return byDate
        }
    }

    func biometryState() -> Data? { record()?.biometryState }

    func noteBiometryState(_ state: Data?) {
        lock.withLock {
            guard var record = recordUnlocked(), record.biometryState != state else { return }
            record.biometryState = state
            if let data = try? JSONEncoder().encode(record) { vault.write(data, to: Self.recordAccount) }
        }
    }

    func forgetFailures() {
        lock.withLock {
            vault.write(nil, to: Self.attemptsAccount)
            steadyWaitEnds = nil
        }
    }

    private func record() -> PinRecord? { lock.withLock { recordUnlocked() } }

    private func recordUnlocked() -> PinRecord? {
        guard let data = vault.read(Self.recordAccount),
            let record = try? JSONDecoder().decode(PinRecord.self, from: data),
            record.version == 1, record.cost.isValid, !record.salt.isEmpty, !record.hash.isEmpty
        else { return nil }
        return record
    }

    private func attempts() -> PinAttempts {
        guard let data = vault.read(Self.attemptsAccount),
            let attempts = try? JSONDecoder().decode(PinAttempts.self, from: data)
        else { return PinAttempts() }
        return attempts
    }

    private func store(_ attempts: PinAttempts) {
        vault.write(try? JSONEncoder().encode(attempts), to: Self.attemptsAccount)
    }
}

/// The Keychain, this device only (SPEC §14.2): the record is not synced by
/// iCloud Keychain and does not travel in a backup to another phone.
struct KeychainPinVault: PinVault {
    private let service = "com.roadwaffle.ferry.app"

    func read(_ account: String) -> Data? {
        var query = base(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess else { return nil }
        return item as? Data
    }

    func write(_ data: Data?, to account: String) {
        SecItemDelete(base(account) as CFDictionary)
        guard let data else { return }
        var item = base(account)
        item[kSecValueData as String] = data
        // The lock screen is only ever shown with the phone unlocked.
        item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        SecItemAdd(item as CFDictionary, nil)
    }

    private func base(_ account: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }
}

extension StoredPinVerifier {
    /// The real one.
    static func keychain() -> StoredPinVerifier { StoredPinVerifier(vault: KeychainPinVault()) }
}

#if DEBUG
    /// Memory, for previews and tests.
    final class MemoryPinVault: PinVault, @unchecked Sendable {
        private let lock = NSLock()
        private var items: [String: Data] = [:]

        func read(_ account: String) -> Data? { lock.withLock { items[account] } }
        func write(_ data: Data?, to account: String) { lock.withLock { items[account] = data } }
    }

    extension Scrypt.Cost {
        /// Quick, for tests: the rules are the same and the hash takes no time.
        static let test = Scrypt.Cost(n: 16, r: 1, p: 1)
    }
#endif

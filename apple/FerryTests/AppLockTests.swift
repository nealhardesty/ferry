import FerryCore
import Foundation
import SwiftUI
import Testing

@testable import Ferry

private func hex(_ text: String) -> Data {
    var data = Data()
    var rest = Substring(text.filter { !$0.isWhitespace })
    while rest.count >= 2 {
        data.append(UInt8(rest.prefix(2), radix: 16) ?? 0)
        rest = rest.dropFirst(2)
    }
    return data
}

/// A clock a test sets.
@MainActor
private final class TestClock {
    var date = Date(timeIntervalSince1970: 1_800_000_000)
    func advance(_ seconds: TimeInterval) { date += seconds }
}

/// The steady clock of a verifier, moved by the test.
private final class Steady: @unchecked Sendable {
    private let lock = NSLock()
    private var value: TimeInterval = 0
    var now: TimeInterval { lock.withLock { value } }
    func advance(_ seconds: TimeInterval) { lock.withLock { value += seconds } }
}

@Suite("scrypt, against RFC 7914")
struct ScryptTests {
    @Test("The RFC's second vector: N 1024, r 8, p 16")
    func vectorTwo() {
        let out = Scrypt.derive(
            password: Data("password".utf8), salt: Data("NaCl".utf8), cost: Scrypt.Cost(n: 1024, r: 8, p: 16),
            length: 64)
        #expect(
            out
                == hex(
                    """
                    fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b373162
                    2eaf30d92e22a3886ff109279d9830dac727afb94a83ee6d8360cbdfa2cc0640
                    """))
    }

    @Test("The RFC's third vector, at the cost the PIN uses: N 16384, r 8, p 1")
    func vectorThree() {
        let out = Scrypt.derive(
            password: Data("pleaseletmein".utf8), salt: Data("SodiumChloride".utf8), cost: .pin, length: 64)
        #expect(
            out
                == hex(
                    """
                    7023bdcb3afd7348461c06cd81fd38ebfda8fbba904f8e3ea9b543f6545da1f2
                    d5432955613f0fcf62d49705242a9af9e61e85dc0d651e40dfcf017b45575887
                    """))
    }

    @Test("A cost that is not valid derives nothing")
    func badCost() {
        let salt = Data("salt".utf8)
        #expect(
            Scrypt.derive(password: Data("1".utf8), salt: salt, cost: Scrypt.Cost(n: 1000, r: 8, p: 1), length: 32)
                == nil)
        #expect(
            Scrypt.derive(password: Data("1".utf8), salt: salt, cost: Scrypt.Cost(n: 16, r: 0, p: 1), length: 32) == nil
        )
        #expect(Scrypt.derive(password: Data("1".utf8), salt: salt, cost: .test, length: 0) == nil)
    }
}

@Suite("The Ferry PIN's rules")
struct PinRulesTests {
    @Test("Six digits or more, digits only")
    func acceptable() {
        #expect(PinRules.isAcceptable("123456"))
        #expect(PinRules.isAcceptable("123456789012"))
        #expect(!PinRules.isAcceptable("12345"))
        #expect(!PinRules.isAcceptable("1234567890123"))
        #expect(!PinRules.isAcceptable("12345a"))
        #expect(!PinRules.isAcceptable("12 456"))
        #expect(!PinRules.isAcceptable("١٢٣٤٥٦"), "digits of another script are not what the keypad types")
        #expect(!PinRules.isAcceptable(""))
    }

    @Test("Five wrong tries, then a minute, doubling to an hour")
    func waits() {
        for failures in 0...4 { #expect(PinRules.wait(afterFailures: failures) == 0) }
        #expect(PinRules.wait(afterFailures: 5) == 60)
        #expect(PinRules.wait(afterFailures: 6) == 120)
        #expect(PinRules.wait(afterFailures: 7) == 240)
        #expect(PinRules.wait(afterFailures: 10) == 1920)
        #expect(PinRules.wait(afterFailures: 11) == 3600)
        #expect(PinRules.wait(afterFailures: 500) == 3600)
    }

    @Test("A wait ends when its time has passed, and a clock set back starts it again")
    func attempts() {
        let start = Date(timeIntervalSince1970: 1_800_000_000)
        var attempts = PinAttempts()
        #expect(attempts.triesBeforeWait == 5)
        for _ in 0..<4 { attempts.recordFailure(now: start) }
        #expect(attempts.waitEnds(now: start) == nil)
        #expect(attempts.triesBeforeWait == 1)
        attempts.recordFailure(now: start)
        #expect(attempts.triesBeforeWait == nil)
        #expect(attempts.waitEnds(now: start) == start + 60)
        #expect(attempts.waitEnds(now: start + 59) == start + 60)
        #expect(attempts.waitEnds(now: start + 60) == nil)

        // The date is set back a year: the minute starts again from there.
        let earlier = start - 365 * 86400
        attempts.heal(now: earlier)
        #expect(attempts.waitEnds(now: earlier) == earlier + 60)
    }

    @Test("A record knows its own PIN and no other, and holds no digit of it")
    func record() throws {
        let record = try #require(PinRecord.make(pin: "271828", cost: .test, biometryState: nil))
        #expect(record.matches("271828"))
        #expect(!record.matches("271829"))
        #expect(!record.matches(""))
        let other = try #require(PinRecord.make(pin: "271828", cost: .test, biometryState: nil))
        #expect(other.salt != record.salt, "each record has a salt of its own")
        #expect(other.hash != record.hash)
        let kept = try JSONEncoder().encode(record)
        #expect(String(decoding: kept, as: UTF8.self).contains("271828") == false)
    }
}

@Suite("The PIN's verifier: tries, waits, and what survives")
struct PinVerifierTests {
    private let start = Date(timeIntervalSince1970: 1_800_000_000)

    private func make(_ vault: MemoryPinVault = MemoryPinVault(), steady: Steady = Steady()) -> StoredPinVerifier {
        StoredPinVerifier(vault: vault, cost: .test, steady: { steady.now })
    }

    @Test("Only a PIN by the rules is kept; setting one twice replaces it")
    func set() async {
        let verifier = make()
        #expect(!verifier.hasPin())
        #expect(await verifier.verify("123456", now: start) == .noPin)
        #expect(!(await verifier.setPin("123", biometryState: nil)))
        #expect(!verifier.hasPin())
        #expect(await verifier.setPin("123456", biometryState: Data([7])))
        #expect(verifier.hasPin())
        #expect(verifier.biometryState() == Data([7]))
        #expect(await verifier.setPin("654321", biometryState: nil))
        #expect(await verifier.verify("123456", now: start) == .wrong(triesLeft: 4))
        #expect(await verifier.verify("654321", now: start) == .accepted)
    }

    @Test("Wrong tries count down, the fifth brings a minute, and the right PIN is not even looked at meanwhile")
    func backOff() async {
        let steady = Steady()
        let verifier = make(steady: steady)
        #expect(await verifier.setPin("123456", biometryState: nil))
        var now = start
        for left in [4, 3, 2, 1] {
            #expect(await verifier.verify("000000", now: now) == .wrong(triesLeft: left))
        }
        #expect(await verifier.verify("000000", now: now) == .waiting(until: now + 60))
        #expect(verifier.waitEnds(now: now) == now + 60)
        // The right PIN during the wait changes nothing and costs nothing.
        steady.advance(30)
        #expect(await verifier.verify("123456", now: now + 30) == .waiting(until: now + 60))

        // The date jumps a day forward while Ferry runs: the steady clock
        // has not moved, so the wait holds.
        #expect(verifier.waitEnds(now: now + 86400) != nil)

        now += 60
        steady.advance(30)
        #expect(verifier.waitEnds(now: now) == nil)
        // The sixth wrong try: two minutes. The seventh: four.
        #expect(await verifier.verify("000000", now: now) == .waiting(until: now + 120))
        now += 120
        steady.advance(120)
        #expect(await verifier.verify("000000", now: now) == .waiting(until: now + 240))
        now += 240
        steady.advance(240)
        #expect(await verifier.verify("123456", now: now) == .accepted)
        // Forgiven: five free tries again.
        #expect(await verifier.verify("000000", now: now) == .wrong(triesLeft: 4))
    }

    @Test("The count of wrong tries outlives the app: ending Ferry does not buy a try")
    func survivesRelaunch() async {
        let vault = MemoryPinVault()
        let first = make(vault)
        #expect(await first.setPin("123456", biometryState: nil))
        for _ in 0..<5 { _ = await first.verify("000000", now: start) }

        let relaunched = make(vault)
        #expect(relaunched.hasPin())
        #expect(relaunched.waitEnds(now: start + 10) == start + 60)
        #expect(await relaunched.verify("123456", now: start + 10) == .waiting(until: start + 60))
        #expect(await relaunched.verify("123456", now: start + 61) == .accepted)
    }

    @Test("Face ID forgives the wrong tries; clearing removes everything")
    func forgetAndClear() async {
        let vault = MemoryPinVault()
        let verifier = make(vault)
        #expect(await verifier.setPin("123456", biometryState: nil))
        for _ in 0..<5 { _ = await verifier.verify("000000", now: start) }
        verifier.forgetFailures()
        #expect(verifier.waitEnds(now: start) == nil)
        verifier.noteBiometryState(Data([9]))
        #expect(verifier.biometryState() == Data([9]))
        verifier.clearPin()
        #expect(!verifier.hasPin())
        #expect(vault.read(StoredPinVerifier.recordAccount) == nil)
        #expect(vault.read(StoredPinVerifier.attemptsAccount) == nil)
    }

    @Test("A record that cannot be read is no PIN")
    func damaged() {
        let vault = MemoryPinVault()
        vault.write(Data("{\"version\":2}".utf8), to: StoredPinVerifier.recordAccount)
        #expect(!make(vault).hasPin())
        vault.write(Data("not json".utf8), to: StoredPinVerifier.recordAccount)
        #expect(!make(vault).hasPin())
    }
}

/// An authenticator a test changes as it goes.
private final class ScriptedAuthenticator: DeviceAuthenticator, @unchecked Sendable {
    private let lock = NSLock()
    private var _kind = BiometryKind.faceID
    private var _result = AuthenticationResult.success
    private var _biometric = BiometricResult.success
    private var _state: Data? = Data([1])
    private var _asked = 0
    private var _askedBiometrics = 0

    var kind: BiometryKind {
        get { lock.withLock { _kind } }
        set { lock.withLock { _kind = newValue } }
    }
    var result: AuthenticationResult {
        get { lock.withLock { _result } }
        set { lock.withLock { _result = newValue } }
    }
    var biometric: BiometricResult {
        get { lock.withLock { _biometric } }
        set { lock.withLock { _biometric = newValue } }
    }
    var state: Data? {
        get { lock.withLock { _state } }
        set { lock.withLock { _state = newValue } }
    }
    var asked: Int { lock.withLock { _asked } }
    var askedBiometrics: Int { lock.withLock { _askedBiometrics } }

    func biometry() -> BiometryKind { kind }
    func authenticate(reason: String) async -> AuthenticationResult {
        lock.withLock { _asked += 1 }
        return result
    }
    func authenticateWithBiometrics(reason: String, fallbackTitle: String) async -> BiometricResult {
        lock.withLock { _askedBiometrics += 1 }
        return biometric
    }
    func biometryState() -> Data? { kind.hasBiometrics ? state : nil }
}

@Suite("The app lock's state machine")
@MainActor
struct AppLockModelTests {
    private struct Rig {
        let core: PreviewCore
        let settings: SettingsStore
        let auth: ScriptedAuthenticator
        let verifier: StoredPinVerifier
        let vault: MemoryPinVault
        let steady: Steady
        let clock: TestClock
        let model: AppLockModel
    }

    private func rig(vault: MemoryPinVault = MemoryPinVault(), core: PreviewCore? = nil) async -> Rig {
        let core = core ?? PreviewCore(setup: PreviewSetup(scenario: .populated, delay: .zero))
        let settings = SettingsStore(core: core)
        await settings.load()
        let auth = ScriptedAuthenticator()
        let steady = Steady()
        let verifier = StoredPinVerifier(vault: vault, cost: .test, steady: { steady.now })
        let clock = TestClock()
        let model = AppLockModel(
            core: core, settings: settings, authenticator: auth, verifier: verifier, now: { clock.date })
        return Rig(
            core: core, settings: settings, auth: auth, verifier: verifier, vault: vault, steady: steady,
            clock: clock, model: model)
    }

    /// A lock that is on, with a PIN, and locked.
    private func lockedWithPin(_ pin: String = "246810") async -> Rig {
        let rig = await rig()
        #expect(await rig.model.setEnabled(true) == .success)
        #expect(await rig.model.adoptPin(pin) == .success)
        await rig.model.lock()
        return rig
    }

    @Test("Off by default: nothing locks, whatever the scene does")
    func offByDefault() async {
        let rig = await rig()
        await rig.model.start()
        #expect(rig.model.hasStarted)
        #expect(!rig.model.isLocked)
        await rig.model.scenePhaseChanged(to: .inactive)
        #expect(!rig.model.isShielded)
        await rig.model.scenePhaseChanged(to: .background)
        await rig.model.scenePhaseChanged(to: .active)
        #expect(!rig.model.isLocked)
        #expect(rig.auth.asked == 0)
    }

    @Test("Immediately: locked as the app leaves, shielded in the switcher, asked on return")
    func immediately() async throws {
        let rig = await rig()
        #expect(await rig.model.setEnabled(true) == .success)
        rig.auth.result = .cancelled
        await rig.model.scenePhaseChanged(to: .inactive)
        #expect(rig.model.isShielded, "the app switcher's picture is blanked")
        #expect(!rig.model.isLocked)
        await rig.model.scenePhaseChanged(to: .background)
        #expect(rig.model.isLocked, "with no delay the door is locked on the way out")
        #expect(try await rig.core.vaults().allSatisfy { !$0.unlocked })

        let before = rig.auth.asked
        await rig.model.scenePhaseChanged(to: .active)
        #expect(!rig.model.isShielded)
        #expect(rig.auth.asked == before + 1, "coming back asks at once")
        #expect(rig.model.isLocked, "a dismissed prompt leaves it locked")
        #expect(rig.model.problem == nil, "and nothing is said about a dismissal")

        rig.auth.result = .failed
        await rig.model.unlock()
        #expect(rig.model.problem == .refused)
        rig.auth.result = .success
        await rig.model.unlock()
        #expect(!rig.model.isLocked)
        #expect(rig.model.problem == nil)
    }

    @Test("After five minutes: a short absence does not lock, a long one does")
    func delayed() async {
        let rig = await rig()
        #expect(await rig.model.setEnabled(true) == .success)
        await rig.settings.set(.appLockAfterSecs, to: 300)
        rig.auth.result = .cancelled

        await rig.model.scenePhaseChanged(to: .background)
        #expect(!rig.model.isLocked)
        #expect(rig.model.isShielded, "shielded even when not yet locked")
        rig.clock.advance(299)
        await rig.model.scenePhaseChanged(to: .active)
        #expect(!rig.model.isLocked)

        await rig.model.scenePhaseChanged(to: .background)
        rig.clock.advance(300)
        await rig.model.scenePhaseChanged(to: .active)
        #expect(rig.model.isLocked)
    }

    @Test("A locked app starts locked, and is covered until that is decided")
    func startsLocked() async {
        let rig = await rig()
        #expect(!rig.model.hasStarted)
        #expect(await rig.model.setEnabled(true) == .success)
        await rig.model.start()
        #expect(rig.model.hasStarted)
        #expect(rig.model.isLocked)
    }

    @Test("The passcode gone: the lock says so and lets the owner switch it off")
    func noPasscode() async {
        let rig = await rig()
        #expect(await rig.model.setEnabled(true) == .success)
        await rig.model.lock()
        rig.auth.result = .unavailable
        await rig.model.unlock()
        #expect(rig.model.problem == .noPasscode)
        await rig.model.giveUpWithoutPasscode()
        #expect(!rig.model.isLocked)
        #expect(!rig.model.isEnabled)
    }

    @Test("A PIN is adopted only with the lock on, by the rules, and after the device confirms its owner")
    func adopt() async {
        let rig = await rig()
        #expect(await rig.model.adoptPin("246810") == .failed, "the lock is off")
        #expect(await rig.model.setEnabled(true) == .success)
        #expect(await rig.model.adoptPin("2468") == .failed, "too short")
        rig.auth.result = .failed
        #expect(await rig.model.adoptPin("246810") == .failed)
        #expect(rig.model.fallback == .passcode)
        #expect(!rig.verifier.hasPin())
        rig.auth.result = .success
        #expect(await rig.model.adoptPin("246810") == .success)
        #expect(rig.model.fallback == .pin)
        #expect(rig.settings.value(.appLockFallback) == "pin")
    }

    @Test("With a PIN: the passcode is never asked for, the keypad is, and the right PIN opens Ferry")
    func pinUnlocks() async {
        let rig = await lockedWithPin()
        rig.auth.kind = .passcodeOnly
        #expect(rig.model.asksForPin)
        #expect(!rig.model.offersBiometrics)
        let asked = rig.auth.asked
        await rig.model.unlock()
        #expect(rig.auth.asked == asked, "the device passcode is not a way in")
        #expect(rig.auth.askedBiometrics == 0)
        #expect(rig.model.isLocked)

        #expect(await rig.model.submit(pin: "111111") == .wrong(triesLeft: 4))
        #expect(rig.model.problem == .wrongPin(triesLeft: 4))
        #expect(rig.model.isLocked)
        #expect(await rig.model.submit(pin: "246810") == .accepted)
        #expect(!rig.model.isLocked)
        #expect(rig.model.problem == nil)
    }

    @Test("With a PIN: Face ID is the quick way in and forgives wrong tries; choosing the PIN leaves the keypad")
    func biometricsWithPin() async {
        let rig = await lockedWithPin()
        #expect(rig.model.offersBiometrics)
        rig.auth.biometric = .fallback
        await rig.model.unlock()
        #expect(rig.model.isLocked)
        #expect(rig.model.problem == nil)
        _ = await rig.model.submit(pin: "111111")
        _ = await rig.model.submit(pin: "111111")
        rig.auth.biometric = .success
        await rig.model.unlock()
        #expect(!rig.model.isLocked)
        await rig.model.lock()
        rig.auth.biometric = .cancelled
        #expect(await rig.model.submit(pin: "111111") == .wrong(triesLeft: 4), "the count began again")
    }

    @Test("A face enrolled since the PIN was entered is not trusted until the PIN is entered again")
    func newFace() async {
        let rig = await lockedWithPin()
        rig.auth.state = Data([2])
        #expect(!rig.model.offersBiometrics)
        await rig.model.unlock()
        #expect(rig.auth.askedBiometrics == 0)
        #expect(rig.model.isLocked)
        #expect(await rig.model.submit(pin: "246810") == .accepted)
        await rig.model.lock()
        #expect(rig.model.offersBiometrics, "the owner was here: the faces enrolled now are theirs")
    }

    @Test("Five wrong PINs: a wait that the lock screen shows, that the right PIN does not shorten, and that ends")
    func wait() async {
        let rig = await lockedWithPin()
        rig.auth.kind = .passcodeOnly
        for _ in 0..<4 { _ = await rig.model.submit(pin: "111111") }
        #expect(rig.model.pinWaitEnds == nil)
        #expect(await rig.model.submit(pin: "111111") == .waiting(until: rig.clock.date + 60))
        #expect(rig.model.pinWaitEnds == rig.clock.date + 60)
        #expect(rig.model.problem == nil, "the wait is what is said")

        rig.clock.advance(30)
        rig.steady.advance(30)
        #expect(await rig.model.submit(pin: "246810") == .waiting(until: rig.clock.date + 30))
        #expect(rig.model.isLocked)

        rig.clock.advance(30)
        rig.steady.advance(30)
        rig.model.refreshWait()
        #expect(rig.model.pinWaitEnds == nil)
        #expect(await rig.model.submit(pin: "246810") == .accepted)
        #expect(!rig.model.isLocked)
    }

    @Test("Only the PIN changes a lock that has one: not Face ID, not the passcode")
    func guardedChanges() async {
        let rig = await lockedWithPin()
        _ = await rig.model.submit(pin: "246810")
        #expect(await rig.model.setEnabled(false) == .failed, "the device's own check does not switch it off")
        #expect(rig.model.isEnabled)
        #expect(await rig.model.adoptPin("999999") == .failed, "nor replace the PIN")

        #expect(await rig.model.apply(.switchOff, confirmedBy: "000000") == .wrong(triesLeft: 4))
        #expect(rig.model.isEnabled)
        #expect(await rig.model.apply(.newPin("13"), confirmedBy: "246810") == .noPin, "a new PIN obeys the rules")
        #expect(await rig.model.apply(.newPin("135790"), confirmedBy: "246810") == .accepted)
        #expect(await rig.model.apply(.usePasscode, confirmedBy: "246810") == .wrong(triesLeft: 4))
        #expect(await rig.model.apply(.usePasscode, confirmedBy: "135790") == .accepted)
        #expect(rig.model.fallback == .passcode)
        #expect(!rig.verifier.hasPin())
        #expect(rig.model.isEnabled, "the lock stays on, behind the passcode again")

        #expect(await rig.model.adoptPin("246810") == .success)
        #expect(await rig.model.apply(.switchOff, confirmedBy: "246810") == .accepted)
        #expect(!rig.model.isEnabled)
        #expect(!rig.verifier.hasPin(), "off leaves no PIN behind")
        #expect(rig.settings.value(.appLockFallback) == "passcode")
    }

    @Test("Settings that say PIN on a device that holds none: the passcode stands in, and the lock says why")
    func pinDidNotTravel() async {
        let first = await lockedWithPin()
        // The same database on another phone: the Keychain did not come.
        let second = await rig(core: first.core)
        #expect(second.settings.value(.appLockFallback) == "pin")
        await second.model.start()
        #expect(second.model.isLocked)
        #expect(second.model.fallback == .passcode)
        #expect(second.model.problem == .pinMissing)
        #expect(second.settings.value(.appLockFallback) == "passcode")
        await second.model.unlock()
        #expect(!second.model.isLocked)
    }

    @Test("A PIN record left in the Keychain by a deleted Ferry is removed at the first start")
    func staleRecord() async {
        let vault = MemoryPinVault()
        let old = StoredPinVerifier(vault: vault, cost: .test)
        #expect(await old.setPin("246810", biometryState: nil))
        let rig = await rig(vault: vault)
        await rig.model.start()
        #expect(!rig.model.isLocked)
        #expect(!rig.verifier.hasPin())
    }

    @Test("Another window locked or unlocked the app: this one follows")
    func otherWindow() async {
        let rig = await rig()
        rig.model.coreReported(locked: true)
        #expect(!rig.model.isLocked, "not when the lock is off")
        #expect(await rig.model.setEnabled(true) == .success)
        rig.model.coreReported(locked: true)
        #expect(rig.model.isLocked)
        rig.model.coreReported(locked: false)
        #expect(!rig.model.isLocked)
    }
}

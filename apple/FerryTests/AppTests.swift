import FerryCore
import Foundation
import Testing

@testable import Ferry

/// The app's own layer over the core: the model, the event hub, the
/// Keychain store and the real `LiveCore`.
@Suite("The app shell")
@MainActor
struct AppTests {
    @Test("The model starts the core and shows the build from it")
    func modelStarts() async {
        let core = PreviewCore()
        let model = AppModel(core: core)
        #expect(model.coreState == .starting)
        await model.start()
        #expect(model.coreState == .running)
        #expect(model.build.summary() == "0.2.0-beta.1 (412) a1b2c3d")
    }

    @Test("A core that cannot start is shown as failed, and can be retried")
    func modelShowsFailure() async {
        let failure = FerryError.Permission(
            detail: ErrorDetail(code: "core.folder.support", retryable: false, path: "/x", message: nil))
        let model = AppModel(core: PreviewCore(startError: failure))
        await model.start()
        #expect(model.coreState == .failed(failure))
        #expect(failure.detailLines == ["core.folder.support", "/x"])
    }

    @Test("The model follows the event stream")
    func modelFollowsEvents() async throws {
        let core = PreviewCore()
        let model = AppModel(core: core)
        await model.start()
        let wifi = DeviceEnvironment(
            network: .wifi, wifiName: nil, onPower: false, lowPowerMode: false,
            tailscaleAddresses: [], freeSpaceBytes: nil)
        core.send(.environmentChanged(environment: wifi))
        for _ in 0..<200 where model.environment == nil {
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(model.environment == wifi)
    }

    @Test("Launch options open the screen they name")
    func launchOptions() {
        let model = AppModel(core: PreviewCore(), launch: LaunchOptions(screen: .about))
        #expect(model.showsSettings)
        #expect(model.settingsPath == [.about])
        #expect(!AppModel(core: PreviewCore()).showsSettings)
    }

    @Test("The hub gives every reader every event, and ends when the core stops")
    func hubFansOut() async {
        let hub = EventHub()
        let first = hub.stream()
        let second = hub.stream()
        hub.onEvent(event: .appLockChanged(locked: true))
        hub.onEvent(event: .stopped)
        var seen: [[Event]] = []
        for stream in [first, second] {
            var events: [Event] = []
            for await event in stream { events.append(event) }
            seen.append(events)
        }
        #expect(seen == [[.appLockChanged(locked: true), .stopped], [.appLockChanged(locked: true), .stopped]])
        // A reader that arrives after the end gets an ended stream.
        var late: [Event] = []
        for await event in hub.stream() { late.append(event) }
        #expect(late.isEmpty)
    }

    @Test("The Keychain store keeps, replaces and deletes a secret")
    func keychain() async throws {
        let store = KeychainSecretStore(service: "com.roadwaffle.ferry.tests.\(UUID().uuidString)")
        #expect(try await store.get(name: "a") == nil)
        try await store.set(name: "a", value: "one")
        try await store.set(name: "a", value: "two")
        #expect(try await store.get(name: "a") == "two")
        try await store.delete(name: "a")
        try await store.delete(name: "a")
        #expect(try await store.get(name: "a") == nil)
    }

    @Test("The real core starts in the app's container and passes its self-test")
    func liveCore() async throws {
        let core = LiveCore()
        try await core.start()
        try await core.start()
        let report = try await core.startSelfTest(options: SelfTestOptions(pauseMs: 0)).wait()
        #expect(report.passed, "\(report)")
        #expect(report.build == core.build)
        let footprint = try #require(core.memoryFootprint())
        #expect(footprint > 1_000_000)
    }

    @Test("Every error kind has words")
    func errorWords() {
        let kinds: [ErrorKind] = [
            .auth, .unreachable, .notFound, .permission, .conflict, .unsupported, .corrupt, .quota,
            .locked, .cancelled, .internal,
        ]
        var headlines = Set<String>()
        for kind in kinds {
            let error = FerryError.sample(kind)
            #expect(error.kind() == kind)
            headlines.insert(String(localized: error.headline))
            #expect(!String(localized: error.advice).isEmpty)
        }
        #expect(headlines.count == kinds.count)
    }
}

extension FerryError {
    /// An error of each kind, for tests.
    static func sample(_ kind: ErrorKind) -> FerryError {
        let detail = ErrorDetail(code: "test", retryable: false, path: nil, message: nil)
        switch kind {
        case .auth: return .Auth(detail: detail)
        case .unreachable: return .Unreachable(detail: detail)
        case .notFound: return .NotFound(detail: detail)
        case .permission: return .Permission(detail: detail)
        case .conflict: return .Conflict(detail: detail)
        case .unsupported: return .Unsupported(detail: detail)
        case .corrupt: return .Corrupt(detail: detail)
        case .quota: return .Quota(detail: detail)
        case .locked: return .Locked(detail: detail)
        case .cancelled: return .Cancelled(detail: detail)
        case .internal: return .Internal(detail: detail)
        }
    }
}

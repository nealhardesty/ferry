import FerryCore
import Foundation
import Synchronization
import Testing

/// The boundary between Swift and the Rust core, exercised for real
/// (ROADMAP V-02): async calls, the typed error, the event stream,
/// cancellation, and services written in Swift that the core calls back
/// into. Nothing here is faked on the Rust side.
@Suite("The boundary with the Rust core")
struct BoundaryTests {
    // MARK: Services written in Swift

    /// A secret store in memory, counting how often the core called it.
    final class MemorySecrets: SecretStore {
        private let secrets = Mutex<[String: String]>([:])
        private let callCount = Mutex(0)

        var calls: Int { callCount.withLock { $0 } }

        func get(name: String) async throws -> String? {
            callCount.withLock { $0 += 1 }
            // A real suspension, so the core truly awaits Swift.
            try await Task.sleep(for: .milliseconds(1))
            return secrets.withLock { $0[name] }
        }

        func set(name: String, value: String) async throws {
            callCount.withLock { $0 += 1 }
            secrets.withLock { $0[name] = value }
        }

        func delete(name: String) async throws {
            callCount.withLock { $0 += 1 }
            secrets.withLock { $0[name] = nil }
        }
    }

    /// A secret store that fails the way a locked Keychain does.
    final class LockedSecrets: SecretStore {
        func get(name: String) async throws -> String? { nil }
        func set(name: String, value: String) async throws {
            throw FerryError.Locked(
                detail: ErrorDetail(
                    code: "app.keychain.locked", retryable: true, path: nil, message: "locked"))
        }
        func delete(name: String) async throws {}
    }

    /// A secret store that throws something the core has never heard of.
    final class BrokenSecrets: SecretStore {
        struct Oops: Error {}
        func get(name: String) async throws -> String? { nil }
        func set(name: String, value: String) async throws { throw Oops() }
        func delete(name: String) async throws {}
    }

    /// A whole store written in Swift, as iCloud Drive will be
    /// (ARCHITECTURE §7.2).
    final class SwiftStore: PlatformStore {
        func id() -> String { "swift" }
        func list(path: String) async throws -> [PlatformEntry] {
            try await Task.sleep(for: .milliseconds(1))
            return [
                PlatformEntry(name: "Documents", isFolder: true, size: nil, modifiedMs: nil),
                PlatformEntry(name: "notes.md", isFolder: false, size: 12, modifiedMs: 1_797_984_000_000),
            ]
        }
    }

    /// Collects events as the core delivers them.
    final class Recorder: EventListener {
        private let seen = Mutex<[Event]>([])
        var events: [Event] { seen.withLock { $0 } }
        func onEvent(event: Event) { seen.withLock { $0.append(event) } }
    }

    // MARK: Helpers

    private func folders() throws -> (CoreConfig, URL) {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "ferry-tests-\(UUID().uuidString)", directoryHint: .isDirectory)
        let config = CoreConfig(
            documentsDir: root.appending(path: "Documents").path(percentEncoded: false),
            supportDir: root.appending(path: "Library/Application Support").path(percentEncoded: false),
            cachesDir: root.appending(path: "Library/Caches").path(percentEncoded: false),
            tempDir: root.appending(path: "tmp").path(percentEncoded: false)
        )
        return (config, root)
    }

    private func started(
        secrets: any SecretStore = MemorySecrets(),
        stores: [any PlatformStore] = []
    ) async throws -> (Core, URL) {
        let (config, root) = try folders()
        let core = try await Core.start(
            config: config, services: Services(secrets: secrets, platformStores: stores))
        return (core, root)
    }

    private func cleanUp(_ core: Core, _ root: URL) async {
        await core.stop()
        try? FileManager.default.removeItem(at: root)
    }

    // MARK: Tests

    @Test("The build's identity comes from Rust in the format of SPEC §24.1")
    func buildIdentity() throws {
        let build = buildInfo()
        let summary = build.summary()
        #expect(summary.hasPrefix(build.version))
        let pattern = /^\d+\.\d+\.\d+(-(alpha|beta|rc)\.\d+)? \((\d+(\.\d+)?|dev)\) ([0-9a-f]{7}|unknown)$/
        #expect(try pattern.wholeMatch(in: summary) != nil, "unexpected format: \(summary)")
        #expect(build.isPrerelease() == build.version.contains("-"))
    }

    @Test("An async call starts the core, which creates the app's folders")
    func startCreatesFolders() async throws {
        let (core, root) = try await started()
        let config = core.config()
        for folder in [config.documentsDir, config.supportDir, config.cachesDir, config.tempDir] {
            var isFolder: ObjCBool = false
            #expect(FileManager.default.fileExists(atPath: folder, isDirectory: &isFolder))
            #expect(isFolder.boolValue)
        }
        #expect(!core.isStopped())
        await cleanUp(core, root)
        #expect(core.isStopped())
    }

    @Test("An error from Rust arrives typed, with its code and path")
    func typedErrorFromRust() async throws {
        var (config, _) = try folders()
        config = CoreConfig(
            documentsDir: config.documentsDir, supportDir: config.supportDir,
            cachesDir: config.cachesDir, tempDir: "relative/tmp")
        do {
            _ = try await Core.start(
                config: config, services: Services(secrets: MemorySecrets(), platformStores: []))
            Issue.record("a relative folder should be refused")
        } catch let error as FerryError {
            #expect(error.kind() == .internal)
            #expect(error.detail().code == "core.folder.temp")
            #expect(error.detail().path == "relative/tmp")
            #expect(!error.isWaiting())
        }
    }

    @Test("The self-test passes, calling services written in Swift from Rust")
    func selfTestCallsSwiftServices() async throws {
        let secrets = MemorySecrets()
        let (core, root) = try await started(secrets: secrets, stores: [SwiftStore()])
        let recorder = Recorder()
        let subscription = try core.subscribe(listener: recorder)

        let run = try core.selfTest(options: SelfTestOptions(pauseMs: 0))
        let report = try await run.wait()

        #expect(report.passed, "\(report)")
        #expect(report.steps.map(\.check) == [.runtime, .folders, .secrets, .platformStores])
        // Rust awaited Swift's async methods: set, get, delete, get.
        #expect(secrets.calls == 4)
        // Rust listed a store that exists only in Swift.
        // The row goes on to say what iCloud answered (874f0db): this
        // test has no iCloud, and that part is the core's to word.
        #expect(report.steps.last?.note?.hasPrefix("swift: 2 entries") == true)
        #expect(report.build == buildInfo())

        await cleanUp(core, root)
        // Events were delivered in order, one per check, then the end.
        let progress = recorder.events.compactMap { event -> UInt32? in
            if case .selfTestProgress(let id, _, let done, let total) = event {
                #expect(id == run.id())
                #expect(total == 4)
                return done
            }
            return nil
        }
        #expect(progress == [1, 2, 3, 4])
        #expect(recorder.events.last == .stopped)
        #expect(!subscription.isActive() || core.isStopped())
    }

    @Test("A typed error thrown in Swift crosses into Rust and back unchanged")
    func typedErrorFromSwiftService() async throws {
        let (core, root) = try await started(secrets: LockedSecrets())
        let report = try await core.selfTest(options: SelfTestOptions(pauseMs: 0)).wait()
        #expect(!report.passed)
        let failure = try #require(report.steps.first { $0.check == .secrets }?.failure)
        #expect(failure.kind() == .locked)
        #expect(failure.isWaiting())
        #expect(failure.detail().code == "app.keychain.locked")
        #expect(failure.detail().retryable)
        await cleanUp(core, root)
    }

    @Test("An unexpected error thrown in Swift becomes an internal error, not a crash")
    func unexpectedErrorFromSwiftService() async throws {
        let (core, root) = try await started(secrets: BrokenSecrets())
        let report = try await core.selfTest(options: SelfTestOptions(pauseMs: 0)).wait()
        let failure = try #require(report.steps.first { $0.check == .secrets }?.failure)
        #expect(failure.kind() == .internal)
        #expect(failure.detail().code == "app.service.unexpected")
        await cleanUp(core, root)
    }

    @Test("Cancelling a run ends it with Cancelled")
    func cancellation() async throws {
        let (core, root) = try await started()
        let run = try core.selfTest(options: SelfTestOptions(pauseMs: 60_000))
        run.cancel()
        #expect(run.isCancelled())
        await #expect {
            _ = try await run.wait()
        } throws: { error in
            (error as? FerryError)?.kind() == .cancelled
        }
        await cleanUp(core, root)
    }

    @Test("Stopping the core cancels what is running and refuses new work")
    func stopping() async throws {
        let (core, root) = try await started()
        let run = try core.selfTest(options: SelfTestOptions(pauseMs: 60_000))
        await core.stop()
        await #expect {
            _ = try await run.wait()
        } throws: { error in
            (error as? FerryError)?.kind() == .cancelled
        }
        #expect(throws: FerryError.self) {
            _ = try core.selfTest(options: SelfTestOptions(pauseMs: 0))
        }
        await cleanUp(core, root)
    }

    @Test("The environment the app reports is announced once per change")
    func environmentEvents() async throws {
        let (core, root) = try await started()
        let recorder = Recorder()
        // Kept: dropping a subscription cancels it.
        let subscription = try core.subscribe(listener: recorder)
        let wifi = DeviceEnvironment(
            network: .wifi, wifiName: "harbour", onPower: true, lowPowerMode: false,
            tailscaleAddresses: ["100.64.0.1"], freeSpaceBytes: 1_000_000)
        core.reportEnvironment(environment: wifi)
        core.reportEnvironment(environment: wifi)
        #expect(core.environment() == wifi)
        #expect(subscription.isActive())
        await cleanUp(core, root)
        #expect(recorder.events == [.environmentChanged(environment: wifi), .stopped])
    }

    @Test("Many calls at once do not block one another")
    func concurrency() async throws {
        let (core, root) = try await started(stores: [SwiftStore()])
        let reports = try await withThrowingTaskGroup(of: SelfTestReport.self) { group in
            for _ in 0..<16 {
                group.addTask { try await core.selfTest(options: SelfTestOptions(pauseMs: 5)).wait() }
            }
            return try await group.reduce(into: [SelfTestReport]()) { $0.append($1) }
        }
        #expect(reports.count == 16)
        #expect(reports.allSatisfy { $0.passed })
        await cleanUp(core, root)
    }
}

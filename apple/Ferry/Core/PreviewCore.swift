import FerryCore

/// A stand-in for the core, for previews and tests: no Rust, no disk, and
/// answers that are the same every time.
///
///     #Preview {
///         AboutView().environment(AppModel(core: PreviewCore()))
///     }
///
/// Set `startError` to see how a screen shows a core that cannot start.
final class PreviewCore: CoreClient {
    let build: BuildInfo
    let startError: FerryError?
    let report: SelfTestReport
    private let hub = EventHub()

    init(
        build: BuildInfo = BuildInfo(version: "0.2.0-beta.1", build: "412", commit: "a1b2c3d"),
        startError: FerryError? = nil,
        report: SelfTestReport? = nil
    ) {
        self.build = build
        self.startError = startError
        self.report =
            report
            ?? SelfTestReport(
                build: build,
                steps: [
                    SelfTestStep(check: .runtime, failure: nil, note: "4 workers", millis: 2),
                    SelfTestStep(check: .folders, failure: nil, note: "4 folders", millis: 3),
                    SelfTestStep(check: .secrets, failure: nil, note: nil, millis: 5),
                    SelfTestStep(
                        check: .platformStores, failure: nil, note: "none provided", millis: 0),
                ],
                passed: true,
                millis: 10
            )
    }

    func start() async throws {
        if let startError { throw startError }
    }

    func events() -> AsyncStream<Event> {
        hub.stream()
    }

    /// Sends an event to every reader, as the core would.
    func send(_ event: Event) {
        hub.onEvent(event: event)
    }

    func startSelfTest(options: SelfTestOptions) async throws -> any SelfTestRunProtocol {
        let run = PreviewSelfTestRun(report: report)
        for (index, step) in report.steps.enumerated() {
            send(
                .selfTestProgress(
                    run: run.id(), step: step, done: UInt32(index + 1),
                    total: UInt32(report.steps.count)))
        }
        return run
    }

    func memoryFootprint() -> UInt64? {
        24 * 1024 * 1024
    }
}

/// A self-test that has already finished.
final class PreviewSelfTestRun: SelfTestRunProtocol {
    private let report: SelfTestReport

    init(report: SelfTestReport) {
        self.report = report
    }

    func cancel() {}
    func id() -> UInt64 { 1 }
    func isCancelled() -> Bool { false }
    func wait() async throws -> SelfTestReport { report }
}

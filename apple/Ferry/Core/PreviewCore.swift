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

    // MARK: Locations and vaults

    let vaultNotices: [VaultNotice] = [
        VaultNotice(
            code: "vault.unaudited", level: .caution, title: "Unaudited: keep a second copy",
            text: "Ferry's vault code has not been independently audited. Keep a second copy "
                + "of anything in a vault that Ferry creates or writes to."),
        VaultNotice(
            code: "vault.format.shape-visible", level: .information,
            title: "Sizes and structure are visible",
            text: "File sizes and the shape of the folder tree can be read from the encrypted "
                + "vault. Names and contents cannot."),
    ]

    func locations() async throws -> [LocationRecord] {
        [
            PreviewData.location(id: 1, name: "On My iPhone", kind: .device, path: "/Documents"),
            PreviewData.location(id: 2, name: "NAS", kind: .remote, path: "home/files", connection: 1),
            PreviewData.location(id: 3, name: "Papers", kind: .vault, path: "", vault: 1),
        ]
    }

    func vaults() async throws -> [VaultStatus] {
        [PreviewData.vault(id: 1, name: "Papers", storage: 2, inside: 3, unlocked: false)]
    }

    func createVault(request: VaultCreateRequest) async throws -> VaultStatus {
        PreviewData.vault(
            id: 2, name: request.name, storage: request.locationId, inside: 4, unlocked: true)
    }

    func unlockVault(id: Int64, password: String?) async throws -> VaultStatus {
        PreviewData.vault(id: id, name: "Papers", storage: 2, inside: 3, unlocked: true)
    }

    func lockVault(id: Int64) async throws -> Bool { true }

    // MARK: Browse

    func browse(request: BrowseRequest) async throws -> BrowsePage {
        let items = [
            PreviewData.item(request, name: "Taxes", folder: true),
            PreviewData.item(request, name: "Passport.pdf", size: 1_482_113),
            PreviewData.item(request, name: "Lease 2026.pdf", size: 310_400),
            PreviewData.item(request, name: "Garden.heic", size: 2_904_112),
        ]
        return BrowsePage(
            locationId: request.locationId, path: request.path, items: items,
            total: UInt32(items.count), offset: 0, nextOffset: nil, hiddenCount: 1,
            listedMs: PreviewData.now, fromCache: false, refreshing: false, refreshError: nil,
            view: FolderViewResolved(
                view: .list, sort: BrowseSort(key: .name, descending: false, foldersFirst: true),
                iconSize: .medium, showHidden: false))
    }
}

/// Records for previews, with everything a screen does not look at filled in.
enum PreviewData {
    /// 2026-12-22 12:00 UTC, so that previews do not change by the day.
    static let now: Int64 = 1_797_940_800_000

    static func location(
        id: Int64, name: String, kind: LocationKind, path: String, connection: Int64? = nil,
        vault: Int64? = nil
    ) -> LocationRecord {
        LocationRecord(
            id: id, name: name, kind: kind, connectionId: connection, path: path, vaultId: vault,
            hasBookmark: false, abilities: nil, probedMs: nil, createdMs: now, updatedMs: now)
    }

    static func vault(id: Int64, name: String, storage: Int64, inside: Int64, unlocked: Bool)
        -> VaultStatus
    {
        VaultStatus(
            vault: VaultRecord(
                id: id, name: name, storageLocationId: storage, locationId: inside,
                lockAfterSecs: nil, keepPassword: false, unattended: false, createdMs: now,
                updatedMs: now),
            unlocked: unlocked, cipher: unlocked ? .aesGcm : nil, vaultUuid: nil, abilities: nil,
            idleSecs: unlocked ? 0 : nil, lockAfterSecs: 600, unaudited: true)
    }

    static func item(
        _ request: BrowseRequest, name: String, folder: Bool = false, size: UInt64? = nil
    ) -> BrowseItem {
        let ext = folder ? "" : (name.split(separator: ".").last.map { $0.lowercased() } ?? "")
        return BrowseItem(
            locationId: request.locationId,
            path: request.path.isEmpty ? name : request.path + "/" + name, name: name,
            kind: folder ? .folder : .file, size: size, modifiedMs: now, version: nil,
            storeId: nil, hidden: false, readOnly: false, extension: ext, mark: nil, source: nil)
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

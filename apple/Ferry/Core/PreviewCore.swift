#if DEBUG
    import FerryCore
    import Foundation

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
        /// Connections, locations, vaults and settings (`PreviewCore+Setup.swift`).
        let setup: PreviewSetup
        /// The files, jobs and events behind Browse (PreviewWorld.swift).
        let world = PreviewWorld()
        /// The syncs, their runs, conflicts and trash (PreviewSyncs.swift).
        let syncWorld = PreviewSyncs()
        /// What is due, standings, notices and the log (`PreviewCore+Background.swift`).
        let background = PreviewBackground()
        /// Repositories and the sample GitHub (PreviewGit.swift).
        let git = PreviewGit()
        /// The backup, and the one sample file there is (PreviewBackup.swift).
        let backup = PreviewBackup()
        private var hub: EventHub { world.hub }

        init(
            build: BuildInfo = BuildInfo(version: "0.2.0-beta.1", build: "412", commit: "a1b2c3d"),
            startError: FerryError? = nil,
            report: SelfTestReport? = nil,
            setup: PreviewSetup = PreviewSetup()
        ) {
            self.build = build
            self.setup = setup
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
                            check: .platformStores, failure: nil,
                            note: "none provided, iCloud: 1 folder(s) listed, 4 item(s)", millis: 1),
                    ],
                    passed: true,
                    millis: 10
                )
            Self.applyLaunchStandings(to: background)
            if setup.scenario == .git { git.seed(setup: setup, world: world) }
            if setup.scenario == .ssh { world.seedComputers() }
        }

        /// `-FerryPreviewStandings late`: the sample's first sync is
        /// overdue with nothing to blame but iOS, its fifth waits because
        /// Tailscale is off, and a wake has one sync due. The states a
        /// simulator cannot be made to reach by waiting.
        private static func applyLaunchStandings(to background: PreviewBackground) {
            guard LaunchArguments.string("FerryPreviewStandings") == "late" else { return }
            let now = PreviewSyncs.now
            func standing(_ id: Int64, _ state: StandingState, overdue: Bool, waitingFor: String?) -> SyncStanding {
                SyncStanding(
                    syncId: id, state: state, trigger: .scheduled, owedSinceMs: now - 9 * 3_600_000,
                    overdueAtMs: now - 3 * 3_600_000, overdue: overdue,
                    overdueNotice: "overdue.sync:\(id):owed:\(now - 9 * 3_600_000)", waitingFor: waitingFor,
                    retryAtMs: nil, nextRunMs: now + 15 * 3_600_000, runsInBackground: true, foregroundReason: nil)
            }
            background.change { state in
                state.standings[1] = standing(1, .overdue, overdue: true, waitingFor: nil)
                state.standings[5] = standing(5, .waiting, overdue: false, waitingFor: "tailscale_off:target")
                state.due = [1]
                state.nextWakeMs = Int64(Date().timeIntervalSince1970 * 1000) + 3_600_000
                state.wantsNetwork = true
            }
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

        // MARK: Browse

        func browse(request: BrowseRequest) async throws -> BrowsePage {
            if setup.read({ state in
                state.locations.contains { $0.id == request.locationId && $0.waitsToBePicked }
            }) {
                throw PreviewSetup.error(.unreachable, BackupCode.notPicked)
            }
            return try await files.browse(request)
        }
    }

    /// Records for previews, with everything a screen does not look at filled in.
    enum PreviewData {
        /// 2026-12-22 12:00 UTC, so that previews do not change by the day.
        static let now: Int64 = 1_797_940_800_000

        /// Ferry's own folder, named as this kind of device names it.
        static var deviceFolder: String { DeviceFolderName.own }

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
#endif

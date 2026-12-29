import AppIntents
import FerryCore
import Foundation
import Synchronization
import Testing

@testable import Ferry

// MARK: The system's transfer session

/// A transfer backend that takes requests and does nothing until a test
/// says what happened: where `URLSession` would be.
final class FakeTransferBackend: TransferBackend {
    struct Started: Equatable {
        var id: Int64
        var upload: Bool
        var method: String
        var url: String
        var headers: [String]
        var allowsExpensive: Bool
    }

    private let state = Mutex<(started: [Started], held: Set<Int64>, cancelled: [Int64], refuse: Bool)>(
        ([], [], [], false))

    var started: [Started] { state.withLock { $0.started } }
    var cancelled: [Int64] { state.withLock { $0.cancelled } }
    func refuse() { state.withLock { $0.refuse = true } }
    func drop(_ id: Int64) { state.withLock { _ = $0.held.remove(id) } }

    func start(_ request: SystemTransferRequest, allowsExpensive: Bool) throws {
        try state.withLock { state in
            if state.refuse { throw NSError(domain: NSURLErrorDomain, code: NSURLErrorBadURL) }
            state.started.append(
                Started(
                    id: request.transferId, upload: request.upload, method: request.method, url: request.url,
                    headers: request.headers.map { "\($0.name): \($0.value)" }, allowsExpensive: allowsExpensive))
            state.held.insert(request.transferId)
        }
    }

    func cancel(transferId: Int64) { state.withLock { $0.cancelled.append(transferId) } }
    func heldTransfers() async -> Set<Int64> { state.withLock { $0.held } }
}

/// Remembers what the core was told.
final class RecordingSink: TransferSink {
    private let state = Mutex<
        (progress: [(Int64, UInt64)], finished: [(Int64, SystemTransferOutcome)], live: [SystemTransferRecord])
    >(
        ([], [], []))

    var progress: [UInt64] { state.withLock { $0.progress.map(\.1) } }
    var finished: [(Int64, SystemTransferOutcome)] { state.withLock { $0.finished } }
    func believe(_ records: [SystemTransferRecord]) { state.withLock { $0.live = records } }

    func progress(transferId: Int64, bytesDone: UInt64) async {
        state.withLock { $0.progress.append((transferId, bytesDone)) }
    }

    func finished(transferId: Int64, outcome: SystemTransferOutcome) async {
        state.withLock { $0.finished.append((transferId, outcome)) }
    }

    func live() async -> [SystemTransferRecord] { state.withLock { $0.live } }
}

@Suite("System transfers: what Ferry tells the core, once and in order")
struct TransferCoordinatorTests {
    let backend = FakeTransferBackend()
    let sink = RecordingSink()
    let staging = FileManager.default.temporaryDirectory.appending(path: "staging-\(UUID().uuidString)")

    func coordinator(onMobileData: Bool = false) -> TransferCoordinator {
        TransferCoordinator(backend: backend, sink: sink, staging: staging, onMobileData: { onMobileData })
    }

    static func request(_ id: Int64, upload: Bool = true) -> SystemTransferRequest {
        SystemTransferRequest(
            transferId: id, syncId: 1, upload: upload, method: upload ? "PUT" : "GET",
            url: "https://bucket.example/key?X-Amz-Signature=secret",
            headers: [HttpHeader(name: "x-amz-meta-mtime", value: "1700000000")],
            localPath: upload ? "/tmp/a.txt" : nil, name: "a.txt", size: 100, goodUntilMs: 0)
    }

    static func record(_ id: Int64) -> SystemTransferRecord {
        SystemTransferRecord(
            id: id, syncId: 1, pairId: 1, path: "a.txt", upload: true, size: 100, bytesDone: 0, state: .handed,
            errorCode: nil, goodUntilMs: 0, createdMs: 0, finishedMs: nil)
    }

    @Test("A request is given to the system exactly as the core made it")
    func begin() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(7))
        let started = try #require(backend.started.first)
        #expect(started.id == 7 && started.method == "PUT")
        #expect(started.url == "https://bucket.example/key?X-Amz-Signature=secret")
        #expect(started.headers == ["x-amz-meta-mtime: 1700000000"])
        #expect(!started.allowsExpensive, "handed over on Wi-Fi, it does not move to mobile data")
    }

    @Test("Handed over on mobile data, a transfer may use it")
    func expensive() async throws {
        try await coordinator(onMobileData: true).begin(request: Self.request(7))
        #expect(backend.started.first?.allowsExpensive == true)
    }

    @Test("A request the system will not take is an error to the core, with no address in its words")
    func refused() async {
        backend.refuse()
        do {
            try await coordinator().begin(request: Self.request(7))
            Issue.record("the refusal was not told")
        } catch {
            let detail = FerryError.from(error).detail()
            #expect(detail.code == "transfers.system.not_taken")
            let words = detail.message ?? ""
            #expect(!words.contains("bucket.example") && !words.contains("secret"))
        }
    }

    @Test("An end is told once, however often the system says it")
    func once() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(7))
        coordinator.completed(transferId: 7, status: 200, error: nil)
        coordinator.completed(transferId: 7, status: 200, error: nil)
        await coordinator.quiet()
        #expect(sink.finished.count == 1)
        #expect(sink.finished.first?.1.httpStatus == 200)
        #expect(sink.finished.first?.1.error == nil)
    }

    @Test("A refusal by the server and a failure with no answer are told as they were")
    func failures() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(1))
        try await coordinator.begin(request: Self.request(2))
        coordinator.completed(transferId: 1, status: 403, error: nil)
        coordinator.completed(
            transferId: 2, status: nil,
            error: TransferCoordinator.words(for: NSError(domain: NSURLErrorDomain, code: NSURLErrorTimedOut)))
        await coordinator.quiet()
        let byId = Dictionary(sink.finished.map { ($0.0, $0.1) }, uniquingKeysWith: { first, _ in first })
        #expect(byId[1]?.httpStatus == 403)
        #expect(byId[2]?.httpStatus == nil)
        #expect(byId[2]?.error?.hasPrefix("NSURLErrorDomain -1001") == true)
    }

    @Test(
        "A download is moved out of the system's temporary place before the delegate returns, and its path goes with the outcome"
    )
    func download() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(9, upload: false))
        let temporary = FileManager.default.temporaryDirectory.appending(path: "tmp-\(UUID().uuidString)")
        try Data("arrived".utf8).write(to: temporary)
        coordinator.downloaded(transferId: 9, at: temporary)
        #expect(!FileManager.default.fileExists(atPath: temporary.path), "moved, synchronously")
        coordinator.completed(transferId: 9, status: 200, error: nil)
        await coordinator.quiet()
        let path = try #require(sink.finished.first?.1.downloadedPath)
        #expect(try String(contentsOfFile: path, encoding: .utf8) == "arrived")
        try? FileManager.default.removeItem(at: staging)
    }

    @Test("What a server sends with a refusal is not the file: it is removed and no path is given")
    func refusedDownload() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(9, upload: false))
        let temporary = FileManager.default.temporaryDirectory.appending(path: "tmp-\(UUID().uuidString)")
        try Data("<Error>AccessDenied</Error>".utf8).write(to: temporary)
        coordinator.downloaded(transferId: 9, at: temporary)
        coordinator.completed(transferId: 9, status: 403, error: nil)
        await coordinator.quiet()
        #expect(sink.finished.first?.1.downloadedPath == nil)
        #expect(!FileManager.default.fileExists(atPath: staging.appending(path: "9.download").path))
    }

    @Test("Cancel returns only when the system says the task has stopped, and that end is not told to the core")
    func cancel() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(5))
        let returned = Counter()
        let cancelling = Task {
            try await coordinator.cancel(transferId: 5)
            returned.add(1)
        }
        for _ in 0..<200 where backend.cancelled.isEmpty { try await Task.sleep(for: .milliseconds(5)) }
        #expect(backend.cancelled == [5])
        try await Task.sleep(for: .milliseconds(50))
        #expect(returned.values.isEmpty, "not before the system has said so")
        coordinator.completed(
            transferId: 5, status: nil,
            error: TransferCoordinator.words(for: NSError(domain: NSURLErrorDomain, code: NSURLErrorCancelled)))
        try await cancelling.value
        #expect(returned.values == [1])
        await coordinator.quiet()
        #expect(sink.finished.isEmpty, "a cancel the core asked for is the core's to record")
    }

    @Test("Cancelling a transfer the system no longer holds returns at once")
    func cancelGone() async throws {
        let coordinator = coordinator()
        try await coordinator.cancel(transferId: 99)
        #expect(backend.cancelled.isEmpty)
    }

    @Test("Progress is told at most once a second, and always at the end")
    func progress() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(3))
        coordinator.moved(transferId: 3, bytes: 10, of: 100)
        coordinator.moved(transferId: 3, bytes: 20, of: 100)
        coordinator.moved(transferId: 3, bytes: 30, of: 100)
        coordinator.moved(transferId: 3, bytes: 100, of: 100)
        for _ in 0..<200 where sink.progress.count < 2 { try await Task.sleep(for: .milliseconds(5)) }
        #expect(sink.progress.sorted() == [10, 100])
    }

    @Test(
        "After a launch, a transfer the core believes is with the system and the system does not hold is told as lost, once"
    )
    func reconcile() async throws {
        let coordinator = coordinator()
        try await coordinator.begin(request: Self.request(1))
        try await coordinator.begin(request: Self.request(2))
        backend.drop(2)
        sink.believe([Self.record(1), Self.record(2)])
        #expect(await coordinator.reconcile() == 1)
        #expect(sink.finished.map(\.0) == [2])
        let outcome = try #require(sink.finished.first?.1)
        #expect(outcome.httpStatus == nil && outcome.error == nil && outcome.downloadedPath == nil)
        #expect(await coordinator.reconcile() == 0, "not told twice")
    }
}

// MARK: Shortcuts

@Suite("Shortcuts actions, against the stand-in core", .serialized)
@MainActor
struct IntentTests {
    private func ran(
        _ result: String?, files: UInt64 = 0, cutOff: Bool = false, approval: Bool = false, detail: String? = nil
    )
        -> WakeEntry
    {
        var entry = WakeEntry(source: .shortcut, startedMs: 0, endedMs: 10)
        entry.ran = [
            WakeEntry.Ran(
                syncId: 1, name: "Notes", trigger: "automation", result: result, detail: detail,
                errorCode: result == "failed" ? "store.unreachable" : nil, cutOff: cutOff, needsApproval: approval,
                files: files, bytes: 0, conflicts: 0)
        ]
        return entry
    }

    @Test("Sync Now's result can be branched on: ran, nothing to do, waiting with its reason, needs approval, failed")
    func outcomes() {
        func summary(_ entry: WakeEntry) -> RunSummary { IntentActions.runSummary(of: entry, syncId: 1, name: "Notes") }
        #expect(summary(ran("done", files: 4)).outcome == .ran)
        #expect(summary(ran("done", files: 4)).files == 4)
        #expect(summary(ran("done")).outcome == .nothingToDo)
        #expect(summary(ran("done_with_issues")).outcome == .ran)
        #expect(summary(ran("done_with_issues")).hadIssues)
        let waiting = summary(ran("waiting", detail: "locked:3"))
        #expect(waiting.outcome == .waiting && waiting.reason == "locked:3")
        #expect(summary(ran("stopped_by_guard", detail: "first_run")).outcome == .needsApproval)
        let failed = summary(ran("failed"))
        #expect(failed.outcome == .failed && failed.reason == "store.unreachable")
        let cut = summary(ran(nil, cutOff: true))
        #expect(cut.outcome == .waiting && cut.reason == "out_of_time")

        var held = WakeEntry(source: .shortcut, startedMs: 0, endedMs: 1)
        held.waiting = [WakeEntry.Waiting(syncId: 1, name: "Notes", reason: "tailscale_off:target", retryAtMs: nil)]
        #expect(summary(held).outcome == .waiting)
        #expect(summary(held).sentence.contains("Tailscale is off"))
        var broken = WakeEntry(source: .shortcut, startedMs: 0, endedMs: 1)
        broken.failure = "sync.off"
        #expect(summary(broken).outcome == .failed && summary(broken).reason == "sync.off")
        for kind in RunOutcomeKind.allCases {
            #expect(SyncOutcomeValue.caseDisplayRepresentations[SyncOutcomeValue(kind)] != nil)
        }
    }

    @Test("Sync Everything Due counts what ran, waited, failed and stopped to ask")
    func due() {
        var entry = WakeEntry(source: .shortcut, startedMs: 0, endedMs: 1)
        #expect(IntentActions.dueSummary(of: entry).sentence == "Nothing was due.")
        entry.ran = ran("done", files: 1).ran + ran("failed").ran + ran("stopped_by_guard").ran
        entry.waiting = [WakeEntry.Waiting(syncId: 2, name: "Photos", reason: "offline", retryAtMs: nil)]
        let summary = IntentActions.dueSummary(of: entry)
        #expect(summary == DueSummary(ran: 1, waiting: 1, failed: 1, needApproval: 1))
        #expect(summary.sentence == "1 sync ran, 1 sync had to wait, 1 sync waiting for approval, 1 sync failed.")
    }

    @Test("Sync Now's perform runs that one sync as an automation and returns how it ended")
    func runSync() async throws {
        let rig = WakeRig()
        IntentHost.standIn(rig.parts)
        defer { IntentHost.standIn(nil) }
        let result = try await RunSyncIntent(sync: SyncEntity(id: 1, name: "Notes")).perform()
        let value = try #require(result.value)
        #expect(value.name == "Notes")
        #expect([SyncOutcomeValue.ran, .nothingToDo].contains(value.outcome))
        #expect(!value.summary.isEmpty)
        let request = try #require(rig.core.background.read { $0.requests.last })
        #expect(request.syncId == 1 && request.wake == .automation)
        #expect(rig.log.entries().last?.source == .shortcut, "it is in the history of background runs")
    }

    @Test("Sync Everything Due's perform runs what is due and counts it")
    func runDue() async throws {
        let rig = WakeRig()
        rig.core.background.change { $0.due = [1] }
        IntentHost.standIn(rig.parts)
        defer { IntentHost.standIn(nil) }
        let result = try await RunDueSyncsIntent().perform()
        #expect(result.value?.ran == 1)
        let request = try #require(rig.core.background.read { $0.requests.last })
        #expect(request.syncId == nil && request.wake == .automation)
    }

    @Test("Get Sync Status says the state its row shows, with no file name")
    func status() async throws {
        let rig = WakeRig()
        IntentHost.standIn(rig.parts)
        defer { IntentHost.standIn(nil) }
        let approval = try await GetSyncStatusIntent(sync: SyncEntity(id: 4, name: "Documents")).perform()
        #expect(approval.value?.state == "needs_approval")
        let off = try await GetSyncStatusIntent(sync: SyncEntity(id: 7, name: "Old archive")).perform()
        #expect(off.value?.state == "off")
        let fine = try await GetSyncStatusIntent(sync: SyncEntity(id: 1, name: "Notes")).perform()
        #expect(fine.value?.name == "Notes")
        #expect(fine.value?.lastRun != nil)
        await #expect(throws: IntentFailure.self) {
            _ = try await GetSyncStatusIntent(sync: SyncEntity(id: 999, name: "Gone")).perform()
        }
    }

    @Test("The pickers list the syncs and the vaults, and no favourite inside a vault")
    func pickers() async throws {
        let rig = WakeRig()
        IntentHost.standIn(rig.parts)
        defer { IntentHost.standIn(nil) }
        let syncs = try await SyncEntityQuery().suggestedEntities()
        #expect(syncs.map(\.name).contains("Notes") && syncs.count == 7)
        #expect(try await SyncEntityQuery().entities(for: [1]).map(\.name) == ["Notes"])
        let vaults = try await VaultEntityQuery().suggestedEntities()
        #expect(!vaults.isEmpty)
        let vaultLocations = Set(try await rig.core.locations().filter { $0.kind == .vault }.map { Int($0.id) })
        let favourites = try await FavouriteEntityQuery().suggestedEntities()
        #expect(favourites.allSatisfy { !vaultLocations.contains($0.locationId) })
    }

    @Test("Lock Vault and Lock All Vaults lock, and say so")
    func vaults() async throws {
        let rig = WakeRig()
        IntentHost.standIn(rig.parts)
        defer { IntentHost.standIn(nil) }
        let open = try await rig.core.vaults().filter(\.unlocked)
        let first = try #require(open.first, "the sample has an unlocked vault")
        _ = try await LockVaultIntent(vault: VaultEntity(id: Int(first.vault.id), name: first.vault.name)).perform()
        #expect(try await rig.core.vaults().first { $0.vault.id == first.vault.id }?.unlocked == false)
        let all = try await LockAllVaultsIntent().perform()
        #expect(all.value == open.count - 1)
        #expect(try await rig.core.vaults().allSatisfy { !$0.unlocked })
    }

    @Test("Save to Ferry puts the files in the inbox, addressed to the favourite")
    func save() async throws {
        let rig = WakeRig()
        let container = FileManager.default.temporaryDirectory.appending(path: "group-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: container, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: container) }
        let favourite = try #require(try await rig.core.favourites().first { $0.isFolder })
        let saved = try await IntentActions.save(
            files: [("note.txt", Data("hello".utf8)), ("b.txt", Data("b".utf8))], to: favourite, core: rig.core,
            container: container)
        #expect(saved == 2)
        // Filed at once when the core took them; otherwise still in the
        // inbox with its destination. Either way nothing is lost.
        let left = ShareInbox.parcels(in: container)
        if let parcel = left.first {
            #expect(parcel.manifest.destination?.locationId == favourite.locationId)
            #expect(parcel.files.count == 2)
        }
    }

    @Test("The App Shortcuts offered are the ones that need no setting up")
    func shortcuts() {
        #expect(FerryShortcuts.appShortcuts.count == 4)
        #expect(RunSyncIntent.supportedModes == .background)
        #expect(UnlockVaultIntent.supportedModes == .foreground(.immediate))
        #expect(OpenFolderIntent.supportedModes == .foreground(.immediate))
    }
}

// MARK: The Live Activity

@Suite("The Live Activity of a running sync")
@MainActor
struct SyncActivityTests {
    private func rig() -> (PreviewCore, RecordingActivities, SyncActivityCentre) {
        let core = SyncFixture.core()
        let presenter = RecordingActivities()
        return (core, presenter, SyncActivityCentre(core: core, presenter: presenter))
    }

    private let counts = RunCounts(
        filesToTarget: 3, filesToHub: 1, trashed: 0, renamed: 0, conflicts: 2, skipped: 0, failed: 0,
        bytesToTarget: 10, bytesToHub: 5)

    @Test("A run somebody started gets an activity; it ends with how the run ended")
    func manual() async {
        let (_, presenter, centre) = rig()
        await centre.take(.syncRunStarted(runId: 50, syncId: 1, trigger: .manual))
        #expect(presenter.all.count == 1)
        #expect(presenter.all.first?.name == "Notes")
        #expect(presenter.all.first?.states.first?.phase == .checking)
        await centre.take(.syncRunFinished(runId: 50, syncId: 1, result: .done, counts: counts))
        let shown = presenter.all.first
        #expect(shown?.ended == true)
        #expect(shown?.states.last?.phase == .done)
        #expect(shown?.states.last?.filesDone == 4)
        #expect(shown?.keptFor == .seconds(300))
        #expect(await centre.showing.isEmpty)
    }

    @Test("A scheduled run in the background gets none")
    func scheduled() async {
        let (_, presenter, centre) = rig()
        await centre.take(.syncRunStarted(runId: 51, syncId: 1, trigger: .scheduled))
        await centre.take(.syncRunFinished(runId: 51, syncId: 1, result: .done, counts: counts))
        #expect(presenter.all.isEmpty)
    }

    @Test("When Live Activities are off the run goes on without one")
    func refused() async {
        let (_, presenter, centre) = rig()
        presenter.refuse(true)
        await centre.take(.syncRunStarted(runId: 52, syncId: 1, trigger: .manual))
        await centre.take(.syncRunFinished(runId: 52, syncId: 1, result: .done, counts: counts))
        #expect(presenter.all.isEmpty)
    }

    @Test("Every end is said honestly: waiting and for what, stopped to ask, stopped, failed")
    func ends() {
        func run(_ result: RunResult, detail: String? = nil, code: String? = nil) -> RunRecord {
            RunRecord(
                id: 1, syncId: 1, trigger: .manual, startedMs: 0, endedMs: 5, result: result, detail: detail,
                errorCode: code, counts: counts, itemsPruned: false)
        }
        let waiting = SyncActivityState.ended(result: .waiting, counts: counts, last: run(.waiting, detail: "offline"))
        #expect(waiting.phase == .waiting && waiting.detail == "Waiting for a network")
        #expect(SyncActivityState.ended(result: .stoppedByGuard, counts: counts, last: nil).phase == .needsApproval)
        #expect(
            SyncActivityState.ended(result: .failed, counts: counts, last: run(.failed, code: "cancelled")).phase
                == .stopped)
        let failed = SyncActivityState.ended(result: .failed, counts: counts, last: run(.failed, code: "store.x"))
        #expect(failed.phase == .failed && !failed.detail.isEmpty)
        #expect(SyncActivityState.ended(result: .doneWithIssues, counts: counts, last: nil).phase == .doneWithIssues)
        #expect(SyncActivityState.keptFor(failed) == .seconds(3600))
        #expect(SyncActivityState.gone(last: nil).phase == .stopped)
    }

    @Test("Never stale: at launch an activity whose run is gone is ended with what the history says")
    func gone() async throws {
        let (core, presenter, centre) = rig()
        // Sync 1 is not running; sync 2 is started here and still going, for
        // as long as a slow computer takes to look (2026-12-28).
        core.syncWorld.pace = .seconds(60)
        let running = try await core.startSync(id: 2, trigger: .manual)
        defer { running.cancel() }
        _ = presenter.leave(syncId: 1, name: "Notes", state: .init(phase: .copying, filesDone: 2, filesTotal: 9))
        _ = presenter.leave(syncId: 2, name: "Photos to NAS", state: .init(phase: .copying))
        await centre.endGone()
        let byName = Dictionary(presenter.all.map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })
        #expect(byName["Notes"]?.ended == true)
        #expect(byName["Notes"]?.states.last?.phase.isRunning == false)
        #expect(byName["Photos to NAS"]?.ended == false, "a run still going keeps its activity")
        #expect(await centre.showing.keys.sorted() == [2])
    }

    @Test("The Lock Screen's words: counts while copying, a plain end, and an honest line when Ferry has gone quiet")
    func words() {
        typealias State = SyncActivityAttributes.ContentState
        let copying = SyncActivityWords(
            state: State(phase: .copying, filesDone: 12, filesTotal: 40, fraction: 0.3), isStale: false)
        #expect(copying.line == "Copying 12 of 40 files" && copying.count == "12 of 40" && copying.short == "30%")
        #expect(copying.canStop && copying.showsProgress)
        let stale = SyncActivityWords(state: State(phase: .copying, filesDone: 12, filesTotal: 40), isStale: true)
        #expect(stale.line.contains("stopped reporting"))
        #expect(!stale.canStop, "there may be nothing left to stop")
        let done = SyncActivityWords(state: State(phase: .done, filesDone: 1, filesTotal: 1), isStale: false)
        #expect(done.line == "Done: 1 file" && !done.canStop)
        #expect(SyncActivityWords(state: State(phase: .done), isStale: false).line == "Already up to date")
        let waiting = SyncActivityWords(state: State(phase: .waiting, detail: "Waiting for Wi-Fi"), isStale: true)
        #expect(waiting.line == "Waiting for Wi-Fi", "an end is an end, stale or not")
        #expect(SyncActivityAttributes(syncId: 3, name: "x").link.absoluteString == "ferry://sync/3")
    }
}

// MARK: Tailscale, links, comparison, names

@Suite("Tailscale by arithmetic")
struct TailnetTests {
    @Test("Addresses in Tailscale's two ranges, and no others")
    func ranges() {
        for inside in [
            "100.64.0.1", "100.100.100.100", "100.127.255.254", "fd7a:115c:a1e0::1", "fd7a:115c:a1e0:ab12::5%utun3",
        ] {
            #expect(Tailnet.isTailnet(address: inside), "\(inside)")
        }
        for outside in ["100.63.255.255", "100.128.0.1", "10.0.0.1", "192.168.1.5", "fd7a:115c:a1e1::1", "fe80::1", ""]
        {
            #expect(!Tailnet.isTailnet(address: outside), "\(outside)")
        }
    }

    @Test("A server is on the tailnet by its address or its name, however it was typed")
    func hosts() {
        for host in [
            "nas.tail1a2b3.ts.net", "NAS.Tail1a2b3.TS.NET.", "100.101.102.103", "100.101.102.103:445",
            "https://nas.tail1a2b3.ts.net:8443/dav/", "[fd7a:115c:a1e0::9]:443", "smb://sam@nas.tail1a2b3.ts.net/home",
        ] {
            #expect(Tailnet.isTailnet(host: host), "\(host)")
        }
        for host in ["nas.local", "example.com", "ts.net.example.com", "192.168.1.20", "notts.net", ""] {
            #expect(!Tailnet.isTailnet(host: host), "\(host)")
        }
    }

    @Test("Only a VPN interface's addresses are reported: never the mobile interface's, which carriers number alike")
    func vpnOnly() {
        let all = [
            InterfaceAddress(interface: "en0", address: "192.168.1.5", isUp: true),
            InterfaceAddress(interface: "pdp_ip0", address: "100.72.3.4", isUp: true),
            InterfaceAddress(interface: "utun4", address: "100.101.102.103", isUp: true),
            InterfaceAddress(interface: "utun4", address: "fd7a:115c:a1e0::9", isUp: true),
            InterfaceAddress(interface: "utun0", address: "fe80::1%utun0", isUp: true),
            InterfaceAddress(interface: "utun5", address: "100.99.1.1", isUp: false),
            InterfaceAddress(interface: "ipsec0", address: "10.8.0.2", isUp: true),
        ]
        #expect(VPNAddresses.pick(from: all) == ["100.101.102.103", "fd7a:115c:a1e0::9", "10.8.0.2"])
        #expect(!VPNAddresses.isVPN(interface: "pdp_ip0") && !VPNAddresses.isVPN(interface: "en0"))
    }

    @Test("Tailscale is up when a reported address is a tailnet one; unknown before anything was reported")
    func up() {
        func environment(_ addresses: [String]) -> DeviceEnvironment {
            DeviceEnvironment(
                network: .wifi, wifiName: nil, onPower: true, lowPowerMode: false, tailscaleAddresses: addresses,
                freeSpaceBytes: nil)
        }
        #expect(Tailnet.isUp(nil) == nil)
        #expect(Tailnet.isUp(environment([])) == false)
        #expect(Tailnet.isUp(environment(["10.8.0.2"])) == false, "another VPN is not Tailscale")
        #expect(Tailnet.isUp(environment(["10.8.0.2", "100.101.102.103"])) == true)
    }

    @Test("A connection is marked by how it uses the tailnet, and says Tailscale is off in those words")
    func use() {
        func smb(_ host: String, away: String? = nil) -> ConnectionSettings {
            .smb(
                smb: SmbSettings(
                    host: host, awayHost: away, port: 445, share: "home", user: "sam", domain: nil, signIn: .account))
        }
        #expect(TailnetUse(smb("nas.local")) == .none)
        #expect(TailnetUse(smb("nas.local", away: "nas.tail1.ts.net")) == .away)
        #expect(TailnetUse(smb("100.101.102.103")) == .only)
        #expect(TailnetUse.only.mark(up: false) == "Tailscale is off")
        #expect(TailnetUse.only.mark(up: true) == "Over Tailscale")
        #expect(TailnetUse.only.mark(up: nil) == "Over Tailscale", "nothing is said to be off on a guess")
        #expect(TailnetUse.away.mark(up: false) == "Tailscale when away")
        #expect(TailnetUse.none.mark(up: false) == nil)
        #expect(TailscaleSection.words(.only, up: false).hasPrefix("Tailscale is off."))
        #expect(TailscaleApp.url.scheme == "tailscale")
    }
}

@Suite("Links, the line comparison, and the device's own folder")
struct SmallThingsTests {
    @Test("A link only navigates: a sync, a folder, and asking before a run")
    func links() throws {
        func go(_ text: String) -> AppDestination? { URL(string: text).flatMap(FerryLink.destination(for:)) }
        #expect(go("ferry://sync/12") == .sync(12))
        #expect(go("ferry://sync/12/run") == .askToRun(12))
        #expect(go("ferry://sync") == .syncs)
        #expect(go("ferry://open?location=3&path=Notes/2026") == .folder(locationId: 3, path: "Notes/2026"))
        #expect(go("ferry://open?location=3") == .folder(locationId: 3, path: ""))
        #expect(go("ferry://open?location=3&path=../../etc") == nil, "a path that climbs is refused")
        #expect(go("ferry://open?path=Notes") == nil)
        #expect(go("ferry://sync/12/delete") == nil)
        #expect(go("ferry://import#abc") == nil)
        #expect(go("https://sync/12") == nil)
    }

    @Test("The core's comparison maps onto the screen's lines: left is the hub's version")
    func comparison() {
        let found = compareText(
            left: "one\ntwo\nthree\n", right: "one\n2\nthree\nfour\n", contextLines: LineComparison.wholeFile)
        let comparison = LineComparison(found)
        #expect(comparison.answer == .compared && !comparison.isIdentical)
        #expect(comparison.lines.map(\.kind) == [.same, .onlyInHub, .onlyInTarget, .same, .onlyInTarget])
        #expect(comparison.lines.map(\.text) == ["one", "two", "2", "three", "four"])
        #expect(comparison.lines[1].hubNumber == 2 && comparison.lines[1].targetNumber == nil)
        #expect(comparison.lines[4].targetNumber == 4)
        #expect(comparison.lines.map(\.id) == [0, 1, 2, 3, 4])
        #expect(comparison.onlyInHub == 1 && comparison.onlyInTarget == 2)

        let same = LineComparison(compareText(left: "a\nb\n", right: "a\nb\n", contextLines: LineComparison.wholeFile))
        #expect(same.isIdentical && !same.onlyLineEndings)
        let endings = LineComparison(
            compareText(left: "a\r\nb\r\n", right: "a\nb\n", contextLines: LineComparison.wholeFile))
        #expect(endings.onlyLineEndings)
    }

    @Test("Not text and too large are answers, not failures")
    func answers() {
        // Two strings are always text; only files can fail to be.
        let binary = LineComparison(
            TextComparison(
                status: .notText, leftLines: 0, rightLines: 0, added: 0, removed: 0, onlyLineEndings: false,
                coarse: false, hunks: []))
        #expect(binary.answer == .notText && binary.lines.isEmpty && !binary.isIdentical)
        let large = LineComparison(
            TextComparison(
                status: .tooLarge, leftLines: 0, rightLines: 0, added: 0, removed: 0, onlyLineEndings: false,
                coarse: false, hunks: []))
        #expect(large.answer == .tooLarge && large.lines.isEmpty)
    }

    @Test(
        "Ferry's own folder is named as this kind of device names it, and a stored name from the other kind is put right"
    )
    func deviceFolder() {
        #expect(DeviceFolderName.name(pad: true) == "On My iPad")
        #expect(DeviceFolderName.name(pad: false) == "On My iPhone")
        #expect(DeviceFolderName.corrected("On My iPhone", pad: true) == "Ferry on My iPad")
        #expect(DeviceFolderName.corrected("On My iPad", pad: false) == "Ferry on My iPhone")
        #expect(DeviceFolderName.corrected("Ferry on My iPad", pad: true) == nil)
        #expect(DeviceFolderName.corrected("My files", pad: true) == nil, "a name the person chose is left")
        #expect(DeviceFolderName.fitted("under On My iPhone, and", pad: true) == "under On My iPad, and")
        #expect(DeviceFolderName.fitted("under On My iPhone", pad: false) == "under On My iPhone")
    }

    @Test("On an iPad the handbook says On My iPad")
    func handbook() throws {
        let pad = HandbookLibrary(bundle: .main, pad: true)
        let phone = HandbookLibrary(bundle: .main, pad: false)
        let page = try #require(pad.page(.connections))
        #expect(page.body.contains("On My iPad") && !page.body.contains("On My iPhone"))
        #expect(try #require(phone.page(.connections)).body.contains("On My iPhone"))
    }

    @Test("Wi-Fi name access degrades in words: Ferry cannot tell which Wi-Fi it is on")
    @MainActor
    func wifi() async {
        let access = WifiAccess.shared
        access.check()
        // Whatever the simulator says, the state is one the editor has words for.
        #expect([WifiNameAccess.notAsked, .allowed, .imprecise, .denied, .restricted].contains(access.state))
    }
}

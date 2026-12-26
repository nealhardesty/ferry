import FerryCore
import Foundation
import Testing

@testable import Ferry

/// A file handed to the system's transfer session and carried to a real S3
/// store by it (SPEC §15.5): the real core, the real `URLSession` code, the
/// local S3 container.
///
/// **Which session this proves.** A test process cannot be relaunched by
/// the system and makes many cores, so `SystemTransferService` gives it a
/// foreground-configuration session behind the same coordinator, backend
/// and delegate (`Mode.foreground`). What is proven here: the request the
/// core prepares is accepted by a real S3 server when sent exactly as
/// given, the upload-from-file task carries the bytes, the delegate tells
/// the core once, and the core verifies the arrival. What is not: the
/// background configuration itself, and a relaunch for its events.
@Suite("System transfers against a real S3 store", .serialized)
@MainActor
struct SystemTransferLiveTests {
    @Test(
        "A sync's new file is handed over, carried by the system's session, and verified by the core",
        .enabled(if: SetupStores.s3Up, "the S3 test container is not running: make stores-up"),
        .timeLimit(.minutes(3)))
    func upload() async throws {
        let core = LiveCore()
        try await core.start()
        #expect(await core.systemTransferService() != nil, "the service is attached at every start")
        let tag = String(UUID().uuidString.prefix(8)).lowercased()
        let documents = try await core.folders().documentsDir
        let root = URL(fileURLWithPath: documents).appendingPathComponent("ios-transfers-\(tag)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)

        var connectionId: Int64?
        var locations: [Int64] = []
        var syncId: Int64?
        do {
            let connection = try await core.addConnection(
                draft: ConnectionDraft(
                    name: "ios-transfers S3 \(tag)",
                    settings: .s3(
                        s3: S3Settings(
                            endpoint: "http://127.0.0.1:19000", region: "us-east-1", bucket: "ferry-test",
                            prefix: "ios-transfers-\(tag)", accessKeyId: "ferry", virtualHostStyle: false)),
                    secret: SetupStores.secret, accountId: nil))
            connectionId = connection.id
            let remote = try await core.addLocation(
                draft: LocationDraft(
                    name: "S3 \(tag)", connectionId: connection.id, path: "", bookmark: nil, createFolder: false,
                    probe: true))
            locations.append(remote.id)
            let local = try await core.addLocation(
                draft: LocationDraft(
                    name: "Local \(tag)", connectionId: nil, path: root.path, bookmark: nil, createFolder: true,
                    probe: true))
            locations.append(local.id)
            try Data("first".utf8).write(to: root.appendingPathComponent("first.txt"))

            let session = SyncsSession(core: core)
            await session.start()
            let form = SyncFormModel(core: core)
            form.name = "ios-transfers \(tag)"
            await form.setHub(local.id)
            await form.addTarget(remote.id)
            form.runsOnOpen = false
            // Whatever network the machine running the simulator is on.
            form.ownConditions = true
            form.conditions = SyncConditions(
                wifiOnly: false, wifiNames: [], charging: false, tailscale: false, notLowPower: false)
            let sync = try #require(await form.save(), "\(String(describing: form.problem))")
            syncId = sync.sync.id

            // The first run shows its plan; approved, it copies the one file.
            _ = await session.run(sync.sync.id)
            let plan = PlanPreviewModel(core: core, syncId: sync.sync.id)
            await plan.load()
            await plan.approve(through: session)
            guard case .ran(let first) = plan.ending else {
                Issue.record("the first run did not run: \(String(describing: plan.ending))")
                throw CancellationError()
            }
            #expect(first.result == .done)

            // A new file, and no run: its transfer is given to the system.
            let body = String(repeating: "carried by the system\n", count: 2000)
            try Data(body.utf8).write(to: root.appendingPathComponent("handed.txt"))
            let handed = try await core.handOverTransfers(syncId: sync.sync.id, limit: 8)
            #expect(handed.count == 1, "one new file between a device folder and S3")
            let record = try #require(handed.first)
            #expect(record.upload && record.path == "handed.txt")
            #expect(record.state == .handed, "the session took it")

            // The session carries it; the delegate tells the core; the
            // core checks that it arrived and records it.
            var ended: SystemTransferRecord?
            for _ in 0..<600 {
                let all = try await core.systemTransfers(syncId: sync.sync.id, liveOnly: false)
                if let found = all.first(where: { $0.id == record.id }), found.state != .handed,
                    found.state != .prepared
                {
                    ended = found
                    break
                }
                try await Task.sleep(for: .milliseconds(50))
            }
            let done = try #require(ended, "the transfer never ended")
            #expect(done.state == .done, "ended \(done.state) \(done.errorCode ?? "")")
            #expect(done.bytesDone == UInt64(body.utf8.count))
            #expect(try await core.systemTransfers(syncId: nil, liveOnly: true).allSatisfy { $0.id != record.id })

            // The next run finds both sides alike: nothing left to copy.
            let again = try #require(await session.run(sync.sync.id))
            #expect(again.run.result == .done)
            #expect(again.run.counts.filesToTarget == 0, "the file is already there, as the core recorded")
        } catch {
            await tidy(core, syncId, locations, connectionId, root)
            throw error
        }
        await tidy(core, syncId, locations, connectionId, root)
    }

    private func tidy(_ core: LiveCore, _ syncId: Int64?, _ locations: [Int64], _ connection: Int64?, _ root: URL) async
    {
        if let syncId { try? await core.removeSync(id: syncId, emptyTrash: true) }
        for location in locations { try? await core.removeLocation(id: location) }
        if let connection { try? await core.removeConnection(id: connection) }
        try? FileManager.default.removeItem(at: root)
    }
}

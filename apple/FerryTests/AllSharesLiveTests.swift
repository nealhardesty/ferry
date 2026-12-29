import FerryCore
import Foundation
import Testing

@testable import Ferry

/// All of an SMB server's shares in one connection (SPEC §8.11), over the
/// real core and the Samba container. Skipped, loudly, when it is not
/// running (`make stores-up`).
@Suite("All shares, against the real core and the Samba container", .serialized)
@MainActor
struct AllSharesLiveTests {
    private func folder(_ core: LiveCore, _ top: LocationRecord, _ path: String = "") async -> FolderModel {
        let model = FolderModel(
            ref: FolderRef(locationId: top.id, path: path, locationName: top.name), core: core)
        // As the screen opens it, which is when free space is read.
        await model.appear()
        return model
    }

    @Test(
        "A server is added whole, its shares are listed, one is browsed, and a sync is made and run inside it",
        .enabled(if: SetupStores.smbUp, "the SMB test container is not running: make stores-up"),
        .timeLimit(.minutes(3)))
    func wholeServer() async throws {
        let core = LiveCore()
        try await core.start()
        let session = SetupSession(core: core, services: .preview())
        await session.start()

        let form = ConnectionFormModel(session: session, kind: .smb)
        form.name = "ios-shares \(UUID().uuidString.prefix(6))"
        form.host = "127.0.0.1"
        form.port = "11445"
        form.user = "ferry"
        form.secret = SetupStores.secret
        await form.add()
        let connection = try #require(
            form.saved, "\(form.report?.summary ?? "") \(String(describing: form.problem))")
        #expect(connection.isToAllShares)
        let top = try #require(form.location)

        let folderName = "ios-shares-\(UUID().uuidString.prefix(8))"
        let documents = URL(fileURLWithPath: try await core.folders().documentsDir)
        let near = documents.appending(path: folderName)
        var syncId: Int64?
        var nearId: Int64?

        func tidy() async {
            if let syncId { try? await core.removeSync(id: syncId, emptyTrash: true) }
            if let gone = try? await core.queueDelete(locationId: top.id, paths: ["ferry/\(folderName)"]) {
                for _ in 0..<100 where await core.transferReport(id: gone.id) == nil {
                    try? await Task.sleep(for: .milliseconds(100))
                }
            }
            for location in (try? await core.locations()) ?? [] where location.connectionId == connection.id {
                try? await core.removeLocation(id: location.id)
            }
            if let nearId { try? await core.removeLocation(id: nearId) }
            try? await core.removeConnection(id: connection.id)
            try? FileManager.default.removeItem(at: near)
        }

        do {
            // The top: shares, and none the account cannot open.
            let shares = await folder(core, top)
            let names = Set(shares.items.map(\.name))
            #expect(shares.phase == .loaded)
            #expect(shares.isShareLevel)
            #expect(shares.items.allSatisfy { $0.isShare })
            #expect(names.isSuperset(of: ["ferry", "ferry-enc", "ferry-ro"]), "\(names)")
            #expect(!names.contains("ferry-locked"), "a share this account cannot open is listed")
            #expect(form.shares.contains { $0.name == "ferry-locked" }, "the server no longer offers it")
            #expect(try await core.stat(locationId: top.id, path: "ferry").share)
            do {
                _ = try await core.createFolder(locationId: top.id, path: folderName)
                Issue.record("a folder was made beside the shares")
            } catch let error as FerryError {
                #expect(error.detail().code == ShareLevel.code)
            }

            // Inside one: a folder like any other, with that share's space.
            _ = try await core.createFolder(locationId: top.id, path: "ferry/\(folderName)")
            let share = await folder(core, top, "ferry")
            #expect(share.items.contains { $0.name == folderName && !$0.isShare })
            #expect(!share.isShareLevel)
            #expect(share.freeBytes != nil, "no free space for the share")

            // A sync inside it.
            try FileManager.default.createDirectory(at: near, withIntermediateDirectories: true)
            try Data("from the phone".utf8).write(to: near.appending(path: "a.txt"))
            let hub = try await core.addLocation(
                draft: LocationDraft(
                    name: folderName, connectionId: nil, path: near.path, bookmark: nil, createFolder: false,
                    probe: true))
            nearId = hub.id
            do {
                _ = try await core.checkSyncFolders(hub: hub.id, targets: [top.id], except: nil)
                Issue.record("the top of a server was taken as a side")
            } catch let error as FerryError {
                #expect(error.detail().code == "sync.side.all-shares")
            }
            let side = try await core.addSyncFolder(
                locationId: top.id, path: "ferry/\(folderName)/Synced", createFolder: true)
            let sync = SyncFormModel(core: core)
            sync.name = folderName
            sync.reviewFirstRun = false
            sync.runsOnOpen = false
            await sync.setHub(hub.id)
            await sync.addTarget(side.id)
            let made = try #require(await sync.save(), "\(String(describing: sync.problem))")
            syncId = made.sync.id
            let syncs = SyncsSession(core: core)
            await syncs.start()
            _ = try #require(await syncs.run(made.sync.id))
            let arrived = try await core.readHead(
                locationId: top.id, path: "ferry/\(folderName)/Synced/a.txt", length: 64)
            #expect(String(decoding: arrived, as: UTF8.self) == "from the phone")

            // And so its shares can no longer be changed: the form says so,
            // and the core refuses it.
            let edit = ConnectionFormModel(session: session, editing: connection)
            #expect(edit.sharesChoice == .all)
            await edit.learnSharesUse()
            #expect(edit.sharesUse == .syncs)
            edit.sharesChoice = .one
            edit.share = "ferry"
            do {
                _ = try await core.updateConnection(id: connection.id, draft: edit.draft())
                Issue.record("the shares of a connection in use were changed")
            } catch let error as FerryError {
                #expect(error.detail().code == "connection.smb.share.in-use")
            }
        } catch {
            await tidy()
            throw error
        }
        await tidy()
        #expect(try await !core.connections().contains { $0.id == connection.id })
    }
}

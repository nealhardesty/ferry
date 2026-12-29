import FerryCore
import Foundation
import Testing

@testable import Ferry

/// An SMB connection to all of a server's shares (SPEC §8.11), over the
/// stand-in core: "Office" (location 8, connection 4) lists its shares,
/// "Workshop" (9, connection 5) will not.
@Suite("All of a server's shares")
@MainActor
struct AllSharesTests {
    private func world() async -> (PreviewCore, SetupSession) {
        let core = PreviewCore(setup: PreviewSetup(scenario: .allShares, delay: .zero))
        core.world.pace = .zero
        let session = SetupSession(core: core, services: .preview())
        await session.start()
        return (core, session)
    }

    /// A folder as its screen opens it: free space is read then.
    private func shown(_ core: PreviewCore, _ location: Int64, _ path: String = "") async -> FolderModel {
        let model = FolderModel(ref: BrowseFixture.ref(location, path), core: core)
        await model.appear()
        return model
    }

    private func smb(_ model: ConnectionFormModel) -> SmbSettings? {
        if case .smb(let smb) = model.draft().settings { return smb }
        return nil
    }

    // MARK: A vault

    @Test("New Vault does not offer a server's list of shares, even when opened from it")
    func aVaultIsNotMadeAmongShares() async throws {
        let (_, session) = await world()
        #expect(session.storageLocations.contains { $0.id == 8 })
        let model = CreateVaultModel(session: session, locationId: 8)
        await model.prepare()
        #expect(!model.locations.contains { $0.id == 8 })
        #expect(!model.locations.isEmpty)
        #expect(model.locationId != nil && model.locationId != 8)
    }

    // MARK: The form

    @Test("A new connection is to all shares, and is saved with a location of shares")
    func newIsAll() async throws {
        let (core, session) = await world()
        let model = ConnectionFormModel(session: session, kind: .smb)
        #expect(model.sharesChoice == .all)
        model.host = "nas.local"
        model.user = "sam"
        model.secret = "right"
        await model.add()
        #expect(smb(model)?.share == "")
        let top = try #require(model.location)
        let folder = await shown(core, top.id)
        #expect(folder.isShareLevel)
        #expect(!folder.items.isEmpty)
        #expect(folder.items.allSatisfy { $0.isShare })
    }

    @Test("A connection that names a share opens as One Share, unchanged")
    func existingIsOne() async throws {
        let (_, session) = await world()
        let record = try #require(
            session.connections.first {
                if case .smb(let smb) = $0.settings { return !smb.share.isEmpty }
                return false
            })
        let model = ConnectionFormModel(session: session, editing: record)
        #expect(model.sharesChoice == .one)
        #expect(model.draft().settings == record.settings)
    }

    @Test("A server that does not list its shares offers One Share, and one named is saved")
    func notListed() async {
        let (_, session) = await world()
        let model = ConnectionFormModel(session: session, kind: .smb)
        model.host = PreviewSetup.unlistedHost
        model.user = "sam"
        model.secret = "right"
        await model.runTest()
        #expect(model.report?.failure?.detail().code == ShareLevel.notListedCode)
        #expect(model.offersOneShare)
        #expect(!model.canSave)
        model.chooseOneShare()
        #expect(model.needsShare)
        #expect(!model.offersOneShare)
        model.share = "parts"
        await model.add()
        #expect(model.saved != nil)
    }

    @Test("The shares of a connection nothing uses can be changed, and its top follows")
    func changed() async throws {
        let (core, session) = await world()
        let model = ConnectionFormModel(session: session, editing: try #require(session.connection(4)))
        #expect(!model.canChangeShares, "not before it is known what uses it")
        await model.learnSharesUse()
        #expect(model.canChangeShares)
        model.sharesChoice = .one
        #expect(!model.canSave)
        model.share = "home"
        await model.save()
        #expect(model.saved != nil)
        let folder = await shown(core, 8)
        #expect(!folder.isShareLevel)
        #expect(!folder.items.contains { $0.isShare })
    }

    @Test("A sync on a folder inside a share keeps the shares as they are, with the reason")
    func inUse() async throws {
        let (core, session) = await world()
        let side = try await core.addSyncFolder(locationId: 8, path: "home/Letters", createFolder: false)
        let sync = SyncFormModel(core: core)
        sync.name = "Letters"
        await sync.setHub(1)
        await sync.addTarget(side.id)
        _ = try #require(await sync.save(), "\(String(describing: sync.problem))")
        let model = ConnectionFormModel(session: session, editing: try #require(session.connection(4)))
        await model.learnSharesUse()
        #expect(model.sharesUse == .syncs)
        #expect(!model.canChangeShares)
        #expect(model.canSave, "its name and address can still be changed")
        model.sharesChoice = .one
        model.share = "home"
        await #expect(throws: FerryError.self) { try await core.updateConnection(id: 4, draft: model.draft()) }
    }

    // MARK: Browse

    @Test("The top holds shares; nothing is made, renamed, moved, deleted, put or dragged there")
    func top() async throws {
        let (core, _) = await world()
        let folder = await shown(core, 8)
        #expect(folder.isShareLevel)
        #expect(folder.canWrite, "it is not a read-only place")
        #expect(folder.freeBytes == nil)
        let share = try #require(folder.items.first)
        #expect(FileKind(share) == .share)
        #expect(!ItemMenu.canChange(share, canWrite: true))
        #expect(DraggedItems.each(of: [share.path], in: folder.items).isEmpty)

        await #expect(throws: FerryError.self) { try await core.createFolder(locationId: 8, path: "New") }
        await #expect(throws: FerryError.self) { try await core.rename(locationId: 8, from: "home", to: "house") }
        await #expect(throws: FerryError.self) { try await core.queueDelete(locationId: 8, paths: ["home"]) }
        await #expect(throws: FerryError.self) {
            try await core.queueCopy(from: 1, paths: ["Notes"], to: BrowseFixture.place(8, ""), clash: .ask)
        }
    }

    @Test("Inside a share everything is as in any folder, and the space is that share's")
    func inside() async throws {
        let (core, _) = await world()
        let home = await shown(core, 8, "home")
        let media = await shown(core, 8, "media")
        #expect(!home.isShareLevel)
        #expect(!home.items.contains { $0.isShare })
        #expect(home.freeBytes != nil)
        #expect(home.freeBytes != media.freeBytes)
        _ = try await core.createFolder(locationId: 8, path: "home/New")
    }

    @Test("A server that will not list its shares says so when it is opened")
    func unlistedTop() async {
        let (core, _) = await world()
        let folder = await shown(core, 9)
        guard case .failed(let error) = folder.phase else {
            Issue.record("expected a failure, got \(folder.phase)")
            return
        }
        #expect(error.wantsOneShare)
    }

    @Test("Only the very top of a connection to all shares is a list of shares")
    func tops() async throws {
        let (core, session) = await world()
        let inside = PreviewData.location(id: 8, name: "Home", kind: .remote, path: "home", connection: 4)
        #expect(ShareLevel.tops(among: [inside], connections: session.connections).isEmpty)
        let tops = await ShareLevel.tops(core: core, among: try await core.locations())
        #expect(tops == [8, 9])
    }

    // MARK: Syncs

    @Test("The top is refused as a side of a sync; a folder in a share, and a whole share, are not")
    func sides() async throws {
        let (core, _) = await world()
        do {
            _ = try await core.checkSyncFolders(hub: 1, targets: [8], except: nil)
            Issue.record("the top of a server was taken as a side")
        } catch let error as FerryError {
            #expect(error.detail().code == "sync.side.all-shares")
        }
        let share = try await core.addSyncFolder(locationId: 8, path: "media", createFolder: false)
        _ = try await core.checkSyncFolders(hub: 1, targets: [share.id], except: nil)
    }

    // MARK: Words

    @Test(
        "Each new code has words of its own, and a next step",
        arguments: [
            "store.unsupported.share_level", "store.permission.shares_not_listed", "sync.side.all-shares",
            "connection.smb.share.in-use",
        ])
    func words(code: String) {
        let error = FerryError.Unsupported(detail: ErrorDetail(code: code, retryable: false, path: nil, message: "x"))
        let plain = FerryError.Unsupported(
            detail: ErrorDetail(code: "test.unknown", retryable: false, path: nil, message: "x"))
        #expect(String(localized: error.headline) != String(localized: plain.headline))
        #expect(!String(localized: error.advice).isEmpty)
    }
}

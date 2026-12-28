import Darwin
import FerryCore
import Foundation
import Testing

@testable import Ferry

/// The local test stores (`scripts/stores/`), and whether each is up. The
/// credentials are the published test ones of `scripts/stores/env.sh`; they
/// open nothing but those containers.
enum SetupStores {
    static let secret = "ferry-test-secret"
    static let smbUp = listening(on: 11445)
    static let webDavUp = listening(on: 18080)
    static let s3Up = listening(on: 19000)
    /// An `https://` server with a certificate it made for itself. No
    /// container has one; `docs/handoff/ios-setup.md` says how to start one.
    static let selfSignedUp = listening(on: 18443)

    static func listening(on port: UInt16) -> Bool {
        let descriptor = socket(AF_INET, SOCK_STREAM, 0)
        guard descriptor >= 0 else { return false }
        defer { close(descriptor) }
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        return withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) == 0
            }
        }
    }
}

/// The setup screens' models over the real core and the real stores: the
/// one pass that proves the forms mean what the core means. Skipped, loudly,
/// when a container is not running (`make stores-up`).
@Suite("Setup against the real core and the local stores", .serialized)
@MainActor
struct SetupLiveTests {
    private func session() async throws -> SetupSession {
        let core = LiveCore()
        try await core.start()
        let session = SetupSession(core: core, services: .preview())
        await session.start()
        return session
    }

    /// Removes what a test added, whatever happened in it.
    private func forget(_ session: SetupSession, connection: Int64?) async {
        guard let connection else { return }
        await session.refresh()
        for vault in session.vaults {
            guard let storage = session.location(vault.vault.storageLocationId), storage.connectionId == connection
            else { continue }
            try? await session.core.removeVault(id: vault.vault.id)
        }
        await session.refresh()
        for location in session.locations where location.connectionId == connection {
            try? await session.core.removeLocation(id: location.id)
        }
        try? await session.core.removeConnection(id: connection)
        await session.refresh()
    }

    private func delete(_ session: SetupSession, locationId: Int64, path: String) async {
        guard let transfer = try? await session.core.queueDelete(locationId: locationId, paths: [path]) else { return }
        for _ in 0..<100 {
            if await session.core.transferReport(id: transfer.id) != nil { return }
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    /// The owner's flow, whole: create a vault in a folder of its own, write
    /// inside it, lock it, be refused with a wrong password, unlock it, and
    /// remove it without losing a file.
    private func vaultRoundTrip(_ session: SetupSession, in top: LocationRecord) async throws {
        // A vault in a folder of its own in the location.
        let name = "ios-setup-\(UUID().uuidString.prefix(8))"
        let password = "tide-pool-lantern-42"
        let create = CreateVaultModel(session: session, locationId: top.id)
        await create.prepare()
        create.name = name
        create.password = password
        create.confirmation = password
        let clock = ContinuousClock()
        let createTook = await clock.measure { await create.create() }
        guard case .done(let made) = create.stage else {
            Issue.record("the vault was not created: \(String(describing: create.problem))")
            return
        }
        print("ferry: creating a vault in \(top.name) took \(createTook)")
        #expect(made.unlocked)
        let inside = try #require(made.vault.locationId)

        // Writable: a folder and a file inside, read back.
        _ = try await session.core.createFolder(locationId: inside, path: "Letters")
        let text = Data("written through Ferry's vault".utf8)
        _ = try await session.core.createFile(locationId: inside, path: "Letters/first.txt", content: text)
        #expect(try await session.core.readHead(locationId: inside, path: "Letters/first.txt", length: 64) == text)

        // The location holds only ciphertext names.
        #expect(try await session.core.detectVault(locationId: made.vault.storageLocationId) == .cryptomator)

        // Locked: nothing inside can be reached.
        let detail = VaultDetailModel(session: session, vaultId: made.vault.id)
        await detail.lock()
        #expect(session.vault(made.vault.id)?.unlocked == false)
        await #expect(throws: FerryError.self) {
            _ = try await session.core.readHead(locationId: inside, path: "Letters/first.txt", length: 8)
        }

        // A wrong password, in its own words; then the right one.
        let unlock = UnlockVaultModel(session: session, vaultId: made.vault.id)
        unlock.password = "not-the-password"
        await unlock.unlock()
        #expect(unlock.stage == .waiting)
        #expect(unlock.refusals == 1, "a wrong password is told apart from every other failure")
        #expect(unlock.problem != nil)
        unlock.password = password
        let unlockTook = await clock.measure { await unlock.unlock() }
        print("ferry: unlocking a vault in \(top.name) took \(unlockTook)")
        #expect(unlock.stage == .unlocked, "\(String(describing: unlock.problem))")
        #expect(try await session.core.readHead(locationId: inside, path: "Letters/first.txt", length: 64) == text)

        // The guard: the storage location cannot go while the vault is on it.
        #expect(try await session.core.locationUse(id: made.vault.storageLocationId).removable == false)

        // Removing the vault deletes no file: it can be found and added again.
        await detail.remove()
        #expect(detail.removed)
        #expect(try await session.core.detectVault(locationId: made.vault.storageLocationId) == .cryptomator)

        // Tidy: the location made for the encrypted files, then the files.
        try await session.removeLocation(made.vault.storageLocationId)
        await delete(session, locationId: top.id, path: create.folderName)
    }

    @Test(
        "SMB: a wrong password is refused, the right one lists shares, and a vault is created, written, locked and unlocked on it",
        .enabled(if: SetupStores.smbUp, "the SMB test container is not running: make stores-up"),
        .timeLimit(.minutes(3)))
    func smbAndAVault() async throws {
        let session = try await session()
        let form = ConnectionFormModel(session: session, kind: .smb)
        form.name = "ios-setup SMB \(UUID().uuidString.prefix(6))"
        form.host = "127.0.0.1"
        form.port = "11445"
        form.user = "ferry"

        form.secret = "not-the-password"
        await form.runTest()
        let refused = try #require(form.report)
        #expect(!refused.ok)
        #expect(refused.state == .needsSignIn, "\(refused.summary)")
        #expect(!form.canSave)

        form.secret = SetupStores.secret
        await form.runTest()
        let listed = try #require(form.report)
        #expect(listed.ok, "\(listed.summary)")
        #expect(form.shares.contains { $0.name == "ferry" }, "\(form.shares.map(\.name))")

        let share = try #require(form.shares.first { $0.name == "ferry" })
        await form.choose(share: share)
        #expect(form.report?.ok == true)
        #expect(form.canSave)
        await form.save()
        let connection = try #require(form.saved, "\(String(describing: form.problem))")
        let top = try #require(form.location)

        #expect(session.connection(connection.id)?.hasSecret == true)
        #expect(try await session.core.connectionShares(id: connection.id).contains { $0.name == "ferry" })

        // Test on an edit, with nothing typed: the stored password is used,
        // and a changed port is tested without being saved.
        let edit = ConnectionFormModel(session: session, editing: connection)
        await edit.runTest()
        #expect(edit.report?.ok == true, "\(edit.report?.summary ?? "no report")")
        edit.port = "11399"  // nothing listens there
        await edit.runTest()
        #expect(edit.report?.ok == false)
        // What is saved, that is: the state follows real use (SPEC §8.10),
        // and the shares were listed over this connection above.
        let kept = session.connection(connection.id)
        #expect(kept?.settings == connection.settings, "testing saved nothing")
        #expect(kept?.name == connection.name)
        #expect(kept?.hasSecret == connection.hasSecret)

        try await vaultRoundTrip(session, in: top)
        await forget(session, connection: connection.id)
        #expect(session.connection(connection.id) == nil)
    }

    @Test(
        "SMB as a guest: shares are listed, one is chosen, and a vault lives on it",
        .enabled(if: SetupStores.smbUp, "the SMB test container is not running: make stores-up"),
        .timeLimit(.minutes(3)))
    func smbGuest() async throws {
        let session = try await session()
        let form = ConnectionFormModel(session: session, kind: .smb)
        form.name = "ios-setup SMB guest \(UUID().uuidString.prefix(6))"
        form.host = "127.0.0.1"
        form.port = "11445"
        form.signIn = .guest
        await form.runTest()
        let listed = try #require(form.report)
        #expect(listed.ok, "\(listed.summary) \(String(describing: listed.failure))")
        let share = try #require(form.shares.first { $0.name == "ferry-guest" }, "\(form.shares.map(\.name))")
        await form.choose(share: share)
        #expect(form.report?.ok == true, "\(form.report?.summary ?? "")")
        await form.save()
        let connection = try #require(form.saved, "\(String(describing: form.problem))")
        let top = try #require(form.location)
        try await vaultRoundTrip(session, in: top)
        await forget(session, connection: connection.id)
        #expect(session.connection(connection.id) == nil)
    }

    @Test("On this device: a vault is created, written, locked, unlocked and removed", .timeLimit(.minutes(3)))
    func deviceVault() async throws {
        let session = try await session()
        let had = await session.ownFolder() != nil
        let top = try await session.addOwnFolder()
        try await vaultRoundTrip(session, in: top)
        if !had { try? await session.removeLocation(top.id) }
    }

    @Test("A picked folder the system moved is followed by the real core: the location opens at the new path")
    func movedFolder() async throws {
        let core = LiveCore()
        try await core.start()
        let root = FileManager.default.temporaryDirectory.appending(path: "ios-setup-\(UUID().uuidString.prefix(8))")
        let old = root.appending(path: "Old/Notes")
        let new = root.appending(path: "New/Notes")
        try FileManager.default.createDirectory(at: old, withIntermediateDirectories: true)
        try Data("hello".utf8).write(to: old.appending(path: "note.txt"))
        defer { try? FileManager.default.removeItem(at: root) }

        let before = SetupSession(core: core, services: .preview())
        await before.start()
        let added = try await before.addPickedFolder(old)
        #expect(try await core.stat(locationId: added.id, path: "note.txt").name == "note.txt")
        #expect(try await core.locationBookmark(id: added.id) != nil)

        // The system moves the folder; the bookmark resolves to where it is now.
        try FileManager.default.createDirectory(at: new.deletingLastPathComponent(), withIntermediateDirectories: true)
        try FileManager.default.moveItem(at: old, to: new)
        let oldPath = old.path(percentEncoded: false)
        let newPath = new.path(percentEncoded: false)
        let after = SetupSession(
            core: core, services: .preview(folders: PreviewDeviceFolders(moved: [oldPath: newPath])))
        await after.start()
        #expect(after.lostFolders.isEmpty)
        #expect(after.location(added.id)?.path == newPath)
        #expect(try await core.stat(locationId: added.id, path: "note.txt").name == "note.txt")
        #expect(try await core.locationBookmark(id: added.id) == PreviewDeviceFolders.bookmark(for: newPath))
        try await after.removeLocation(added.id)
    }

    @Test("When iOS moves the app's container, On My iPhone moves with it: same location, new path, files there")
    func movedContainer() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "ios-setup-\(UUID().uuidString.prefix(8))")
        defer { try? FileManager.default.removeItem(at: root) }
        func config(_ container: String) throws -> CoreConfig {
            let base = root.appending(path: container)
            func folder(_ name: String) throws -> String {
                let url = base.appending(path: name)
                try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
                return url.path(percentEncoded: false)
            }
            return CoreConfig(
                documentsDir: try folder("Documents"), supportDir: try folder("Library/Application Support"),
                cachesDir: try folder("Library/Caches"), tempDir: try folder("tmp"))
        }
        func services() -> Services { Services(secrets: KeychainSecretStore(), platformStores: []) }
        func trimmed(_ path: String) -> String { path.hasSuffix("/") ? String(path.dropLast()) : path }

        // Before the update: the container is at AAAA.
        let before = try config("AAAA")
        var core = try await Core.start(config: before, services: services())
        let added = try await core.addLocation(
            draft: LocationDraft(
                name: SetupSession.ownFolderName, connectionId: nil, path: trimmed(before.documentsDir),
                bookmark: nil, createFolder: true, probe: true))
        try Data("hello".utf8).write(to: URL(filePath: before.documentsDir).appending(path: "note.txt"))
        #expect(try await core.stat(locationId: added.id, path: "note.txt").name == "note.txt")
        await core.stop()

        // The update: iOS hands the app the same files at BBBB.
        try FileManager.default.moveItem(at: root.appending(path: "AAAA"), to: root.appending(path: "BBBB"))
        let after = try config("BBBB")
        core = try await Core.start(config: after, services: services())
        let location = try #require(try await core.locations().first { $0.id == added.id })
        #expect(location.path == trimmed(after.documentsDir))
        #expect(try await core.stat(locationId: added.id, path: "note.txt").name == "note.txt")
        await core.stop()
    }

    @Test(
        "A server with a certificate of its own: the test is refused, the certificate is shown, and pinning it gets past the handshake",
        .enabled(
            if: SetupStores.selfSignedUp,
            "no self-signed https server on 127.0.0.1:18443: see docs/handoff/ios-setup.md"),
        .timeLimit(.minutes(1)))
    func selfSignedCertificate() async throws {
        let session = try await session()
        let form = ConnectionFormModel(session: session, kind: .webDav)
        form.name = "ios-setup TLS \(UUID().uuidString.prefix(6))"
        form.url = "https://127.0.0.1:18443/"
        await form.runTest()
        let shown = try #require(form.certificateToTrust, "\(form.report?.summary ?? "no report")")
        #expect(shown.fingerprint.count == 64)
        #expect(shown.fingerprintLines.count == 4)
        #expect(shown.host == "127.0.0.1")
        #expect(form.report == nil)

        await form.trustCertificate()
        #expect(form.pinnedCertificate == shown.fingerprint)
        // Whatever the server then says (this one is no WebDAV server), it
        // is no longer the certificate that is refused.
        let report = try #require(form.report)
        #expect(report.failure?.isUntrustedCertificate != true, "\(report.summary)")
        #expect(form.certificateToTrust == nil)
    }

    @Test(
        "WebDAV: the form tests and saves against the container, warns about http, and holds a vault",
        .enabled(if: SetupStores.webDavUp, "the WebDAV test container is not running: make stores-up"),
        .timeLimit(.minutes(2)))
    func webDav() async throws {
        let session = try await session()
        let form = ConnectionFormModel(session: session, kind: .webDav)
        form.name = "ios-setup WebDAV \(UUID().uuidString.prefix(6))"
        form.url = "http://127.0.0.1:18080"
        form.user = "ferry"
        form.secret = "not-the-password"
        await form.runTest()
        #expect(form.report?.ok == false)
        #expect(form.report?.state == .needsSignIn, "\(form.report?.summary ?? "")")

        form.secret = SetupStores.secret
        await form.runTest()
        #expect(form.report?.ok == true, "\(form.report?.summary ?? "")")
        await form.save()
        #expect(form.asksAboutPlainHTTP, "a password over http:// is asked about first")
        await form.acceptPlainHTTP()
        let connection = try #require(form.saved, "\(String(describing: form.problem))")
        let location = try #require(form.location)
        let name = "ios-setup-\(UUID().uuidString.prefix(8))"
        _ = try await session.core.createFolder(locationId: location.id, path: name)
        #expect(try await session.core.stat(locationId: location.id, path: name).name == name)
        await delete(session, locationId: location.id, path: name)
        try await vaultRoundTrip(session, in: location)
        await forget(session, connection: connection.id)
    }

    @Test(
        "S3: the form tests and saves against the container",
        .enabled(if: SetupStores.s3Up, "the S3 test container is not running: make stores-up"),
        .timeLimit(.minutes(2)))
    func s3() async throws {
        let session = try await session()
        let form = ConnectionFormModel(session: session, kind: .s3)
        form.name = "ios-setup S3 \(UUID().uuidString.prefix(6))"
        form.endpoint = "http://127.0.0.1:19000"
        form.region = "us-east-1"
        form.bucket = "ferry-test"
        form.accessKey = "ferry"
        form.secret = "not-the-secret-key"
        await form.runTest()
        #expect(form.report?.ok == false)

        form.secret = SetupStores.secret
        await form.runTest()
        #expect(form.report?.ok == true, "\(form.report?.summary ?? "")")
        await form.save()
        let connection = try #require(form.saved, "\(String(describing: form.problem))")
        #expect(form.location != nil)
        await forget(session, connection: connection.id)
    }
}

import FerryCore
import Foundation
import Testing

@testable import Ferry

@MainActor
private func makeSession(
    _ scenario: PreviewScenario = .populated, icloud: (any ICloudAccount)? = nil
) async -> (session: SetupSession, core: PreviewCore) {
    let core = PreviewCore(setup: PreviewSetup(scenario: scenario, delay: .zero))
    core.world.pace = .zero
    core.syncWorld.pace = .zero
    var services = SetupServices.preview()
    if let icloud { services.icloud = icloud }
    let session = SetupSession(core: core, services: services)
    await session.start()
    return (session, core)
}

private func folder(_ name: String) throws -> URL {
    let folder = FileManager.default.temporaryDirectory
        .appending(path: "backup-tests-\(UUID().uuidString)/\(name)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    return folder
}

private func names(in folder: URL) -> [String] {
    ((try? FileManager.default.contentsOfDirectory(atPath: folder.path(percentEncoded: false))) ?? []).sorted()
}

private func place(_ folder: URL) -> BackupPlace {
    .picked(bookmark: Data(folder.path(percentEncoded: false).utf8), name: folder.lastPathComponent)
}

@Suite("Backup: when a copy is due")
struct BackupDueTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func status(changed: Bool = true, due: Bool = true, failedAgo: TimeInterval? = nil) -> BackupStatus {
        BackupStatus(
            fingerprint: "a", changed: changed, due: due, lastMs: nil,
            failedMs: failedAgo.map { Int64((now.timeIntervalSince1970 - $0) * 1000) },
            failedCode: failedAgo == nil ? nil : BackupMaker.away)
    }

    private func isDue(
        _ status: BackupStatus, _ place: BackupPlace? = .iCloud, ready: Bool = true,
        _ occasion: BackupMaker.Occasion = .opened, locations: [LocationRecord] = []
    ) -> Bool {
        BackupMaker.isDue(status, place: place, locations: locations, ready: ready, occasion: occasion, now: now)
    }

    @Test("Only when the core says so, a folder is chosen, and the passphrase is there")
    func basics() {
        #expect(isDue(status()))
        #expect(!isDue(status(due: false)))
        #expect(!isDue(status(), nil))
        #expect(!isDue(status(), ready: false))
        #expect(isDue(status(due: false), .iCloud, .byHand), "by hand is always due")
    }

    @Test("After a failure Ferry rests an hour, and a clock that was set back does not stop it")
    func rest() {
        #expect(!isDue(status(failedAgo: 600)))
        #expect(isDue(status(failedAgo: 3600)))
        #expect(isDue(status(failedAgo: -86_400)))
        #expect(isDue(status(failedAgo: 600), .iCloud, .byHand))
    }

    @Test("In the background only where Ferry may go with the app closed")
    func background() {
        let server = PreviewData.location(id: 5, name: "Attic", kind: .remote, path: "", connection: 1)
        let picked = LocationRecord(
            id: 6, name: "Scans", kind: .device, connectionId: nil, path: "/somewhere", vaultId: nil,
            hasBookmark: true, abilities: nil, probedMs: nil, createdMs: 0, updatedMs: 0)
        let all = [server, picked]
        #expect(isDue(status(), .iCloud, .background))
        #expect(isDue(status(), .location(id: 5, path: "Backups"), .background, locations: all))
        #expect(!isDue(status(), .location(id: 6, path: ""), .background, locations: all))
        #expect(!isDue(status(), .location(id: 9, path: ""), .background, locations: all), "one that is gone")
        #expect(!isDue(status(), .picked(bookmark: Data(), name: "X"), .background))
        #expect(isDue(status(), .picked(bookmark: Data(), name: "X"), .opened))
    }
}

@Suite("Backup: making one", .serialized)
@MainActor
struct BackupMakerTests {
    @Test("A copy goes into the folder, nothing half written stays, and only this device's sixth goes")
    func writes() async throws {
        let (session, core) = await makeSession()
        let folder = try folder("Copies")
        let own = (1...6).map { "ferry-backup-my-iphone-3fa9c1-2026010\($0)-120000.json" }
        let others = ["ferry-backup-tablet-aaaaaa-20200101-120000.json", "notes.txt"]
        for name in own + others { try Data("x".utf8).write(to: folder.appending(path: name)) }
        session.services.defaults.backupPlace = place(folder)
        await session.settings.set(.backupProtect, to: false)

        try await session.backups.make()

        let after = names(in: folder)
        #expect(after.filter { $0.contains("3fa9c1") }.count == 5)
        #expect(!after.contains(own[0]) && !after.contains(own[1]), "the two oldest are gone")
        #expect(after.contains(own[2]))
        #expect(others.allSatisfy(after.contains))
        #expect(!after.contains { $0.hasSuffix(".part") })
        let status = try await core.backupStatus()
        #expect(status.lastMs != nil && !status.changed && status.failedCode == nil)
    }

    @Test("A folder that is away is noted and nothing else: older copies and the schedule stay")
    func away() async throws {
        let (session, core) = await makeSession()
        session.services.defaults.backupPlace = place(URL(filePath: "/nowhere/at/all"))
        await session.settings.set(.backupProtect, to: false)
        #expect(await session.backups.makeIfDue(.opened) == false)
        let status = try await core.backupStatus()
        #expect(status.failedCode == BackupMaker.away)
        #expect(status.changed && status.lastMs == nil)
        // Not again at once.
        #expect(await session.backups.makeIfDue(.opened) == false)
    }

    @Test("A write that fails removes no older copy")
    func failedWrite() async throws {
        let (session, core) = await makeSession()
        let folder = try folder("Copies")
        let own = (1...6).map { "ferry-backup-my-iphone-3fa9c1-2026010\($0)-120000.json" }
        for name in own { try Data("x".utf8).write(to: folder.appending(path: name)) }
        session.services.defaults.backupPlace = place(folder)
        await session.settings.set(.backupProtect, to: false)
        core.backup.change { $0.fault = PreviewSetup.error(.quota, "backup.write") }
        await #expect(throws: FerryError.self) { try await session.backups.make() }
        #expect(names(in: folder) == own)
    }

    @Test("Without a passphrase that was asked for, nothing is made by itself and nothing is called a failure")
    func waitsForPassphrase() async throws {
        let (session, core) = await makeSession()
        let folder = try folder("Copies")
        session.services.defaults.backupPlace = place(folder)
        #expect(await session.backups.makeIfDue(.opened) == false)
        #expect(names(in: folder).isEmpty)
        #expect(try await core.backupStatus().failedCode == nil)
        try await core.keepBackupPassphrase("a boat for two")
        #expect(await session.backups.makeIfDue(.opened))
        #expect(names(in: folder).first?.hasSuffix(".json.age") == true)
        #expect(await session.backups.makeIfDue(.opened) == false, "nothing changed since")
    }

    @Test("In iCloud the copies have a folder of their own; signed out, it is away")
    func iCloud() async throws {
        let drive = try folder("Documents")
        let (session, _) = await makeSession(icloud: PretendICloudAccount(signedIn: true, folder: drive))
        session.services.defaults.backupPlace = .iCloud
        await session.settings.set(.backupProtect, to: false)
        try await session.backups.make()
        #expect(names(in: drive.appending(path: "Backups")).count == 1)

        let (away, core) = await makeSession(icloud: PretendICloudAccount(signedIn: false, folder: nil))
        away.services.defaults.backupPlace = .iCloud
        await away.settings.set(.backupProtect, to: false)
        await #expect(throws: FerryError.self) { try await away.backups.make() }
        #expect(try await core.backupStatus().failedCode == BackupMaker.away)
    }

    @Test("A location of Ferry's takes the copies too")
    func location() async throws {
        let (session, core) = await makeSession()
        session.services.defaults.backupPlace = .location(id: 1, path: "")
        await session.settings.set(.backupProtect, to: false)
        try await session.backups.make()
        let found = try await core.backupNames(in: ItemPlace(locationId: 1, path: ""))
        #expect(found.filter { $0.hasPrefix("ferry-backup-") }.count == 1)
    }

    @Test("A temporary copy is removed with its folder, and nothing else can be")
    func discards() async throws {
        let (session, _) = await makeSession()
        await session.settings.set(.backupProtect, to: false)
        let copy = try await session.backups.writeTemporary()
        #expect(FileManager.default.fileExists(atPath: copy.file.path(percentEncoded: false)))
        BackupMaker.discard(copy.file)
        #expect(
            !FileManager.default.fileExists(atPath: copy.file.deletingLastPathComponent().path(percentEncoded: false)))
        let other = try folder("Keep").appending(path: "a.json")
        try Data().write(to: other)
        BackupMaker.discard(other)
        #expect(FileManager.default.fileExists(atPath: other.path(percentEncoded: false)))
    }
}

@Suite("Backup: the screen")
@MainActor
struct BackupModelTests {
    @Test("Both switches begin on, and passwords without a passphrase are refused nowhere")
    func switches() async throws {
        let (session, _) = await makeSession()
        let model = BackupModel(session: session)
        await model.load()
        #expect(model.passwords && model.protect)
        #expect(!model.canMake && model.asksForPassphrase && !model.saysPasswordsAreOpen)
        await model.set(protect: false)
        #expect(model.canMake && model.passwords && model.saysPasswordsAreOpen)
        await model.use(place(try folder("Copies")))
        #expect(model.problem == nil && model.status?.lastMs != nil, "the first copy is made at once")
        await model.set(passwords: false)
        #expect(!model.saysPasswordsAreOpen && model.canMake)
    }

    @Test("The passphrase is typed twice, kept, and no longer in the fields")
    func passphrase() async throws {
        let (session, core) = await makeSession()
        let model = BackupModel(session: session)
        await model.load()
        let folder = try folder("Copies")
        await model.use(place(folder))
        #expect(model.status?.lastMs == nil, "nothing is made before the passphrase is there")
        model.passphrase = "a boat for two"
        model.again = "a boat"
        #expect(model.typed == .half && !model.canMake)
        model.again = "a boat for tea"
        #expect(model.typed == .different && !model.canMake)
        model.again = model.passphrase
        #expect(model.canMake)
        await model.makeNow()
        #expect(model.problem == nil && model.hasPassphrase)
        #expect(model.passphrase.isEmpty && model.again.isEmpty && !model.asksForPassphrase)
        #expect(try await core.hasBackupPassphrase())
        #expect(names(in: folder).count == 1)
    }

    @Test("The share sheet's copy is removed when it closes, and does not count as a backup")
    func share() async throws {
        let (session, core) = await makeSession()
        let model = BackupModel(session: session)
        await model.set(protect: false)
        await model.load()
        await model.share()
        let copy = try #require(model.shared)
        #expect(FileManager.default.fileExists(atPath: copy.file.path(percentEncoded: false)))
        model.doneSharing(copy)
        #expect(!FileManager.default.fileExists(atPath: copy.file.path(percentEncoded: false)))
        #expect(model.shared == nil)
        #expect(try await core.backupStatus().lastMs == nil)
    }

    @Test("Every code of a backup has words of its own")
    func words() {
        let codes = [
            "backup.passphrase.needed", "backup.passphrase.wrong", "backup.passphrase.empty",
            "backup.passphrase.none-kept", "backup.passphrase.too-costly", "backup.not-a-backup", "backup.too-new",
            "backup.too-large", "backup.damaged", "backup.path", "backup.write", "backup.read", "backup.item.unknown",
            "backup.item.unusable", "backup.item.unknown-kind", "backup.item.incomplete", "backup.item.needs-unusable",
            "backup.repository.unknown", "location.folder.picked", "store.unreachable.folder_not_picked",
            BackupMaker.away,
        ]
        for code in codes { #expect(PreviewSetup.error(.unsupported, code).backupWords != nil, "\(code)") }
        #expect(PreviewSetup.error(.unsupported, "sync.overlap").backupWords == nil)
        #expect(SyncWaiting.code(in: "folder_not_picked:hub") == "folder_not_picked")
        #expect(
            String(localized: SyncWaiting.words("folder_not_picked")) != String(localized: SyncWaiting.words("other")))
    }

    @Test("A backup is known by its name; another JSON file is not")
    func names_() {
        #expect(BackupFolder.looksLikeBackup("ferry-backup-my-phone-3fa9c1-20270102-101500.json"))
        #expect(BackupFolder.looksLikeBackup("ferry-backup-my-phone-3fa9c1-20270102-101500.json.age"))
        #expect(!BackupFolder.looksLikeBackup("package.json"))
        #expect(!BackupFolder.looksLikeBackup("ferry-backup.txt"))
    }
}

@Suite("Backup: bringing back")
@MainActor
struct RestoreTests {
    private func sample() throws -> URL {
        let file = try folder("Old").appending(path: "ferry-backup-old-iphone-51c2d8-20261231-080000.json.age")
        try PreviewBackup.write(sample: file)
        return file
    }

    private func opened(_ session: SetupSession) async throws -> RestoreModel {
        let model = RestoreModel(session: session)
        await model.open(try sample())
        #expect(model.step == .passphrase && model.problem == nil)
        model.passphrase = PreviewBackup.samplePassphrase
        await model.openWithPassphrase()
        #expect(model.step == .contents)
        return model
    }

    @Test("A file that is no backup says so; a wrong passphrase is asked for again")
    func refusals() async throws {
        let (session, _) = await makeSession(.fresh)
        let model = RestoreModel(session: session)
        let other = try folder("Old").appending(path: "package.json")
        try Data("{}".utf8).write(to: other)
        await model.open(other)
        #expect(model.step == .choose && model.problem?.error?.detail().code == "backup.not-a-backup")

        await model.open(try sample())
        model.passphrase = "a bucket for two"
        await model.openWithPassphrase()
        #expect(model.step == .passphrase && model.problem?.error?.detail().code == BackupCode.wrong)
    }

    @Test("What is new is chosen; an item takes what it needs with it, and what needs it goes out with it")
    func choosing() async throws {
        let (session, _) = await makeSession(.fresh)
        let model = try await opened(session)
        #expect(model.chosen == Set(model.items.filter(\.suggested).map(\.key)))
        let attic = try #require(model.items.first { $0.key == "location:2" })
        let server = try #require(model.items.first { $0.key == "connection:1" })
        model.set(server, false)
        #expect(!model.chosen.contains("location:2") && !model.chosen.contains("sync:1"))
        #expect(model.chosen.contains("location:1"), "what does not need it stays")
        model.set(attic, true)
        #expect(model.chosen.contains("connection:1") && !model.chosen.contains("sync:1"))
        let unusable = try #require(model.items.first { $0.key == "connection:9" })
        model.set(unusable, true)
        #expect(!model.isChosen(unusable))
    }

    @Test("Restored: the syncs are off, the list says what is left, and it empties as things are done")
    func restoresAndLeaves() async throws {
        let (session, core) = await makeSession(.fresh)
        let model = try await opened(session)
        await model.restore()
        #expect(model.step == .done && model.problem == nil && model.passphrase.isEmpty)
        #expect(model.keptPassphrase, "the new device goes on with the same passphrase")
        #expect(try await core.hasBackupPassphrase())

        let sync = try #require(try await core.syncs().first { $0.sync.settings.name == PreviewBackupFile.sync })
        #expect(!sync.sync.settings.enabled)
        func left(_ prefix: String) -> RestoreTask? { session.restoreTasks.first { $0.id.hasPrefix(prefix) } }
        #expect(session.restoreTasks.count == 4, "\(session.restoreTasks.map(\.id))")
        guard case .folder(let pictures) = left("folder"), case .sync(let id, _, let waits) = left("sync") else {
            Issue.record("the folder or the sync is not on the list")
            return
        }
        #expect(waits && left("connection") != nil && left("repository") != nil)

        // Found again by the next launch.
        let again = SetupSession(core: core, services: session.services)
        await again.start()
        #expect(again.restoreTasks == session.restoreTasks)

        try await session.pickFolder(for: pictures.id, url: URL(filePath: "/private/var/mobile/New Pictures"))
        #expect(left("folder") == nil)
        #expect(session.location(pictures.id)?.hasBookmark == true)
        guard case .sync(_, _, let stillWaits) = left("sync") else {
            Issue.record("the sync left the list before it was turned on")
            return
        }
        #expect(!stillWaits)
        let tasks = RestoreLeftModel()
        await tasks.turnOn(id, in: session)
        #expect(tasks.problem == nil && left("sync") == nil)
        if let task = left("repository") { await session.leaveOut(task) }
        if let task = left("connection") { await session.leaveOut(task) }
        #expect(session.restoreTasks.isEmpty && session.services.defaults.restoreLeft == nil)
    }

    @Test("A second time everything is here already")
    func twice() async throws {
        let (session, _) = await makeSession(.fresh)
        let first = try await opened(session)
        await first.restore()
        let second = RestoreModel(session: session)
        // The passphrase was kept: it is not asked for.
        await second.open(try sample())
        #expect(second.step == .contents)
        #expect(!second.items.contains { $0.standing == .new && $0.kind != .setting })
    }

    @Test("A sync with a folder that was not chosen says so, on or off, and cannot be mistaken for due")
    func unpicked() async throws {
        let (session, core) = await makeSession(.fresh)
        let model = try await opened(session)
        await model.restore()
        let syncs = SyncsSession(core: core)
        await syncs.start()
        let sync = try #require(syncs.syncs.first { $0.sync.settings.name == PreviewBackupFile.sync })
        #expect(syncs.unpickedFolder(of: sync)?.name == PreviewBackupFile.pictures)
        #expect(syncs.status(of: sync) == .off)
        // Nor is the location called a folder of Ferry's, which has no bookmark either.
        let location = try #require(session.locations.first { $0.name == PreviewBackupFile.pictures })
        #expect(location.deviceCaption == "Folder not chosen yet")
        await syncs.setEnabled(sync.sync.id, true)
        let on = try #require(syncs.sync(sync.sync.id))
        #expect(syncs.status(of: on) == .waiting("folder_not_picked"))
    }

    @Test("Folders inside Ferry's own storage are found again without asking")
    func ownFolders() {
        let documents = "/var/new/Documents/"
        let cloud = "/var/mobile/Library/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents"
        func path(_ was: String?) -> String? { RestoredFolder.path(was: was, documents: documents, iCloud: cloud) }
        #expect(path("Ferry") == "/var/new/Documents")
        #expect(path("Ferry/Notes/2026") == "/var/new/Documents/Notes/2026")
        #expect(path("Ferry/../../etc") == nil)
        #expect(path("Ferryman/Notes") == nil)
        #expect(
            path("/private/var/mobile/Library/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents/A") == cloud + "/A"
        )
        #expect(path("/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/A") == nil)
        #expect(path(nil) == nil)
        // What the screen says of them before the restore.
        #expect(RestoredFolder.isOwn(was: "Ferry/Notes"))
        #expect(!RestoredFolder.isOwn(was: "/var/mobile/Camera Pictures"))
    }
}

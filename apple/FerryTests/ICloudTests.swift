import FerryCore
import Foundation
import Testing

@testable import Ferry

/// A folder that looks, by its path, like Ferry's container in iCloud
/// Drive, with the stand-in drive over it. No account is involved.
private struct PretendCloud {
    let drive: PreviewICloudDrive
    let folder: URL

    init() throws {
        folder = FileManager.default.temporaryDirectory.appending(
            path: "cloud-\(UUID().uuidString.prefix(8))/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents",
            directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        drive = PreviewICloudDrive(signedIn: true, folder: folder)
    }

    var root: String { folder.path(percentEncoded: false) }

    func write(_ name: String, _ text: String) throws -> URL {
        let url = folder.appending(path: name)
        try Data(text.utf8).write(to: url)
        return url
    }

    func exists(_ name: String) -> Bool {
        FileManager.default.fileExists(atPath: folder.appending(path: name).path(percentEncoded: false))
    }

    func remove() {
        try? FileManager.default.removeItem(
            at: folder.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent())
    }
}

@Suite("iCloud Drive: names, states, and what is not downloaded (SPEC §8.2)")
struct ICloudNameTests {
    @Test("A folder is in iCloud by where it is, and Ferry's own container is told from a picked one")
    func paths() {
        let own = "/private/var/mobile/Library/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents"
        let picked = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Work"
        let local = "/var/mobile/Containers/Data/Application/1234/Documents"
        #expect(ICloudNames.isICloud(path: own) && ICloudNames.isOwnContainer(path: own))
        #expect(ICloudNames.isICloud(path: picked) && !ICloudNames.isOwnContainer(path: picked))
        #expect(!ICloudNames.isICloud(path: local) && !ICloudNames.isOwnContainer(path: local))
    }

    @Test("A stand-in's name gives the name of the file it stands for, and back")
    func stubs() {
        #expect(ICloudNames.realName(forStub: ".Report.pdf.icloud") == "Report.pdf")
        #expect(ICloudNames.realName(forStub: "Report.pdf") == nil)
        #expect(ICloudNames.realName(forStub: ".icloud") == nil)
        #expect(ICloudNames.realName(forStub: "notes.icloud") == nil, "a visible file that merely ends so")
        #expect(ICloudNames.stubName(for: "Report.pdf") == ".Report.pdf.icloud")
        #expect(ICloudNames.realPath(for: "Work/.Report.pdf.icloud") == "Work/Report.pdf")
        #expect(ICloudNames.realPath(for: "Work/Report.pdf") == "Work/Report.pdf")
        #expect(ICloudNames.realPath(for: ".Report.pdf.icloud") == "Report.pdf")
    }

    @Test("A stand-in records the true size of its file")
    func stubSize() throws {
        let plist: [String: Any] = ["NSURLNameKey": "Report.pdf", "NSURLFileSizeKey": 482_113]
        let data = try PropertyListSerialization.data(fromPropertyList: plist, format: .binary, options: 0)
        #expect(ICloudNames.size(inStub: data) == 482_113)
        #expect(ICloudNames.size(inStub: Data("not a property list".utf8)) == nil)
    }

    @Test("iCloud's several answers become one state: not here first, then a failed upload, then uploading")
    func states() {
        #expect(
            ICloudNames.state(
                downloading: true, status: .notDownloaded, uploaded: true, uploading: false, uploadError: nil)
                == .downloading)
        #expect(
            ICloudNames.state(
                downloading: false, status: .notDownloaded, uploaded: true, uploading: false, uploadError: nil)
                == .inCloud)
        #expect(
            ICloudNames.state(
                downloading: false, status: .current, uploaded: false, uploading: true, uploadError: "full")
                == .uploadFailed("full"))
        #expect(
            ICloudNames.state(downloading: false, status: .current, uploaded: false, uploading: true, uploadError: nil)
                == .uploading)
        #expect(
            ICloudNames.state(downloading: false, status: .current, uploaded: true, uploading: false, uploadError: nil)
                == .current)
        #expect(ICloudItemState.current.isHere && ICloudItemState.uploading.isHere)
        #expect(!ICloudItemState.inCloud.isHere && !ICloudItemState.downloading.isHere)
    }
}

@Suite("iCloud Drive in Browse, over the real core and a pretend container", .serialized)
@MainActor
struct ICloudBrowseTests {
    private func location(_ core: LiveCore, _ cloud: PretendCloud) async throws -> LocationRecord {
        try await core.addLocation(
            draft: LocationDraft(
                name: "iCloud test \(UUID().uuidString.prefix(6))", connectionId: nil, path: cloud.root, bookmark: nil,
                createFolder: false, probe: false))
    }

    @Test(
        "A file that is not downloaded is listed under its own name and size; Download Now brings it; Remove Download sends it back"
    )
    func downloadAndRemove() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        let here = try cloud.write("Here.txt", "on this phone\n")
        let away = try cloud.write("Away.txt", "kept in iCloud, 31 bytes long.\n")
        try cloud.drive.evict(away)
        #expect(!cloud.exists("Away.txt") && cloud.exists(".Away.txt.icloud"))

        let core = LiveCore()
        try await core.start()
        let record = try await location(core, cloud)
        let model = FolderModel(
            ref: FolderRef(locationId: record.id, path: "", locationName: record.name), core: core,
            cloudDrive: cloud.drive)
        await model.appear()
        await BrowseFixture.eventually("the folder lists") { model.phase == .loaded && model.items.count == 2 }
        #expect(model.cloud != nil, "a device folder under Mobile Documents is an iCloud folder")
        #expect(model.items.map(\.name).sorted() == ["Away.txt", "Here.txt"], "no .icloud name is ever shown")

        let row = try #require(model.items.first { $0.name == "Away.txt" })
        #expect(row.size == 31, "the true size, not the stand-in's")
        #expect(model.cloudState(of: row) == .inCloud)
        let present = try #require(model.items.first { $0.name == "Here.txt" })
        #expect(model.cloudState(of: present) == .current)
        _ = here

        // Download Now.
        let arrived = try #require(await model.downloadNow(row))
        #expect(arrived.path == "Away.txt")
        #expect(cloud.drive.downloads == ["Away.txt"])
        #expect(cloud.exists("Away.txt") && !cloud.exists(".Away.txt.icloud"))
        #expect(model.cloudState(of: arrived) == .current)
        #expect(model.items.map(\.name).sorted() == ["Away.txt", "Here.txt"])
        // What arrived is the file itself, and the core reads it.
        let opened = try await core.openFile(item: arrived) { _ in }
        #expect(try String(decoding: opened.data(), as: UTF8.self) == "kept in iCloud, 31 bytes long.\n")

        // Remove Download.
        await model.removeDownload(arrived)
        #expect(cloud.drive.evictions == ["Away.txt", "Away.txt"])
        #expect(!cloud.exists("Away.txt"))
        let again = try #require(model.items.first { $0.name == "Away.txt" })
        #expect(model.cloudState(of: again) == .inCloud)
        #expect(model.problem == nil)

        model.disappear()
        try? await core.removeLocation(id: record.id)
    }

    @Test("A file still uploading is never evicted: that would lose it")
    func uploadingStays() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        let fresh = try cloud.write("Fresh.txt", "not in iCloud yet\n")
        cloud.drive.set(.uploading, for: fresh)
        let files = ICloudFiles(drive: cloud.drive, root: cloud.root)
        #expect {
            try files.removeDownload(path: "Fresh.txt")
        } throws: { error in
            (error as? FerryError)?.detail().code == ICloudCode.notUploaded
        }
        #expect(cloud.exists("Fresh.txt"))
        #expect(cloud.drive.evictions.isEmpty)
        cloud.drive.set(.uploadFailed("quota"), for: fresh)
        #expect(throws: FerryError.self) { try files.removeDownload(path: "Fresh.txt") }
        #expect(cloud.exists("Fresh.txt"))
    }

    @Test("A download that iCloud is slow with is waited for, shows as downloading, and gives up with a reason")
    func slowDownload() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        let away = try cloud.write("Big.bin", "0123456789")
        try cloud.drive.evict(away)
        cloud.drive.holdDownloads()
        var files = ICloudFiles(drive: cloud.drive, root: cloud.root)
        files.poll = .milliseconds(5)
        files.patience = .milliseconds(60)
        await #expect {
            try await files.download(path: ".Big.bin.icloud")
        } throws: { error in
            (error as? FerryError)?.detail().code == ICloudCode.downloadSlow
        }
        #expect(cloud.drive.state(of: away) == .downloading)

        // It arrives while a second request waits.
        files.patience = .seconds(5)
        async let path = files.download(path: ".Big.bin.icloud")
        try await Task.sleep(for: .milliseconds(30))
        cloud.drive.finishDownloads()
        #expect(try await path == "Big.bin")
        #expect(cloud.exists("Big.bin"))
    }

    @Test("A file and its stand-in listed together, mid-download, are one row")
    func decorateBoth() throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        func item(_ name: String) -> BrowseItem {
            BrowseItem(
                locationId: 1, path: name, name: name, kind: .file, size: 10, modifiedMs: nil, version: nil,
                storeId: nil,
                hidden: name.hasPrefix("."), readOnly: false, extension: FileNames.extension(of: name), mark: nil,
                source: nil, isFavourite: false)
        }
        let files = ICloudFiles(drive: cloud.drive, root: cloud.root)
        let shown = files.decorate([item("Chart.pdf"), item(".Chart.pdf.icloud"), item(".Log.txt.icloud")])
        #expect(shown.items.map(\.name) == ["Chart.pdf", "Log.txt"])
        #expect(shown.items.last?.path == ".Log.txt.icloud", "the path stays the one the core knows")
        #expect(shown.items.last?.hidden == false)
        #expect(shown.states[".Log.txt.icloud"] == .inCloud)
    }
}

@Suite("Ferry's folder in iCloud Drive as a location (SPEC §19.6)")
@MainActor
struct ICloudSetupTests {
    private func session(_ drive: PreviewICloudDrive) async -> SetupSession {
        var services = SetupServices.preview()
        services.icloud = drive
        let core = PreviewCore(setup: PreviewSetup(scenario: .firstLocation, delay: .zero))
        let session = SetupSession(core: core, services: services)
        await session.start()
        return session
    }

    @Test(
        "Adding it makes one device-folder location at the container's real path, with no bookmark; adding again gives the same one"
    )
    func add() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        let session = await session(cloud.drive)
        #expect(session.iCloudAvailable)
        #expect(session.iCloudFolder == nil)
        let record = try await session.addICloudFolder()
        #expect(record.kind == .device)
        #expect(!record.hasBookmark)
        #expect(ICloudNames.isOwnContainer(path: record.path))
        #expect(record.isInICloud)
        #expect(session.iCloudFolder?.id == record.id)
        let again = try await session.addICloudFolder()
        #expect(again.id == record.id)
        #expect(session.locations.filter { ICloudNames.isICloud(path: $0.path) }.count == 1)
    }

    @Test("With no iCloud account it is not offered, and asking anyway says why")
    func signedOut() async throws {
        let session = await session(PreviewICloudDrive(signedIn: false))
        #expect(!session.iCloudAvailable)
        await #expect {
            _ = try await session.addICloudFolder()
        } throws: { error in
            (error as? FerryError)?.detail().code == ICloudCode.unavailable
        }
        let welcome = WelcomeModel(session: session, suggestedName: "Test Phone")
        #expect(!welcome.offersICloud)
    }

    @Test("When the container has moved, after a restore, the location follows it")
    func moved() async throws {
        let first = try PretendCloud()
        defer { first.remove() }
        let session = await session(first.drive)
        let record = try await session.addICloudFolder()

        let second = try PretendCloud()
        defer { second.remove() }
        var services = session.services
        services.icloud = second.drive
        let later = SetupSession(core: session.core, services: services)
        await later.start()
        let now = try #require(later.iCloudFolder)
        #expect(now.id == record.id)
        #expect(now.path != record.path)
        #expect(now.path.hasPrefix(String(second.root.dropLast())) || second.root.hasPrefix(now.path))
    }
}

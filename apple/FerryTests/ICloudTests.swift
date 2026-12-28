import FerryCore
import Foundation
import Synchronization
import Testing

@testable import Ferry

// Nothing in this file has an iCloud account behind it: the simulator has
// none (⚠ V-24). What is proven here is the app's side of SPEC §8.2 against
// plain folders and against `PretendCloudDrive`, which does what the
// documentation says iCloud does.

/// A folder that looks, by its path, like Ferry's container in iCloud
/// Drive, with the pretend drive over it.
private struct PretendCloud {
    let drive = PretendCloudDrive()
    let folder: URL

    init() throws {
        folder = FileManager.default.temporaryDirectory.appending(
            path: "cloud-\(UUID().uuidString.prefix(8))/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents",
            directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        drive.pace = .zero
    }

    var root: String { folder.path(percentEncoded: false) }
    var account: PretendICloudAccount { PretendICloudAccount(signedIn: true, folder: folder) }

    func path(_ name: String) -> String { folder.appending(path: name).path(percentEncoded: false) }

    @discardableResult
    func write(_ name: String, _ text: String) throws -> String {
        try Data(text.utf8).write(to: folder.appending(path: name))
        return path(name)
    }

    func exists(_ name: String) -> Bool { FileManager.default.fileExists(atPath: path(name)) }

    func remove() {
        try? FileManager.default.removeItem(
            at: folder.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent())
    }
}

/// A plain folder for the coordinator and the watcher.
private func scratch() throws -> URL {
    let folder = FileManager.default.temporaryDirectory.appending(
        path: "coordinated-\(UUID().uuidString.prefix(8))", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    return folder
}

/// Waits, without a fixed sleep, for something another thread does.
private func eventually(_ what: String, within: Duration = .seconds(20), _ done: @Sendable () -> Bool) async {
    let clock = ContinuousClock()
    let end = clock.now + within
    while !done(), clock.now < end { try? await Task.sleep(for: .milliseconds(10)) }
    #expect(done(), "\(what)")
}

@Suite("iCloud Drive: names, stand-ins and paths (SPEC §8.2)")
struct ICloudNameTests {
    @Test("A folder is in iCloud by where it is, and Ferry's own container is told from a picked one")
    func paths() {
        let own = "/private/var/mobile/Library/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents"
        let picked = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Work"
        let local = "/var/mobile/Containers/Data/Application/1234/Documents"
        #expect(ICloudNames.isICloud(path: own) && ICloudNames.isOwnContainer(path: own))
        #expect(ICloudNames.isICloud(path: picked) && !ICloudNames.isOwnContainer(path: picked))
        #expect(!ICloudNames.isICloud(path: local) && !ICloudNames.isOwnContainer(path: local))
        // The service answers the core from the same arithmetic.
        #expect(SystemCloudDrive().covers(path: own) && SystemCloudDrive().covers(path: picked))
        #expect(!SystemCloudDrive().covers(path: local))
    }

    @Test("A stand-in's name gives the real name back, and only a stand-in's does")
    func stubs() {
        #expect(ICloudNames.realName(forStub: ".Report.pdf.icloud") == "Report.pdf")
        #expect(ICloudNames.realName(forStub: "Report.pdf") == nil)
        #expect(ICloudNames.realName(forStub: ".icloud") == nil)
        #expect(ICloudNames.realName(forStub: "notes.icloud") == nil, "a visible file that merely ends so")
        #expect(ICloudNames.stubName(for: "Report.pdf") == ".Report.pdf.icloud")
        let stub = URL(fileURLWithPath: "/a/Work/.Report.pdf.icloud")
        #expect(ICloudNames.realURL(for: stub).path(percentEncoded: false) == "/a/Work/Report.pdf")
        #expect(
            ICloudNames.stubURL(for: URL(fileURLWithPath: "/a/Work/Report.pdf")).lastPathComponent
                == ".Report.pdf.icloud")
    }

    @Test("A stand-in says how big its file is, and when it was changed if it knows")
    func stubContents() throws {
        let day = Date(timeIntervalSince1970: 1_781_000_000)
        let full = try PretendCloudDrive.stub(name: "Report.pdf", size: 482_113, modified: day)
        #expect(ICloudNames.size(inStub: full) == 482_113)
        #expect(ICloudNames.modified(inStub: full) == day)
        let bare = try PropertyListSerialization.data(
            fromPropertyList: ["NSURLNameKey": "Report.pdf", "NSURLFileSizeKey": 7], format: .binary, options: 0)
        #expect(ICloudNames.size(inStub: bare) == 7)
        #expect(ICloudNames.modified(inStub: bare) == nil)
        #expect(ICloudNames.size(inStub: Data("not a property list".utf8)) == nil)
    }

    @Test("A path under /var is told to the core both ways it can be spelt")
    func spellings() {
        #expect(ICloudNames.spellings(of: "/private/var/mobile/a") == ["/private/var/mobile/a", "/var/mobile/a"])
        #expect(ICloudNames.spellings(of: "/var/mobile/a") == ["/var/mobile/a", "/private/var/mobile/a"])
        #expect(ICloudNames.spellings(of: "/Users/sam/a") == ["/Users/sam/a"])
    }
}

@Suite("iCloud Drive: what the system says of a file, as the core is told it (SPEC §8.2)")
struct CloudFactsTests {
    private let day = Date(timeIntervalSince1970: 1_781_000_000)

    private func file(_ change: (inout CloudFacts) -> Void = { _ in }) -> CloudFacts {
        var facts = CloudFacts(name: "Report.pdf", size: 10, modified: day, status: .current)
        change(&facts)
        return facts
    }

    @Test("A file that is here and that iCloud has: nothing to say")
    func current() throws {
        let item = try #require(file().item)
        #expect(item.name == "Report.pdf" && item.size == 10 && item.modifiedMs == 1_781_000_000_000)
        #expect(item.content == .downloaded && item.uploaded && !item.uploading && item.percent == nil)
        #expect(item.error == nil && item.conflicts.isEmpty)
    }

    @Test("Not being here outranks everything else a file is said to be")
    func notHere() throws {
        let away = try #require(
            file {
                $0.status = .notDownloaded
                $0.isUploaded = false
                $0.isUploading = true
                $0.uploadError = "quota"
            }.item)
        #expect(away.content == .notDownloaded)
        #expect(away.uploaded, "a file that is not here can only have come from iCloud")
        #expect(!away.uploading)
        let standIn = try #require(file { $0.isStandIn = true }.item)
        #expect(standIn.content == .notDownloaded, "a stand-in on disk is proof, whatever the status says")
        let arriving = try #require(
            file {
                $0.isStandIn = true
                $0.isDownloading = true
                $0.percentDownloaded = 41.6
            }.item)
        #expect(arriving.content == .downloading && arriving.percent == 42)
    }

    @Test("A file whose content is not here and whose size or date iCloud has not said is left out, never guessed")
    func leftOut() {
        #expect(
            file {
                $0.isStandIn = true
                $0.size = nil
            }.item == nil)
        #expect(
            file {
                $0.status = .notDownloaded
                $0.modified = nil
            }.item == nil)
        // A file that is here is described by the disk, which always knows.
        #expect(file { $0.modified = nil }.item != nil)
        // A folder has no content to be missing.
        #expect(CloudFacts(name: "Work", isFolder: true, status: .notDownloaded).item?.content == .downloaded)
    }

    @Test("A file iCloud does not have yet is not uploaded, with how far it has got, or why not")
    func uploads() throws {
        let fresh = try #require(file { $0.isUploaded = false }.item)
        #expect(!fresh.uploaded && !fresh.uploading)
        let going = try #require(
            file {
                $0.isUploaded = false
                $0.isUploading = true
                $0.percentUploaded = 250
            }.item)
        #expect(!going.uploaded && going.uploading && going.percent == 100, "a percentage is kept within 0 to 100")
        let failed = try #require(file { $0.uploadError = "The iCloud storage is full." }.item)
        #expect(!failed.uploaded, "an upload that failed has not happened, whatever else is said")
        #expect(failed.error == "The iCloud storage is full.")
        let unnoticed = try #require(file { $0.isUbiquitous = false }.item)
        #expect(!unnoticed.uploaded, "a file iCloud has not noticed is the only copy")
    }

    @Test("The row says where the file is, and the menu offers only what is safe")
    func shown() {
        func state(
            _ content: CloudContent, uploaded: Bool = true, uploading: Bool = false, percent: UInt8? = nil,
            error: String? = nil
        ) -> CloudState {
            CloudState(content: content, uploaded: uploaded, uploading: uploading, percent: percent, error: error)
        }
        #expect(state(.downloaded).shown == nil)
        #expect(state(.notDownloaded).shown == .inCloud)
        #expect(state(.notDownloaded, error: "offline").shown == .downloadFailed)
        #expect(state(.downloading, percent: 40).shown == .downloading(percent: 40))
        #expect(state(.downloaded, uploaded: false).shown == .notUploaded)
        #expect(state(.downloaded, uploaded: false, uploading: true, percent: 9).shown == .uploading(percent: 9))
        #expect(state(.downloaded, uploaded: false, error: "full").shown == .uploadFailed)

        #expect(state(.notDownloaded).offersDownload && !state(.notDownloaded).offersRemoveDownload)
        #expect(!state(.downloading).offersDownload && !state(.downloading).offersRemoveDownload)
        #expect(state(.downloaded).offersRemoveDownload && !state(.downloaded).offersDownload)
        #expect(!state(.downloaded, uploaded: false).offersRemoveDownload, "that would be the only copy")
        #expect(!state(.downloaded, uploaded: true, uploading: true).offersRemoveDownload)

        #expect(CloudState.Shown.downloading(percent: 40).label.contains("40"))
        #expect(CloudState.Shown.downloading(percent: 40).progress != nil)
        #expect(CloudState.Shown.inCloud.progress == nil)
        let all: [CloudState.Shown] = [
            .inCloud, .downloading(percent: nil), .downloadFailed, .uploading(percent: nil), .notUploaded,
            .uploadFailed,
        ]
        #expect(Set(all.map(\.label)).count == all.count, "each state is said in words of its own")
        #expect(all.allSatisfy { !$0.symbol.isEmpty })
    }

    @Test("The system's errors become the core's kinds, and 'not downloaded' is never 'gone'")
    func failures() {
        func kind(_ code: CocoaError.Code) -> ErrorKind { CloudFailure.error(CocoaError(code), path: "/a").kind() }
        #expect(kind(.fileReadNoSuchFile) == .notFound)
        #expect(kind(.ubiquitousFileUnavailable) == .unreachable)
        #expect(CloudFailure.error(CocoaError(.ubiquitousFileUnavailable), path: "/a").detail().retryable)
        #expect(kind(.ubiquitousFileNotUploadedDueToQuota) == .quota)
        #expect(kind(.userCancelled) == .cancelled)
        #expect(kind(.fileWriteNoPermission) == .permission)
        #expect(CloudFailure.error(URLError(.notConnectedToInternet), path: "/a").kind() == .unreachable)
        let own = SystemCloudDrive.notUploaded("/a", nil)
        #expect(CloudFailure.error(own, path: "/b").detail().code == CloudCode.notUploaded, "the core's own pass")
    }
}

@Suite("iCloud Drive: coordinated access held open for the core (SPEC §8.2)", .serialized)
struct CoordinatedAccessTests {
    /// Set by a thread that plays another process.
    private final class Flag: Sendable {
        private let value = Mutex(false)
        var isSet: Bool { value.withLock { $0 } }
        func set() { value.withLock { $0 = true } }
    }

    /// A write by "another process": a coordinator with no purpose of
    /// Ferry's, on a thread of its own.
    private func writeAsAnotherProcess(_ url: URL, _ text: String) -> Flag {
        let done = Flag()
        Thread.detachNewThread {
            var error: NSError?
            NSFileCoordinator(filePresenter: nil).coordinate(writingItemAt: url, options: [], error: &error) { to in
                try? Data(text.utf8).write(to: to)
                done.set()
            }
        }
        return done
    }

    @Test("A read is held until the core says it is done, and a writer elsewhere waits for it")
    func heldUntilEnded() async throws {
        let folder = try scratch()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appending(path: "a.txt")
        try Data("first".utf8).write(to: file)
        let accesses = CoordinatedAccesses()

        let token = try await accesses.begin(.read, path: file.path(percentEncoded: false), otherPath: nil)
        #expect(accesses.open == 1)
        let written = writeAsAnotherProcess(file, "second")
        // The writer must still be waiting after a good while. This is the
        // one place a length of time is the thing being tested.
        try await Task.sleep(for: .milliseconds(400))
        #expect(!written.isSet, "another process wrote the file while Ferry was reading it")
        #expect(try String(contentsOf: file, encoding: .utf8) == "first")

        accesses.end(token)
        await eventually("the writer goes ahead once the read has ended") { written.isSet }
        #expect(accesses.open == 0)
        accesses.end(token)
        accesses.end(999)
        #expect(accesses.open == 0, "ending twice, or ending nothing, is harmless")
    }

    @Test("Ferry's own accesses never wait for each other: a write inside a folder that is being listed")
    func ownAccessesNest() async throws {
        let folder = try scratch()
        defer { try? FileManager.default.removeItem(at: folder) }
        let accesses = CoordinatedAccesses()
        let path = folder.path(percentEncoded: false)
        let listing = try await accesses.begin(.read, path: path, otherPath: nil)
        // As the core does for a held-back version: a new file beside the
        // ones being listed, and a file read and another written at once.
        let copy = folder.appending(path: "a (conflict).txt").path(percentEncoded: false)
        let write = try await accesses.begin(.write, path: copy, otherPath: nil)
        try Data("x".utf8).write(to: URL(fileURLWithPath: copy))
        let read = try await accesses.begin(.read, path: copy, otherPath: nil)
        let moved = folder.appending(path: "b.txt").path(percentEncoded: false)
        let move = try await accesses.begin(.move, path: copy, otherPath: moved)
        let delete = try await accesses.begin(.delete, path: copy, otherPath: nil)
        #expect(accesses.open == 5)
        #expect(Set([listing, write, read, move, delete]).count == 5, "each access has a number of its own")
        for token in [delete, move, read, write, listing] { accesses.end(token) }
        #expect(accesses.open == 0)
    }

    @Test("An access no longer wanted while it waits is given up, and leaves nothing held")
    func cancelled() async throws {
        let folder = try scratch()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appending(path: "busy.txt")
        try Data("x".utf8).write(to: file)
        // Another process holds the file for writing.
        let holding = Flag()
        let release = DispatchSemaphore(value: 0)
        Thread.detachNewThread {
            var error: NSError?
            NSFileCoordinator(filePresenter: nil).coordinate(writingItemAt: file, options: [], error: &error) { _ in
                holding.set()
                release.wait()
            }
        }
        await eventually("the other process has the file") { holding.isSet }
        let accesses = CoordinatedAccesses()
        let waiting = Task { try await accesses.begin(.read, path: file.path(percentEncoded: false), otherPath: nil) }
        try await Task.sleep(for: .milliseconds(100))
        waiting.cancel()
        let result = await waiting.result
        release.signal()
        switch result {
        case .success(let token):
            Issue.record("the access was granted (\(token)) while another process held the file")
        case .failure(let error):
            #expect((error as? FerryError)?.kind() == .cancelled)
        }
        #expect(accesses.open == 0)
    }

    @Test("Reading asks for no download of a folder; writing replaces a file that is there and never merges")
    func options() {
        #expect(CoordinatedAccesses.reading(isFolder: true) == [.immediatelyAvailableMetadataOnly])
        #expect(CoordinatedAccesses.reading(isFolder: false) == [])
        #expect(CoordinatedAccesses.writing(isFolder: false, exists: true) == [.forReplacing])
        #expect(CoordinatedAccesses.writing(isFolder: false, exists: false) == [])
        #expect(!CoordinatedAccesses.writing(isFolder: true, exists: true).contains(.forMerging))
    }
}

@Suite("iCloud Drive: the system service on a plain folder, and hearing of changes (SPEC §8.2)", .serialized)
struct SystemCloudDriveTests {
    @Test("A folder is listed by real names: a stand-in as its file, a leftover stand-in not at all")
    func items() async throws {
        let folder = try scratch()
        defer { try? FileManager.default.removeItem(at: folder) }
        let day = Date(timeIntervalSince1970: 1_781_000_000)
        try Data("here".utf8).write(to: folder.appending(path: "Here.txt"))
        try FileManager.default.createDirectory(at: folder.appending(path: "Work"), withIntermediateDirectories: true)
        try PretendCloudDrive.stub(name: "Away.pdf", size: 482_113, modified: day)
            .write(to: folder.appending(path: ".Away.pdf.icloud"))
        // Mid-download both can be on disk: the file is the one that counts.
        try PretendCloudDrive.stub(name: "Here.txt", size: 9, modified: day)
            .write(to: folder.appending(path: ".Here.txt.icloud"))
        // A stand-in that says nothing of when: iCloud has not described it.
        let bare = try PropertyListSerialization.data(
            fromPropertyList: ["NSURLNameKey": "Unknown.bin", "NSURLFileSizeKey": 3], format: .binary, options: 0)
        try bare.write(to: folder.appending(path: ".Unknown.bin.icloud"))

        let drive = SystemCloudDrive()
        let listed = try await drive.items(folder: folder.path(percentEncoded: false))
        #expect(listed.map(\.name).sorted() == ["Away.pdf", "Here.txt", "Work"])
        let away = try #require(listed.first { $0.name == "Away.pdf" })
        #expect(away.size == 482_113 && away.modifiedMs == 1_781_000_000_000, "the file's, never the stand-in's")
        #expect(away.content == .notDownloaded)
        let here = try #require(listed.first { $0.name == "Here.txt" })
        #expect(here.size == 4 && here.content == .downloaded)
        #expect(!here.uploaded, "a file iCloud knows nothing of is the only copy: Remove Download must refuse it")
        #expect(listed.first { $0.name == "Work" }?.isFolder == true)

        // One item, asked by its real path either way it is on disk.
        let path = folder.appending(path: "Away.pdf").path(percentEncoded: false)
        #expect(try await drive.item(path: path)?.content == .notDownloaded)
        #expect(try await drive.item(path: folder.appending(path: "Nothing").path(percentEncoded: false)) == nil)
        await #expect {
            _ = try await drive.items(folder: folder.appending(path: "Missing").path(percentEncoded: false))
        } throws: { ($0 as? FerryError)?.kind() == .notFound }
    }

    @Test("Remove Download is refused here too while iCloud does not have the file; nothing by that name is not found")
    func evictRefused() async throws {
        let folder = try scratch()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appending(path: "Only.txt")
        try Data("the only copy".utf8).write(to: file)
        let drive = SystemCloudDrive()
        await #expect {
            try await drive.evict(path: file.path(percentEncoded: false))
        } throws: { ($0 as? FerryError)?.detail().code == CloudCode.notUploaded }
        #expect(FileManager.default.fileExists(atPath: file.path(percentEncoded: false)))
        await #expect {
            try await drive.evict(path: folder.appending(path: "Nothing").path(percentEncoded: false))
        } throws: { ($0 as? FerryError)?.kind() == .notFound }
        await #expect {
            try await drive.startDownload(path: folder.appending(path: "Nothing").path(percentEncoded: false))
        } throws: { ($0 as? FerryError)?.kind() == .notFound }
        await #expect {
            try await drive.keepVersion(
                path: file.path(percentEncoded: false), versionId: "none",
                saveAs: folder.appending(path: "copy.txt").path(percentEncoded: false))
        } throws: { ($0 as? FerryError)?.detail().code == "cloud.version.gone" }
    }

    @Test("Many notices about the same files are told once, together")
    func batching() async {
        let told = Mutex<[[String]]>([])
        let batcher = ChangeBatcher(pause: .milliseconds(40)) { paths in told.withLock { $0.append(paths) } }
        batcher.changed(["/a/1"])
        batcher.changed(["/a/2", "/a/1"])
        batcher.changed([])
        await eventually("the batch is told") { !told.withLock { $0 }.isEmpty }
        #expect(told.withLock { $0 } == [["/a/1", "/a/2"]])
        batcher.changed(["/a/3"])
        batcher.flush()
        #expect(told.withLock { $0 }.last == ["/a/3"])
        batcher.flush()
        #expect(told.withLock { $0 }.count == 2, "nothing gathered, nothing told")
    }

    @Test("A coordinated write by another process inside a watched folder is heard, by path")
    func presenter() async throws {
        let folder = try scratch()
        defer { try? FileManager.default.removeItem(at: folder) }
        let told = Mutex<Set<String>>([])
        let batcher = ChangeBatcher(pause: .milliseconds(20)) { paths in told.withLock { $0.formUnion(paths) } }
        let presenter = FolderPresenter(folder: folder.path(percentEncoded: false), batcher: batcher)
        NSFileCoordinator.addFilePresenter(presenter)
        defer { NSFileCoordinator.removeFilePresenter(presenter) }

        let file = folder.appending(path: "arrived.txt")
        Thread.detachNewThread {
            var error: NSError?
            NSFileCoordinator(filePresenter: nil).coordinate(writingItemAt: file, options: [], error: &error) { to in
                try? Data("from another device".utf8).write(to: to)
            }
        }
        await eventually("the watcher hears of the new file") {
            told.withLock { $0 }.contains { $0.hasSuffix("/arrived.txt") }
        }
    }
}

@Suite("iCloud Drive in Browse: the real core over a pretend iCloud (SPEC §8.2)", .serialized)
@MainActor
struct ICloudBrowseTests {
    private func open(_ cloud: PretendCloud) async throws -> (LiveCore, LocationRecord, FolderModel) {
        let core = LiveCore(cloud: CloudService(pretend: cloud.drive))
        try await core.start()
        let record = try await core.addLocation(
            draft: LocationDraft(
                name: "iCloud test \(UUID().uuidString.prefix(6))", connectionId: nil, path: cloud.root, bookmark: nil,
                createFolder: false, probe: false))
        let model = FolderModel(ref: FolderRef(locationId: record.id, path: "", locationName: record.name), core: core)
        return (core, record, model)
    }

    @Test(
        "A file that is not downloaded is listed by its own name, size and date; Download Now brings it; Remove Download sends it back"
    )
    func downloadAndRemove() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        try cloud.write("Here.txt", "on this phone\n")
        let day = Date(timeIntervalSince1970: 1_781_000_000)
        try cloud.drive.putInCloud(
            cloud.path("Away.txt"), content: Data("kept in iCloud, 31 bytes long.\n".utf8), modified: day)
        #expect(!cloud.exists("Away.txt") && cloud.exists(".Away.txt.icloud"))

        let (core, record, model) = try await open(cloud)
        defer { model.disappear() }
        #expect(try await core.running().isCloudLocation(locationId: record.id), "the core was handed the service")
        await model.appear()
        await BrowseFixture.eventually("the folder lists") { model.phase == .loaded && model.items.count == 2 }
        #expect(model.items.map(\.name).sorted() == ["Away.txt", "Here.txt"], "no .icloud name is ever shown")
        #expect(model.hiddenCount == 0, "a stand-in is not a hidden file to offer")

        let row = try #require(model.items.first { $0.name == "Away.txt" })
        #expect(row.path == "Away.txt")
        #expect(row.size == 31, "the true size, not the stand-in's")
        #expect(row.modifiedMs == 1_781_000_000_000)
        #expect(row.cloud?.shown == .inCloud)
        let present = try #require(model.items.first { $0.name == "Here.txt" })
        #expect(present.cloud != nil && present.cloud?.shown == nil, "here, and iCloud has it: nothing to say")

        // Download Now: asked for once, and the row follows.
        await model.downloadNow(row)
        #expect(model.problem == nil)
        await BrowseFixture.eventually("the row says the file is here") {
            model.items.first { $0.name == "Away.txt" }?.cloud?.content == .downloaded
        }
        #expect(cloud.drive.downloads == ["Away.txt"])
        #expect(cloud.exists("Away.txt") && !cloud.exists(".Away.txt.icloud"))
        let arrived = try #require(model.items.first { $0.name == "Away.txt" })
        #expect(arrived.size == 31 && arrived.modifiedMs == 1_781_000_000_000, "the same file as before it came")

        // Remove Download.
        await model.removeDownload(arrived)
        #expect(model.problem == nil)
        await BrowseFixture.eventually("the row says the file is in iCloud") {
            model.items.first { $0.name == "Away.txt" }?.cloud?.content == .notDownloaded
        }
        #expect(cloud.drive.evictions == ["Away.txt"])
        #expect(!cloud.exists("Away.txt"))
        #expect(model.items.count == 2, "its row stays")

        try? await core.removeLocation(id: record.id)
    }

    @Test("Opening a file that is in iCloud brings it down: tapping it is asking for it")
    func openDownloads() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        try cloud.drive.putInCloud(cloud.path("Away.txt"), content: Data("fetched to be read\n".utf8), modified: .now)
        let (core, record, model) = try await open(cloud)
        defer { model.disappear() }
        await model.appear()
        await BrowseFixture.eventually("the folder lists") { model.items.count == 1 }
        let row = try #require(model.items.first)
        let opened = try await core.openFile(item: row) { _ in }
        #expect(try String(decoding: opened.data(), as: UTF8.self) == "fetched to be read\n")
        #expect(!opened.inPlace, "a file iCloud keeps is never handed out in place")
        #expect(cloud.drive.downloads == ["Away.txt"])
        await core.closeFile(opened)
        // Soon, not at once: the folder lists itself again when a download
        // lands, and that listing holds an access of its own for a moment.
        await BrowseFixture.eventually("every access the core opened, it gave back") {
            cloud.drive.accesses.open == 0
        }
        try? await core.removeLocation(id: record.id)
    }

    @Test("A file iCloud does not have yet says so, and Remove Download refuses: that would lose it")
    func notUploadedStays() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        let fresh = try cloud.write("Fresh.txt", "not in iCloud yet\n")
        cloud.drive.setNotUploaded(fresh)
        let (core, record, model) = try await open(cloud)
        defer { model.disappear() }
        await model.appear()
        await BrowseFixture.eventually("the folder lists") { model.items.count == 1 }
        let row = try #require(model.items.first)
        #expect(row.cloud?.shown == .notUploaded)
        #expect(row.cloud?.offersRemoveDownload == false, "the menu does not offer it")

        // Asked anyway, as a stale menu could.
        await model.removeDownload(row)
        #expect(model.problem?.error.code == CloudCode.notUploaded)
        #expect(cloud.exists("Fresh.txt"))
        #expect(cloud.drive.evictions.isEmpty)
        model.problem = nil

        // Once iCloud has it, the same request goes through.
        cloud.drive.setUploaded(fresh)
        await BrowseFixture.eventually("the row hears that the upload finished") {
            model.items.first?.cloud?.uploaded == true
        }
        await model.removeDownload(try #require(model.items.first))
        #expect(model.problem == nil)
        #expect(!cloud.exists("Fresh.txt") && cloud.exists(".Fresh.txt.icloud"))
        try? await core.removeLocation(id: record.id)
    }

    @Test("A download under way shows how far it has got, without the folder being asked for")
    func progress() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        try cloud.drive.putInCloud(cloud.path("Big.bin"), content: Data("0123456789".utf8), modified: .now)
        cloud.drive.holdDownloads()
        let (core, record, model) = try await open(cloud)
        defer { model.disappear() }
        await model.appear()
        await BrowseFixture.eventually("the folder lists") { model.items.count == 1 }
        await model.downloadNow(try #require(model.items.first))
        await BrowseFixture.eventually("the row says it is downloading") {
            model.items.first?.cloud?.content == .downloading
        }
        // What the watcher tells the core reaches the row by itself.
        cloud.drive.setProgress(60, of: cloud.path("Big.bin"))
        await BrowseFixture.eventually("the row says sixty percent") {
            model.items.first?.cloud?.shown == .downloading(percent: 60)
        }
        #expect(model.items.first?.cloud?.offersDownload == false)
        cloud.drive.finishDownloads()
        await BrowseFixture.eventually("the row says it is here") { model.items.first?.cloud?.shown == nil }
        #expect(cloud.drive.downloads == ["Big.bin"], "asked for once")
        try? await core.removeLocation(id: record.id)
    }

    @Test("A version iCloud held back becomes a conflict copy beside the file, once")
    func heldBackVersion() async throws {
        let cloud = try PretendCloud()
        defer { cloud.remove() }
        let plan = try cloud.write("Plan.txt", "this device's plan\n")
        let written = Date(timeIntervalSince1970: 1_781_000_000)
        cloud.drive.holdBack(
            .init(id: "laptop-1", device: "Laptop", modified: written, content: Data("the laptop's plan\n".utf8)),
            of: plan)
        let (core, record, model) = try await open(cloud)
        defer { model.disappear() }
        await model.appear()
        await BrowseFixture.eventually("the copy is listed beside the file") { model.items.count == 2 }
        let copy = try #require(model.items.first { $0.name != "Plan.txt" })
        #expect(copy.name.contains("conflict") && copy.name.contains("Laptop"), "named as the engine names them")
        #expect(copy.name.hasSuffix(".txt"))
        #expect(try String(contentsOfFile: cloud.path(copy.name), encoding: .utf8) == "the laptop's plan\n")
        #expect(try String(contentsOfFile: plan, encoding: .utf8) == "this device's plan\n", "nothing is lost")
        #expect(copy.modifiedMs == 1_781_000_000_000, "it keeps the time it was written")
        await model.refresh()
        await BrowseFixture.eventually("listed again") { model.phase == .loaded && !model.isRefreshing }
        #expect(model.items.count == 2, "kept once, not at every listing")
        try? await core.removeLocation(id: record.id)
    }
}

@Suite("Ferry's folder in iCloud Drive as a location (SPEC §19.6)")
@MainActor
struct ICloudSetupTests {
    private func session(_ account: PretendICloudAccount) async -> SetupSession {
        var services = SetupServices.preview()
        services.icloud = account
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
        let session = await session(cloud.account)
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
        let session = await session(PretendICloudAccount(signedIn: false))
        #expect(!session.iCloudAvailable)
        await #expect {
            _ = try await session.addICloudFolder()
        } throws: { error in
            (error as? FerryError)?.detail().code == CloudCode.unavailable
        }
        let welcome = WelcomeModel(session: session, suggestedName: "Test Phone")
        #expect(!welcome.wholePlaces.isOffered(.iCloudDrive))
    }

    @Test("When the container has moved, after a restore, the location follows it")
    func moved() async throws {
        let first = try PretendCloud()
        defer { first.remove() }
        let session = await session(first.account)
        let record = try await session.addICloudFolder()

        let second = try PretendCloud()
        defer { second.remove() }
        var services = session.services
        services.icloud = second.account
        let later = SetupSession(core: session.core, services: services)
        await later.start()
        let now = try #require(later.iCloudFolder)
        #expect(now.id == record.id)
        #expect(now.path != record.path)
        #expect(now.path.hasPrefix(String(second.root.dropLast())) || second.root.hasPrefix(now.path))
    }

    @Test("The container the code asks for is the one the app is entitled to")
    func container() throws {
        #expect(SystemICloudAccount.container == "iCloud.com.roadwaffle.ferry")
        #expect(ICloudNames.isOwnContainer(path: "/x/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents"))
    }
}

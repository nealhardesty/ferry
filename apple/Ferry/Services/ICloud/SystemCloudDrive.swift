import FerryCore
import Foundation
import Synchronization
import UIKit

/// iCloud Drive as the core asks for it (`CloudDrive`; SPEC §8.2,
/// ARCHITECTURE §9.3): the system's file coordinator, its record of what is
/// downloaded and uploaded, its downloads and evictions, and the versions
/// it holds back as conflicts.
///
/// **Nothing here has met an iCloud account** (⚠ V-24). The simulator has
/// none. What is tested is what can be without one: coordination on plain
/// folders, the rules that turn the system's answers into the core's
/// records (`CloudFacts`), stand-in names, and how changes are gathered and
/// told. What is written from Apple's documentation alone: the resource
/// values a file in iCloud really reports, that a coordinated read waits
/// for the download, eviction, and `NSFileVersion`.
final class SystemCloudDrive: CloudDrive {
    let accesses = CoordinatedAccesses()
    /// How far each moving item has got, by path, as the metadata query
    /// last said. The URL's resource values do not carry a percentage.
    private let progress = Mutex<[String: CloudWatcher.Progress]>([:])

    // MARK: CloudDrive

    func covers(path: String) -> Bool {
        ICloudNames.isICloud(path: path)
    }

    func items(folder: String) async throws -> [CloudItem] {
        let url = URL(fileURLWithPath: folder, isDirectory: true)
        let listed: [URL]
        do {
            listed = try FileManager.default.contentsOfDirectory(
                at: url, includingPropertiesForKeys: Array(Self.keys), options: [])
        } catch {
            throw CloudFailure.error(error, path: folder)
        }
        let names = Set(listed.map(\.lastPathComponent))
        var found: [CloudItem] = []
        for entry in listed {
            // A stand-in beside the file it stands for is a leftover.
            if let real = ICloudNames.realName(forStub: entry.lastPathComponent), names.contains(real) { continue }
            // An item iCloud cannot describe yet is left out; the core
            // fails the listing and asks again (`CloudFacts.item`).
            if let item = facts(onDisk: entry)?.item { found.append(item) }
        }
        return found
    }

    func item(path: String) async throws -> CloudItem? {
        let url = URL(fileURLWithPath: path)
        if FileManager.default.fileExists(atPath: path) { return facts(onDisk: url)?.item }
        let stub = ICloudNames.stubURL(for: url)
        if FileManager.default.fileExists(atPath: stub.path(percentEncoded: false)) {
            return facts(onDisk: stub)?.item
        }
        return nil
    }

    func beginAccess(access: CloudAccess, path: String, otherPath: String?) async throws -> UInt64 {
        try await accesses.begin(access, path: path, otherPath: otherPath)
    }

    func endAccess(token: UInt64) {
        accesses.end(token)
    }

    func startDownload(path: String) async throws {
        let url = URL(fileURLWithPath: path)
        guard try await item(path: path) != nil else {
            throw FerryError.NotFound(
                detail: ErrorDetail(code: "store.not_found", retryable: false, path: path, message: nil))
        }
        do {
            try FileManager.default.startDownloadingUbiquitousItem(at: url)
        } catch {
            throw CloudFailure.error(error, path: path)
        }
    }

    func evict(path: String) async throws {
        let url = URL(fileURLWithPath: path)
        guard let item = try await item(path: path) else {
            throw FerryError.NotFound(
                detail: ErrorDetail(code: "store.not_found", retryable: false, path: path, message: nil))
        }
        // The core asks first (`cloud_evict`); asked again here, because
        // the answer may have changed and the loss would be the file.
        guard item.uploaded, !item.uploading else { throw Self.notUploaded(path, nil) }
        do {
            try FileManager.default.evictUbiquitousItem(at: url)
        } catch {
            // The system's own refusal is nearly always this.
            throw Self.notUploaded(path, (error as NSError).localizedDescription)
        }
    }

    func keepVersion(path: String, versionId: String, saveAs: String) async throws {
        let url = URL(fileURLWithPath: path)
        let target = URL(fileURLWithPath: saveAs)
        let held = NSFileVersion.unresolvedConflictVersionsOfItem(at: url) ?? []
        guard let version = held.first(where: { Self.identifier(of: $0) == versionId }) else {
            throw FerryError.NotFound(
                detail: ErrorDetail(
                    code: "cloud.version.gone", retryable: false, path: path,
                    message: "iCloud no longer holds that version"))
        }
        // Read under coordination, so a version whose content is still in
        // iCloud is brought down first; written under coordination, so
        // iCloud sees the new file whole.
        let coordinator = NSFileCoordinator(filePresenter: nil)
        coordinator.purposeIdentifier = CoordinatedAccesses.purpose
        var refused: NSError?
        var failed: (any Error)?
        coordinator.coordinate(
            readingItemAt: version.url, options: [], writingItemAt: target, options: [], error: &refused
        ) { from, to in
            do {
                try FileManager.default.copyItem(at: from, to: to)
                if let written = version.modificationDate {
                    try FileManager.default.setAttributes(
                        [.modificationDate: written], ofItemAtPath: to.path(percentEncoded: false))
                }
            } catch {
                failed = error
            }
        }
        if let problem = failed ?? refused {
            // Half a copy must not be taken for the version next time.
            try? FileManager.default.removeItem(at: target)
            throw CloudFailure.error(problem, path: path)
        }
        // Only now that its content is a file of its own: it is no longer
        // reported, and iCloud may forget it.
        version.isResolved = true
        try? version.remove()
    }

    // MARK: What the system says of an item

    private static let keys: Set<URLResourceKey> = [
        .isDirectoryKey, .fileSizeKey, .contentModificationDateKey, .isUbiquitousItemKey,
        .ubiquitousItemDownloadingStatusKey, .ubiquitousItemIsDownloadingKey, .ubiquitousItemIsUploadedKey,
        .ubiquitousItemIsUploadingKey, .ubiquitousItemDownloadingErrorKey, .ubiquitousItemUploadingErrorKey,
        .ubiquitousItemHasUnresolvedConflictsKey,
    ]

    /// The facts of what is at a URL on disk: a file, a folder, or a
    /// stand-in, which is described as the file it stands for.
    func facts(onDisk url: URL) -> CloudFacts? {
        let standsFor = ICloudNames.realName(forStub: url.lastPathComponent)
        var asked = standsFor == nil ? url : ICloudNames.realURL(for: url)
        // The values are cached on the URL; an hour-old "downloading" is
        // worse than asking again.
        asked.removeAllCachedResourceValues()
        let values = try? asked.resourceValues(forKeys: Self.keys)
        if standsFor == nil, values == nil { return nil }
        var facts = CloudFacts(name: standsFor ?? url.lastPathComponent)
        facts.isFolder = values?.isDirectory ?? false
        facts.size = (values?.fileSize).map { UInt64(max(0, $0)) }
        facts.modified = values?.contentModificationDate
        facts.isUbiquitous = values?.isUbiquitousItem ?? (standsFor != nil)
        facts.status = values?.ubiquitousItemDownloadingStatus
        facts.isDownloading = values?.ubiquitousItemIsDownloading ?? false
        facts.isUploaded = values?.ubiquitousItemIsUploaded ?? facts.isUbiquitous
        facts.isUploading = values?.ubiquitousItemIsUploading ?? false
        facts.downloadError = values?.ubiquitousItemDownloadingError?.localizedDescription
        facts.uploadError = values?.ubiquitousItemUploadingError?.localizedDescription
        if standsFor != nil {
            // What stands in for the file says how big the file is; its
            // own size and date are the stand-in's and are never used.
            facts.isStandIn = true
            let stub = try? Data(contentsOf: url)
            facts.size = stub.flatMap(ICloudNames.size(inStub:)) ?? facts.size
            facts.modified = stub.flatMap(ICloudNames.modified(inStub:)) ?? facts.modified
        }
        let moving = progress.withLock { $0[asked.path(percentEncoded: false)] }
        facts.percentDownloaded = moving?.downloaded
        facts.percentUploaded = moving?.uploaded
        if values?.ubiquitousItemHasUnresolvedConflicts == true {
            facts.conflicts = (NSFileVersion.unresolvedConflictVersionsOfItem(at: asked) ?? []).map { version in
                CloudVersion(
                    id: Self.identifier(of: version),
                    modifiedMs: version.modificationDate.map { Int64(($0.timeIntervalSince1970 * 1000).rounded()) },
                    device: version.localizedNameOfSavingComputer)
            }
        }
        return facts
    }

    /// A name for a version that is the same each time it is listed: its
    /// persistent identifier, archived. Never unarchived: a version is
    /// found again by making the same text from each one iCloud holds.
    static func identifier(of version: NSFileVersion) -> String {
        let archived = try? NSKeyedArchiver.archivedData(
            withRootObject: version.persistentIdentifier, requiringSecureCoding: false)
        return archived?.base64EncodedString() ?? version.url.lastPathComponent
    }

    static func notUploaded(_ path: String, _ message: String?) -> FerryError {
        .Conflict(
            detail: ErrorDetail(
                code: CloudCode.notUploaded, retryable: true, path: path,
                message: message ?? "iCloud does not have this version of the file yet"))
    }

    /// Records what the metadata query said of how far items have got.
    func note(_ moving: [String: CloudWatcher.Progress], gone: [String]) {
        progress.withLock { held in
            for path in gone { held[path] = nil }
            for (path, value) in moving {
                // Kept only while something moves: the rest is the URL's to say.
                if value.downloaded == nil, value.uploaded == nil { held[path] = nil } else { held[path] = value }
            }
        }
    }
}

/// The codes of iCloud's refusals that the screens say in words of their
/// own. The core's, where the core makes them (ARCHITECTURE §9.3).
enum CloudCode {
    /// Remove Download of a file iCloud does not have yet.
    static let notUploaded = "cloud.not-uploaded"
    /// A cloud call on a folder iCloud does not keep.
    static let notACloudFolder = "cloud.not-a-cloud-folder"
    /// No iCloud account, or iCloud Drive is off.
    static let unavailable = "icloud.unavailable"
}

/// Gathers the paths that changed and tells of them together, a moment
/// after the last one: iCloud says a dozen things about one file while it
/// arrives, and each telling makes the core list a folder again.
final class ChangeBatcher: Sendable {
    private struct State {
        var waiting: Set<String> = []
        var scheduled = false
    }

    private let state = Mutex(State())
    private let pause: Duration
    private let tell: @Sendable ([String]) -> Void

    init(pause: Duration = .milliseconds(300), tell: @escaping @Sendable ([String]) -> Void) {
        self.pause = pause
        self.tell = tell
    }

    func changed(_ paths: [String]) {
        guard !paths.isEmpty else { return }
        let schedule = state.withLock { state -> Bool in
            state.waiting.formUnion(paths)
            if state.scheduled { return false }
            state.scheduled = true
            return true
        }
        guard schedule else { return }
        Task { [self] in
            try? await Task.sleep(for: pause)
            flush()
        }
    }

    /// Tells now of everything gathered so far.
    func flush() {
        let paths = state.withLock { state -> [String] in
            state.scheduled = false
            let all = Array(state.waiting)
            state.waiting = []
            return all
        }
        if !paths.isEmpty { tell(paths.sorted()) }
    }
}

/// Watches iCloud for what it changes by itself: another device wrote a
/// file, a download finished, the system took content off the device
/// (SPEC §8.2, "Change notices").
///
/// Two sources, because neither sees everything. The metadata query sees
/// Ferry's own container, and says how far uploads and downloads have got.
/// A folder picked elsewhere in iCloud Drive is outside its scope, and is
/// watched by a file presenter on the folder. ⚠ V-24: neither has been
/// seen to fire on a device.
@MainActor
final class CloudWatcher {
    struct Progress: Sendable, Equatable {
        var downloaded: Double?
        var uploaded: Double?
    }

    private let drive: SystemCloudDrive
    private let batcher: ChangeBatcher
    private var query: NSMetadataQuery?
    private var observers: [any NSObjectProtocol] = []
    private var presenters: [String: FolderPresenter] = [:]
    private var inFront = true

    init(drive: SystemCloudDrive, changed: @escaping @Sendable ([String]) -> Void) {
        self.drive = drive
        batcher = ChangeBatcher(tell: changed)
    }

    /// Begins watching Ferry's own container. Safe to call again.
    func start() {
        guard query == nil else { return }
        let query = NSMetadataQuery()
        query.searchScopes = [
            NSMetadataQueryUbiquitousDocumentsScope, NSMetadataQueryAccessibleUbiquitousExternalDocumentsScope,
        ]
        query.predicate = NSPredicate(format: "%K LIKE '*'", NSMetadataItemFSNameKey)
        query.notificationBatchingInterval = 0.5
        let centre = NotificationCenter.default
        observers.append(
            centre.addObserver(forName: .NSMetadataQueryDidFinishGathering, object: query, queue: .main) {
                [weak self] note in
                let found = CloudWatcher.read(note, gathered: true)
                MainActor.assumeIsolated { self?.heard(found, tell: false) }
            })
        observers.append(
            centre.addObserver(forName: .NSMetadataQueryDidUpdate, object: query, queue: .main) { [weak self] note in
                let found = CloudWatcher.read(note, gathered: false)
                MainActor.assumeIsolated { self?.heard(found, tell: true) }
            })
        // A presenter left registered while the app is suspended can hold
        // up another process's coordinated write: they go when Ferry does.
        observers.append(
            centre.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) {
                [weak self] _ in MainActor.assumeIsolated { self?.setInFront(false) }
            })
        observers.append(
            centre.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) {
                [weak self] _ in MainActor.assumeIsolated { self?.setInFront(true) }
            })
        query.start()
        self.query = query
    }

    /// The picked folders in iCloud Drive to watch: every other one is let go.
    func watch(folders: [String]) {
        let wanted = Set(folders.filter { ICloudNames.isICloud(path: $0) && !ICloudNames.isOwnContainer(path: $0) })
        for (path, presenter) in presenters where !wanted.contains(path) {
            NSFileCoordinator.removeFilePresenter(presenter)
            presenters[path] = nil
        }
        for path in wanted where presenters[path] == nil {
            let presenter = FolderPresenter(folder: path, batcher: batcher)
            presenters[path] = presenter
            if inFront { NSFileCoordinator.addFilePresenter(presenter) }
        }
    }

    private func setInFront(_ front: Bool) {
        guard front != inFront else { return }
        inFront = front
        for presenter in presenters.values {
            if front {
                NSFileCoordinator.addFilePresenter(presenter)
            } else {
                NSFileCoordinator.removeFilePresenter(presenter)
            }
        }
        if front {
            query?.enableUpdates()
            // Whatever happened meanwhile was not heard: every watched
            // folder is looked at again.
            batcher.changed(presenters.keys.flatMap { ICloudNames.spellings(of: $0 + "/.") })
        } else {
            query?.disableUpdates()
        }
    }

    private func heard(_ found: Heard, tell: Bool) {
        drive.note(found.moving, gone: found.gone)
        if tell { batcher.changed((found.moving.keys + found.gone).flatMap(ICloudNames.spellings(of:))) }
    }

    /// What one notice of the query says, as plain values.
    struct Heard: Sendable {
        var moving: [String: Progress] = [:]
        var gone: [String] = []
    }

    /// Reads a notice where it is delivered: metadata items are not to be
    /// carried to another thread.
    nonisolated static func read(_ note: Notification, gathered: Bool) -> Heard {
        var heard = Heard()
        func path(_ item: NSMetadataItem) -> String? {
            (item.value(forAttribute: NSMetadataItemURLKey) as? URL)?.path(percentEncoded: false)
                ?? item.value(forAttribute: NSMetadataItemPathKey) as? String
        }
        func progress(_ item: NSMetadataItem) -> Progress {
            let down = item.value(forAttribute: NSMetadataUbiquitousItemPercentDownloadedKey) as? NSNumber
            let up = item.value(forAttribute: NSMetadataUbiquitousItemPercentUploadedKey) as? NSNumber
            let downloading = item.value(forAttribute: NSMetadataUbiquitousItemIsDownloadingKey) as? Bool ?? false
            let uploading = item.value(forAttribute: NSMetadataUbiquitousItemIsUploadingKey) as? Bool ?? false
            return Progress(
                downloaded: downloading ? down?.doubleValue : nil, uploaded: uploading ? up?.doubleValue : nil)
        }
        var items: [NSMetadataItem] = []
        if gathered, let query = note.object as? NSMetadataQuery {
            query.disableUpdates()
            items = (query.results as? [NSMetadataItem]) ?? []
            query.enableUpdates()
        } else {
            for key in [NSMetadataQueryUpdateAddedItemsKey, NSMetadataQueryUpdateChangedItemsKey] {
                items += (note.userInfo?[key] as? [NSMetadataItem]) ?? []
            }
            heard.gone = ((note.userInfo?[NSMetadataQueryUpdateRemovedItemsKey] as? [NSMetadataItem]) ?? [])
                .compactMap(path)
        }
        for item in items {
            if let path = path(item) { heard.moving[path] = progress(item) }
        }
        return heard
    }
}

/// Hears of changes inside one folder from the system's file coordination:
/// whatever another process writes there under coordination, which is how
/// iCloud writes.
///
/// It implements only the notices. It asks for nothing and holds nothing,
/// so no writer ever waits on Ferry.
final class FolderPresenter: NSObject, NSFilePresenter, @unchecked Sendable {
    // Both are set once, before the presenter is registered.
    let presentedItemURL: URL?
    let presentedItemOperationQueue: OperationQueue
    private let batcher: ChangeBatcher

    init(folder: String, batcher: ChangeBatcher) {
        presentedItemURL = URL(fileURLWithPath: folder, isDirectory: true)
        self.batcher = batcher
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        queue.name = "ferry.cloud.presenter"
        presentedItemOperationQueue = queue
    }

    private func tell(_ url: URL) {
        batcher.changed(ICloudNames.spellings(of: url.path(percentEncoded: false)))
    }

    func presentedSubitemDidChange(at url: URL) { tell(url) }
    func presentedSubitemDidAppear(at url: URL) { tell(url) }

    func presentedSubitem(at oldURL: URL, didMoveTo newURL: URL) {
        tell(oldURL)
        tell(newURL)
    }

    func accommodatePresentedSubitemDeletion(at url: URL, completionHandler: @escaping @Sendable ((any Error)?) -> Void)
    {
        tell(url)
        completionHandler(nil)
    }

    func presentedItemDidChange() {
        if let url = presentedItemURL { tell(url.appending(path: ".")) }
    }
}

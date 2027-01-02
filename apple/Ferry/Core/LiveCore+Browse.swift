import FerryCore
import Foundation

/// Browse, Operations and the loopback player on the real core: each call
/// forwards to the generated `Core` (ARCHITECTURE §9.7).
///
/// Nothing here does the core's work for it any more: a save too large
/// for one piece of bytes is the core's save stream, and files from
/// outside are the core's queued import.
extension LiveCore {
    // MARK: How a folder is shown

    func folderView(locationId: Int64, path: String) async throws -> FolderViewSettings {
        try await running().folderView(locationId: locationId, path: path)
    }

    func setFolderView(locationId: Int64, path: String, settings: FolderViewSettings) async throws {
        try await running().setFolderView(locationId: locationId, path: path, settings: settings)
    }

    func setShowHidden(locationId: Int64, show: Bool) async throws {
        try await running().setShowHidden(locationId: locationId, show: show)
    }

    // MARK: Recents and favourites

    func recents(folders: Bool?, limit: UInt32) async throws -> [RecentPlace] {
        try await running().recents(folders: folders, limit: limit)
    }

    func noteRecent(locationId: Int64, path: String, isFolder: Bool) async throws {
        try await running().noteRecent(locationId: locationId, path: path, isFolder: isFolder)
    }

    func removeRecent(locationId: Int64, path: String) async throws -> Bool {
        try await running().removeRecent(locationId: locationId, path: path)
    }

    func clearRecents() async throws {
        try await running().clearRecents()
    }

    func favourites() async throws -> [FavouritePlace] {
        try await running().favourites()
    }

    func addFavourite(locationId: Int64, path: String) async throws -> FavouritePlace {
        try await running().addFavourite(locationId: locationId, path: path)
    }

    func removeFavourite(locationId: Int64, path: String) async throws -> Bool {
        try await running().removeFavourite(locationId: locationId, path: path)
    }

    func reorderFavourites(order: [Int64]) async throws {
        try await running().reorderFavourites(order: order)
    }

    // MARK: Reading

    func readingPlace(locationId: Int64, path: String) async throws -> ReadingPlace {
        try await running().readingPlace(locationId: locationId, path: path)
    }

    func readingUnderWay(limit: UInt32) async throws -> [ReadingUnderWay] {
        try await running().readingUnderWay(limit: limit)
    }

    func removeReadingUnderWay(locationId: Int64, path: String) async throws {
        try await running().removeReadingUnderWay(locationId: locationId, path: path)
    }

    func readingDocuments() async throws -> [ReadingDocument] {
        try await running().readingDocuments()
    }

    func forgetReadingPlace(locationId: Int64, path: String) async throws {
        try await running().forgetReadingPlace(locationId: locationId, path: path)
    }

    func readingPace(locationId: Int64, path: String, ms: UInt64, pages: UInt32) async throws -> UInt64? {
        try await running().readingPace(locationId: locationId, path: path, ms: ms, pages: pages)
    }

    func setReadingPlace(locationId: Int64, path: String, place: ReadingPlace, chosen: Bool) async throws {
        try await running().setReadingPlace(locationId: locationId, path: path, place: place, chosen: chosen)
    }

    func readingBookmarks(locationId: Int64, path: String) async throws -> [UInt32] {
        try await running().readingBookmarks(locationId: locationId, path: path)
    }

    func setReadingBookmark(locationId: Int64, path: String, page: UInt32, on: Bool) async throws -> [UInt32] {
        try await running().setReadingBookmark(locationId: locationId, path: path, page: page, on: on)
    }

    // MARK: One item

    func stat(locationId: Int64, path: String) async throws -> FileEntry {
        try await running().stat(locationId: locationId, path: path)
    }

    func measure(locationId: Int64, paths: [String]) async throws -> SelectionSize {
        try await running().measure(locationId: locationId, paths: paths)
    }

    func checksum(locationId: Int64, path: String) async throws -> String {
        try await running().checksum(locationId: locationId, path: path)
    }

    func browseSetting(key: String) async -> String? {
        try? await running().settingJson(key: key)
    }

    // MARK: Search

    func search(locationId: Int64, path: String, query: String, includeHidden: Bool) async throws
        -> any SearchRunProtocol
    {
        try running().search(locationId: locationId, path: path, query: query, includeHidden: includeHidden)
    }

    // MARK: Immediate operations

    func createFolder(locationId: Int64, path: String) async throws -> FileEntry {
        try await running().createFolder(locationId: locationId, path: path)
    }

    func rename(locationId: Int64, from: String, to: String) async throws -> FileEntry {
        try await running().rename(locationId: locationId, from: from, to: to)
    }

    // MARK: The queue

    func queueCopy(from: Int64, paths: [String], to: ItemPlace, clash: ClashPolicy) async throws -> TransferRecord {
        try running().queueCopy(
            sourceLocationId: from, paths: paths, destLocationId: to.locationId, destFolder: to.path, clash: clash)
    }

    func queueMove(from: Int64, paths: [String], to: ItemPlace, clash: ClashPolicy) async throws -> TransferRecord {
        try running().queueMove(
            sourceLocationId: from, paths: paths, destLocationId: to.locationId, destFolder: to.path, clash: clash)
    }

    func queueDelete(locationId: Int64, paths: [String]) async throws -> TransferRecord {
        try running().queueDelete(locationId: locationId, paths: paths)
    }

    func queueDuplicate(locationId: Int64, path: String) async throws -> TransferRecord {
        try running().queueDuplicate(locationId: locationId, path: path)
    }

    func queueCompress(locationId: Int64, paths: [String]) async throws -> TransferRecord {
        try await running().queueCompress(locationId: locationId, paths: paths, dest: nil)
    }

    func queueExtract(archive: ItemPlace) async throws -> TransferRecord {
        try await running().queueExtract(archive: archive, entries: [], dest: nil, clash: .keepBoth)
    }

    func transfers(after: Int64?, limit: UInt32) async throws -> TransferPage {
        try await running().transfers(after: after, limit: limit)
    }

    func transferReport(id: Int64) async -> TransferReport? {
        try? running().transferReport(id: id)
    }

    func queueSummary() async throws -> QueueSummary {
        try await running().queueSummary()
    }

    func pauseTransfer(id: Int64) async throws -> TransferRecord {
        try running().pauseTransfer(id: id)
    }

    func resumeTransfer(id: Int64) async throws -> TransferRecord {
        try running().resumeTransfer(id: id)
    }

    func cancelTransfer(id: Int64) async throws -> TransferRecord {
        try running().cancelTransfer(id: id)
    }

    func answerClash(id: Int64, choice: ClashChoice, applyToRest: Bool) async throws {
        try running().answerClash(id: id, choice: choice, applyToRest: applyToRest)
    }

    func useMobileData(id: Int64) async throws {
        try running().useMobileData(id: id)
    }

    func removeTransfer(id: Int64) async throws {
        try running().removeTransfer(id: id)
    }

    func clearFinishedTransfers() async throws -> UInt64 {
        try running().clearFinishedTransfers()
    }

    // MARK: Thumbnails

    func thumbnail(item: BrowseItem, large: Bool, priority: Int32) async throws -> ThumbnailRef? {
        let core = try running()
        // The core makes no pictures itself (SPEC §9.6): it is handed the
        // system's thumbnail service the first time a thumbnail is wanted.
        ThumbnailMakerService.install(on: core)
        // A picture that may not be fetched on this network waits in the
        // core (SPEC §9.6), and cancelling a Swift task does not end the
        // call it is in: the row that goes has to say so.
        let wait = try core.thumbnailWait(
            locationId: item.locationId, path: item.path, large: large, size: item.size,
            modifiedMs: item.modifiedMs, version: item.version, priority: priority)
        return try await withTaskCancellationHandler {
            try await wait.answer()
        } onCancel: {
            wait.cancel()
        }
    }

    func storeHasThumbnails(locationId: Int64) async -> Bool {
        (try? await running().storeHasThumbnails(locationId: locationId)) ?? false
    }

    // MARK: iCloud Drive

    func cloudStatus(locationId: Int64, path: String) async throws -> CloudItem? {
        try await running().cloudStatus(locationId: locationId, path: path)
    }

    func cloudDownload(locationId: Int64, path: String) async throws {
        try await running().cloudDownload(locationId: locationId, path: path)
    }

    func cloudEvict(locationId: Int64, path: String) async throws {
        try await running().cloudEvict(locationId: locationId, path: path)
    }

    // MARK: The loopback player

    func playAddress(locationId: Int64, path: String) async throws -> PlayableFile {
        try await running().playAddress(locationId: locationId, path: path)
    }

    func playRenew(registration: UInt64) async throws {
        try running().playRenew(registration: registration)
    }

    func playRelease(registration: UInt64) async -> Bool {
        (try? running().playRelease(registration: registration)) ?? false
    }

    func playRecover() async throws -> Bool {
        try await running().playRecover()
    }

    // MARK: Opening and saving (SPEC §9.3)

    func openFile(item: BrowseItem, progress: @escaping @Sendable (Double) -> Void) async throws
        -> OpenedFile
    {
        let core = try running()
        // A vault's file that fits is read into memory, so that looking at
        // it writes nothing decrypted to the device. A larger one goes the
        // core's way: to a working copy the core deletes when the vault
        // locks (SPEC §10.5).
        let location = try await core.location(id: item.locationId)
        if location.kind == .vault, let size = item.size, size <= LiveBrowse.memoryLimit {
            let entry = try await core.stat(locationId: item.locationId, path: item.path)
            let data = try await readWhole(core: core, item: item, size: entry.size, progress: progress)
            return OpenedFile(
                item: item, content: .memory(data), inPlace: false,
                seen: FileStamp(entry, place: location.placeNumber))
        }
        let job = try core.openFile(locationId: item.locationId, path: item.path)
        let id = job.id()
        let events = events()
        let follow = Task {
            for await event in events {
                if case .openProgress(let run, let done, let total) = event, run == id, let total, total > 0 {
                    progress(Double(done) / Double(total))
                }
            }
        }
        defer { follow.cancel() }
        let copy = try await withTaskCancellationHandler {
            try await job.wait()
        } onCancel: {
            job.cancel()
        }
        progress(1)
        return OpenedFile(
            item: item, content: .file(URL(fileURLWithPath: copy.localPath)), inPlace: copy.inPlace,
            seen: FileStamp(copy.opened), workingCopy: copy.inPlace ? nil : copy.id)
    }

    func saveFile(_ file: OpenedFile, content: Data, rule: SaveRule) async throws -> OpenedFile {
        let core = try running()
        let mode: SaveMode =
            switch rule {
            case .ifUnchanged: .ifUnchanged
            case .keepBoth: .conflictCopy
            case .overwrite: .overwrite
            }
        let result: SaveResult
        if let id = file.workingCopy, let url = file.url {
            // The core saves the working copy itself: the new file appears
            // only when complete, and the check against what was opened is
            // the core's.
            try content.write(to: url, options: .atomic)
            result = try await core.saveWorkingCopy(id: id, mode: mode)
        } else {
            let opened = FileVersion(
                size: file.seen.size, modifiedMs: file.seen.modifiedMs, version: file.seen.version,
                place: file.seen.place)
            if content.count <= LiveBrowse.smallLimit, !(await isInsideVault(file.item.locationId, core: core)) {
                result = try await core.saveSmall(
                    locationId: file.item.locationId, path: file.item.path, bytes: content, opened: opened, mode: mode)
            } else {
                // More than crosses as one piece of bytes, or a vault's
                // file of any size: streamed, so that what is being saved
                // is never a file on this device (`saveStreamed`).
                result = try await saveStreamed(file, content: content, opened: opened, mode: mode, core: core)
            }
        }
        guard result.saved, let item = result.item else {
            throw FerryError.Conflict(
                detail: ErrorDetail(
                    code: BrowseCode.saveChanged, retryable: false, path: file.item.path, message: nil))
        }
        var saved = file
        saved.item = item
        saved.seen = result.version.map(FileStamp.init) ?? FileStamp(item)
        if case .memory = file.content { saved.content = .memory(content) }
        if result.asCopy, let id = file.workingCopy {
            // What was saved is a new file beside the original. The working
            // copy belongs to the original, which was not changed: it goes,
            // and the editor carries on with the copy from memory.
            try? await core.discardWorkingCopy(id: id)
            saved.workingCopy = nil
            saved.content = .memory(content)
        }
        return saved
    }

    func closeFile(_ file: OpenedFile) async {
        // A working copy stays for the next open and the core removes it
        // after seven days (SPEC §9.3 step 5); a device file and bytes in
        // memory leave nothing behind.
    }

    func readHead(locationId: Int64, path: String, length: UInt64) async throws -> Data {
        try await running().readRange(
            locationId: locationId, path: path, offset: 0, length: min(length, UInt64(LiveBrowse.smallLimit)))
    }

    // MARK: New files, and inside a zip

    func isWritable(locationId: Int64) async -> Bool {
        (try? await running().isWritable(locationId: locationId)) ?? true
    }

    func createFile(locationId: Int64, folder: String, name: String, content: Data) async throws -> BrowseItem {
        try await running().newFile(locationId: locationId, folder: folder, name: name, contents: content)
    }

    func listArchive(archive: ItemPlace, inner: String) async throws -> ArchiveListing {
        let page = try await running().listArchive(archive: archive, innerPath: inner, sort: nil)
        return ArchiveListing(
            entries: page.items.map {
                ArchiveEntry(
                    path: $0.path, name: $0.name, isFolder: $0.kind == .folder, size: $0.size,
                    modifiedMs: $0.modifiedMs)
            },
            refused: Int(page.refused))
    }

    func openArchiveEntry(archive: ItemPlace, entry: String) async throws -> URL {
        URL(fileURLWithPath: try await running().openArchiveEntry(archive: archive, entry: entry))
    }

    // MARK: Imports

    func importFiles(_ urls: [URL], to folder: ItemPlace) async throws -> TransferRecord {
        let core = try running()
        // A picker's leave to read a file ends with the call that gave
        // it, so each file is copied into Ferry's own storage first, and
        // the queue copies from there (docs/handoff/core-gaps.md).
        let staging = try ImportStaging.make()
        var paths: [String] = []
        do {
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let copy = ImportStaging.free(url.lastPathComponent, in: staging)
                try FileManager.default.copyItem(at: url, to: copy)
                paths.append(copy.path(percentEncoded: false))
            }
            let job = try core.queueImport(
                localPaths: paths, destLocationId: folder.locationId, destFolder: folder.path, clash: .ask)
            ImportStaging.removeWhenFinished(staging, job: job.id, core: core)
            return job
        } catch {
            try? FileManager.default.removeItem(at: staging)
            throw error
        }
    }

    // MARK: How these work

    /// Saves through the core's save stream (`begin_save`): the content
    /// goes over in pieces straight into the store's own write, which for
    /// a vault is the encrypting writer. Nothing is written to this
    /// device on the way, and the file there is the old one until the
    /// new one is whole (ARCHITECTURE §9.1). The check against what was
    /// opened, and the name of a conflict copy, are the core's.
    private func saveStreamed(
        _ file: OpenedFile, content: Data, opened: FileVersion, mode: SaveMode, core: Core
    ) async throws -> SaveResult {
        let stream = try await core.beginSave(
            locationId: file.item.locationId, path: file.item.path, opened: opened, mode: mode,
            size: UInt64(content.count))
        if mode == .ifUnchanged, stream.changed() {
            // Changed since it was opened: nothing is sent, and the
            // editor makes its three offers (SPEC §22.2).
            stream.abort()
            throw FerryError.Conflict(
                detail: ErrorDetail(
                    code: BrowseCode.saveChanged, retryable: false, path: file.item.path, message: nil))
        }
        do {
            let limit = max(1, Int(stream.pieceLimit()))
            var offset = content.startIndex
            while offset < content.endIndex {
                try Task.checkCancellation()
                let end = min(offset + limit, content.endIndex)
                try await stream.write(bytes: content.subdata(in: offset..<end))
                offset = end
            }
            return try await stream.commit()
        } catch {
            // Given up: the file that was there stays.
            stream.abort()
            throw error
        }
    }

    /// Whether a location is the inside of a vault.
    private func isInsideVault(_ locationId: Int64, core: Core) async -> Bool {
        guard let all = try? await core.locations() else { return false }
        return all.first { $0.id == locationId }?.vaultId != nil
    }

    private func readWhole(
        core: Core, item: BrowseItem, size: UInt64?, progress: @escaping @Sendable (Double) -> Void
    ) async throws -> Data {
        let total = size ?? 0
        var data = Data(capacity: Int(total))
        var offset: UInt64 = 0
        let step = UInt64(LiveBrowse.smallLimit)
        while offset < total {
            try Task.checkCancellation()
            let piece = try await core.readRange(
                locationId: item.locationId, path: item.path, offset: offset, length: min(step, total - offset))
            if piece.isEmpty { break }
            data.append(piece)
            offset += UInt64(piece.count)
            progress(Double(offset) / Double(max(total, 1)))
        }
        progress(1)
        return data
    }
}

extension FileStamp {
    init(_ version: FileVersion) {
        self.init(
            size: version.size, modifiedMs: version.modifiedMs, version: version.version, place: version.place)
    }
}

/// What `LiveCore`'s seams share. Not for views.
enum LiveBrowse {
    /// The most that crosses the boundary as bytes (ARCHITECTURE §9.1).
    static let smallLimit = 1024 * 1024
    /// The largest vault file held in memory for a viewer. Film and music
    /// do not come this way: they stream (SPEC §9.5).
    static let memoryLimit: UInt64 = 64 * 1024 * 1024

    /// Waits for a file job, cancelling it if the waiting task is cancelled.
    static func waiting(for job: FileJob) async throws -> FileReport {
        try await withTaskCancellationHandler {
            try await job.wait()
        } onCancel: {
            job.cancel()
        }
    }

    static func item(_ entry: FileEntry, locationId: Int64) -> BrowseItem {
        let kind: ItemKind =
            switch entry.kind {
            case .file: .file
            case .folder: .folder
            case .link: .link
            case .other: .other
            }
        return BrowseItem(
            locationId: locationId, path: entry.path, name: entry.name, kind: kind, size: entry.size,
            modifiedMs: entry.modifiedMs, version: entry.version, storeId: entry.storeId, hidden: entry.hidden,
            readOnly: entry.readOnly, extension: kind == .folder ? "" : FileNames.extension(of: entry.name),
            mark: nil, source: nil, isShare: entry.share)
    }
}

/// Where files from outside wait for the queue: a folder of Ferry's own
/// for each import, protected like the rest of its storage, removed when
/// the job has ended however it ended.
enum ImportStaging {
    static var root: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appending(path: "Imports", directoryHint: .isDirectory)
    }

    static func make() throws -> URL {
        let folder = root.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        // Not the user's data a second time in a backup: it is on its way somewhere.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var marked = root
        try? marked.setResourceValues(values)
        return folder
    }

    /// A name in the folder nothing has yet: two picked files may share one.
    static func free(_ name: String, in folder: URL) -> URL {
        var attempt = 1
        while true {
            let candidate = folder.appending(path: FileNames.numbered(name, attempt))
            if !FileManager.default.fileExists(atPath: candidate.path(percentEncoded: false)) { return candidate }
            attempt += 1
        }
    }

    /// Removes an import's files once its job is done or cancelled. A
    /// paused or failed job keeps them: it may be resumed or tried again.
    static func removeWhenFinished(_ folder: URL, job: Int64, core: Core) {
        Task.detached(priority: .utility) {
            while true {
                try? await Task.sleep(for: .seconds(1))
                guard let all = try? await core.transfers(after: nil, limit: 500).transfers else { continue }
                guard let record = all.first(where: { $0.id == job }) else { break }
                if record.state == .done || record.state == .cancelled { break }
                // Failed: the files stay for Try Again, until the next launch.
                if record.state == .failed { return }
            }
            try? FileManager.default.removeItem(at: folder)
        }
    }

    /// Removes what an earlier session left: folders no unfinished job
    /// still reads from.
    static func sweep(core: Core) async {
        guard let folders = try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil),
            !folders.isEmpty, let all = try? await core.transfers(after: nil, limit: 500).transfers
        else { return }
        let wanted = all.filter { ![.done, .failed, .cancelled].contains($0.state) }.flatMap(\.sourcePaths)
        for folder in folders {
            let prefix = folder.path(percentEncoded: false)
            if !wanted.contains(where: { $0.hasPrefix(prefix) }) { try? FileManager.default.removeItem(at: folder) }
        }
    }
}

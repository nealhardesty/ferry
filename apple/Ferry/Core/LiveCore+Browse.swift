import FerryCore
import Foundation

/// Browse, Operations and the loopback player on the real core: each call
/// forwards to the generated `Core` (ARCHITECTURE §9.7).
///
/// Two seams remain, each saying which export would replace it: imports
/// (`importFile`) and saving more than 1 MB without a working copy
/// (`saveThroughUpload`).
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
        return try await core.thumbnail(
            locationId: item.locationId, path: item.path, large: large, size: item.size,
            modifiedMs: item.modifiedMs, version: item.version, priority: priority)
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
            return OpenedFile(item: item, content: .memory(data), inPlace: false, seen: FileStamp(entry))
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
        } else if content.count <= LiveBrowse.smallLimit {
            result = try await core.saveSmall(
                locationId: file.item.locationId, path: file.item.path, bytes: content,
                opened: FileVersion(size: file.seen.size, modifiedMs: file.seen.modifiedMs, version: file.seen.version),
                mode: mode)
        } else {
            // A device file opened in place, or a vault's file held in
            // memory, too large to cross as bytes: see `saveThroughUpload`.
            return try await saveThroughUpload(file, content: content, rule: rule, core: core)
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

    // MARK: Seam: imports
    //
    // Until the core has a queued import of files handed over by the
    // system's pickers and by drops: each is uploaded at once, under a
    // numbered name if its own is taken.

    func importFile(localURL: URL, to folder: ItemPlace) async throws -> String {
        let core = try running()
        let scoped = localURL.startAccessingSecurityScopedResource()
        defer { if scoped { localURL.stopAccessingSecurityScopedResource() } }
        let name = localURL.lastPathComponent
        var attempt = 1
        while true {
            let candidate = FileNames.numbered(name, attempt)
            let path = FileNames.join(folder.path, candidate)
            let job = try core.upload(
                localPath: localURL.path(percentEncoded: false), locationId: folder.locationId, path: path,
                overwrite: false)
            do {
                _ = try await LiveBrowse.waiting(for: job)
                return path
            } catch let error as FerryError where error.kind() == .conflict && attempt < 200 {
                attempt += 1
            }
        }
    }

    // MARK: How these work

    /// Saves more than 1 MB to a file that has no working copy: a device
    /// file opened in place, or a vault's file held in memory. The core's
    /// `save_small` stops at 1 MB and `save_working_copy` needs a working
    /// copy, so this checks the file itself and uploads through a
    /// protected scratch file, which is removed at once. Seam: a
    /// `save_bytes` without the limit, or a stream, would replace it.
    private func saveThroughUpload(
        _ file: OpenedFile, content: Data, rule: SaveRule, core: Core
    ) async throws -> OpenedFile {
        var item = file.item
        if rule != .overwrite {
            let current = try? await core.stat(locationId: item.locationId, path: item.path)
            let changed = current.map { !file.seen.matches(FileStamp($0)) } ?? false
            if changed {
                switch rule {
                case .ifUnchanged:
                    throw FerryError.Conflict(
                        detail: ErrorDetail(
                            code: BrowseCode.saveChanged, retryable: false, path: item.path, message: nil))
                case .keepBoth:
                    item = try await conflictCopy(of: item, core: core)
                case .overwrite:
                    break
                }
            }
        }
        let scratch = FileManager.default.temporaryDirectory.appending(path: "save-\(UUID().uuidString)")
        try content.write(to: scratch, options: [.atomic, .completeFileProtection])
        defer { try? FileManager.default.removeItem(at: scratch) }
        let job = try core.upload(
            localPath: scratch.path(percentEncoded: false), locationId: item.locationId, path: item.path,
            overwrite: true)
        _ = try await LiveBrowse.waiting(for: job)
        let entry = try await core.stat(locationId: item.locationId, path: item.path)
        var saved = file
        saved.item = LiveBrowse.item(entry, locationId: item.locationId)
        saved.seen = FileStamp(entry)
        if case .memory = file.content { saved.content = .memory(content) }
        return saved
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

    /// The name of §6.7 for a copy saved beside a file that changed:
    /// `notes (conflict, iPhone, 2026-12-22 14.32).md`, the time in UTC.
    private func conflictCopy(of item: BrowseItem, core: Core) async throws -> BrowseItem {
        let device = (try? await core.settingText(key: "general.device_name")) ?? nil
        let side = device.flatMap { $0.isEmpty ? nil : $0 } ?? "this device"
        let name = FileNames.conflictCopy(of: item.name, side: side, at: Date())
        let path = FileNames.join(FileNames.parent(of: item.path), name)
        return BrowseItem(
            locationId: item.locationId, path: path, name: name, kind: item.kind, size: item.size,
            modifiedMs: item.modifiedMs, version: nil, storeId: nil, hidden: item.hidden, readOnly: false,
            extension: item.extension, mark: nil, source: nil)
    }
}

extension FileStamp {
    init(_ version: FileVersion) {
        self.init(size: version.size, modifiedMs: version.modifiedMs, version: version.version)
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
            mark: nil, source: nil)
    }
}

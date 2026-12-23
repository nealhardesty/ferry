import CryptoKit
import FerryCore
import Foundation

/// Browse, Operations and the loopback player on the real core: each call
/// forwards to the generated `Core` (ARCHITECTURE §9.7).
///
/// The seams at the end are built from the calls at once, and say which
/// export would replace them.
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

    // MARK: Seam: opening and saving
    //
    // Until `open_file` and `save_working_copy` are exported: a device
    // file is opened where it is, a remote one is fetched with `download`
    // into a working folder in Application Support, and a vault's file is
    // read into memory with `read_range`, so nothing of it is written to
    // the device (SPEC §10.5).

    func openFile(item: BrowseItem, progress: @escaping @Sendable (Double) -> Void) async throws
        -> OpenedFile
    {
        let core = try running()
        let location = try await core.location(id: item.locationId)
        let entry = try await core.stat(locationId: item.locationId, path: item.path)
        let seen = FileStamp(entry)
        switch location.kind {
        case .device:
            let url = URL(fileURLWithPath: location.path, isDirectory: true).appending(path: item.path)
            progress(1)
            return OpenedFile(item: item, content: .file(url), inPlace: true, seen: seen)
        case .vault:
            let data = try await readWhole(core: core, item: item, size: entry.size, progress: progress)
            return OpenedFile(item: item, content: .memory(data), inPlace: false, seen: seen)
        case .remote, .iCloud:
            let url = try await fetchWorkingCopy(core: core, item: item, seen: seen, progress: progress)
            return OpenedFile(item: item, content: .file(url), inPlace: false, seen: seen)
        }
    }

    func saveFile(_ file: OpenedFile, content: Data, rule: SaveRule) async throws -> OpenedFile {
        let core = try running()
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
        if content.count <= LiveBrowse.smallLimit {
            _ = try await core.writeSmall(
                locationId: item.locationId, path: item.path, content: content, overwrite: true)
        } else {
            // Larger than the boundary carries as bytes: through a file.
            let scratch = FileManager.default.temporaryDirectory.appending(path: "save-\(UUID().uuidString)")
            try content.write(to: scratch, options: [.atomic, .completeFileProtection])
            defer { try? FileManager.default.removeItem(at: scratch) }
            let job = try core.upload(
                localPath: scratch.path(percentEncoded: false), locationId: item.locationId, path: item.path,
                overwrite: true)
            _ = try await LiveBrowse.waiting(for: job)
        }
        let entry = try await core.stat(locationId: item.locationId, path: item.path)
        var saved = file
        saved.item = LiveBrowse.item(entry, locationId: item.locationId)
        saved.seen = FileStamp(entry)
        switch file.content {
        case .memory:
            saved.content = .memory(content)
        case .file(let url):
            if !file.inPlace, item.path == file.item.path {
                // Keep the working copy in step, so the next open is instant.
                try? content.write(to: url, options: .atomic)
                LiveBrowse.writeStamp(saved.seen, beside: url)
            }
        }
        return saved
    }

    func closeFile(_ file: OpenedFile) async {
        // A working copy stays for the next open (SPEC §9.7) and is swept
        // after seven days; a device file and bytes in memory leave nothing.
        LiveBrowse.sweepWorkingCopies()
    }

    func readHead(locationId: Int64, path: String, length: UInt64) async throws -> Data {
        try await running().readRange(
            locationId: locationId, path: path, offset: 0, length: min(length, UInt64(LiveBrowse.smallLimit)))
    }

    // MARK: Seam: new files and imports

    func createFile(locationId: Int64, path: String, content: Data) async throws -> FileEntry {
        try await running().writeSmall(locationId: locationId, path: path, content: content, overwrite: false)
    }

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

    // MARK: Seam: inside a zip

    func listArchive(archive: ItemPlace, inner: String) async throws -> [ArchiveEntry] {
        throw NotBuilt.error("archive-listing")
    }

    // MARK: How the seams work

    private func readWhole(
        core: Core, item: BrowseItem, size: UInt64?, progress: @escaping @Sendable (Double) -> Void
    ) async throws -> Data {
        let total = size ?? 0
        guard total <= LiveBrowse.memoryLimit else {
            throw FerryError.Unsupported(
                detail: ErrorDetail(code: BrowseCode.tooLarge, retryable: false, path: item.path, message: nil))
        }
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

    private func fetchWorkingCopy(
        core: Core, item: BrowseItem, seen: FileStamp, progress: @escaping @Sendable (Double) -> Void
    ) async throws -> URL {
        let folder = try LiveBrowse.workingFolder(for: item)
        let url = folder.appending(path: item.name)
        if FileManager.default.fileExists(atPath: url.path(percentEncoded: false)),
            LiveBrowse.readStamp(beside: url) == seen
        {
            // Opened again unchanged: not fetched again (SPEC §9.7).
            progress(1)
            return url
        }
        let job = try core.download(
            locationId: item.locationId, path: item.path, localPath: url.path(percentEncoded: false),
            overwrite: true)
        let id = job.id()
        let events = events()
        let follow = Task {
            for await event in events {
                if case .fileProgress(let run, let moved) = event, run == id, let total = moved.bytesTotal, total > 0 {
                    progress(Double(moved.bytesDone) / Double(total))
                }
            }
        }
        defer { follow.cancel() }
        _ = try await LiveBrowse.waiting(for: job)
        LiveBrowse.writeStamp(seen, beside: url)
        progress(1)
        return url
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

    // MARK: Working copies (SPEC §9.3)

    /// Application Support is not purged by the system (ARCHITECTURE §10.1).
    static func workingRoot() throws -> URL {
        try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        .appending(path: "Opened", directoryHint: .isDirectory)
    }

    /// `Opened/<location>/<hash of the path>/`, so a viewer sees the file
    /// under its real name and two files of one name do not meet.
    static func workingFolder(for item: BrowseItem) throws -> URL {
        let digest = SHA256.hash(data: Data(item.path.utf8)).prefix(12).map { String(format: "%02x", $0) }.joined()
        let folder = try workingRoot().appending(path: "\(item.locationId)/\(digest)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    private static func stampURL(beside url: URL) -> URL {
        url.deletingLastPathComponent().appending(path: ".ferry-stamp")
    }

    static func writeStamp(_ stamp: FileStamp, beside url: URL) {
        let text = [stamp.size.map(String.init), stamp.modifiedMs.map(String.init), stamp.version]
            .map { $0 ?? "" }.joined(separator: "\n")
        try? Data(text.utf8).write(to: stampURL(beside: url), options: .atomic)
    }

    static func readStamp(beside url: URL) -> FileStamp? {
        guard let text = try? String(contentsOf: stampURL(beside: url), encoding: .utf8) else { return nil }
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        guard lines.count == 3 else { return nil }
        return FileStamp(
            size: UInt64(lines[0]), modifiedMs: Int64(lines[1]), version: lines[2].isEmpty ? nil : lines[2])
    }

    /// Removes working copies not opened for seven days (SPEC §9.3 step 5).
    /// Nothing here holds unsaved changes: the editor keeps its text in
    /// memory until a save succeeds.
    static func sweepWorkingCopies(now: Date = Date()) {
        let manager = FileManager.default
        guard let root = try? workingRoot(),
            let locations = try? manager.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
        else { return }
        let limit = now.addingTimeInterval(-7 * 24 * 3600)
        for location in locations {
            let folders =
                (try? manager.contentsOfDirectory(
                    at: location, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
            for folder in folders {
                let touched = (try? folder.resourceValues(forKeys: [.contentModificationDateKey]))?
                    .contentModificationDate
                if let touched, touched < limit {
                    try? manager.removeItem(at: folder)
                }
            }
        }
    }
}

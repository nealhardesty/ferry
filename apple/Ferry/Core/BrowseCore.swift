import FerryCore
import Foundation

/// What Browse, the viewers, the editor, Transfers and Search ask of the
/// core (ARCHITECTURE §9.2: "Browse", "Operations", and the loopback address
/// of "Server").
///
/// It is its own protocol, composed into `CoreClient`, so that the two
/// halves of the app can each add calls without editing the same lines.
/// `LiveCore+Browse.swift` forwards to the generated `Core`;
/// `PreviewCore+Browse.swift` answers from `PreviewWorld`, a small file
/// system in memory.
///
/// Three groups at the end are **seams**: the core does not export them
/// yet (ARCHITECTURE §9.7, "Not exported yet"), so `LiveCore` builds them
/// from the nearest calls it has. Each says what it stands in for.
protocol BrowseCore: Sendable {
    // MARK: How a folder is shown (SPEC §17.4)

    func folderView(locationId: Int64, path: String) async throws -> FolderViewSettings
    func setFolderView(locationId: Int64, path: String, settings: FolderViewSettings) async throws
    /// Remembered for the whole location, on its root (SPEC §9.7).
    func setShowHidden(locationId: Int64, show: Bool) async throws

    // MARK: Recents and favourites

    func recents(folders: Bool?, limit: UInt32) async throws -> [RecentPlace]
    func noteRecent(locationId: Int64, path: String, isFolder: Bool) async throws
    @discardableResult
    func removeRecent(locationId: Int64, path: String) async throws -> Bool
    func clearRecents() async throws
    func favourites() async throws -> [FavouritePlace]
    @discardableResult
    func addFavourite(locationId: Int64, path: String) async throws -> FavouritePlace
    @discardableResult
    func removeFavourite(locationId: Int64, path: String) async throws -> Bool
    func reorderFavourites(order: [Int64]) async throws

    // MARK: Reading (SPEC §22.10)

    /// Where a document was left; a new one is at its first page in the
    /// layout last chosen for any. Inside a vault it is held in memory until
    /// the lock.
    func readingPlace(locationId: Int64, path: String) async throws -> ReadingPlace
    /// `chosen`: the person just chose this layout, for new ones to follow.
    func setReadingPlace(locationId: Int64, path: String, place: ReadingPlace, chosen: Bool) async throws
    /// Documents begun and not finished, the last read first; the core keeps
    /// the rules of Recents, and nothing of a vault is among them.
    func readingUnderWay(limit: UInt32) async throws -> [ReadingUnderWay]
    /// Out of that list until it is read again; its place is kept.
    func removeReadingUnderWay(locationId: Int64, path: String) async throws
    /// Every document whose place is kept, none of a vault: of any other
    /// nothing may stay in the app's cache.
    func readingDocuments() async throws -> [ReadingDocument]
    /// For a document that is no longer at its path; its bookmarks stay.
    func forgetReadingPlace(locationId: Int64, path: String) async throws
    /// Notes that some pages took this long, and answers how long one takes
    /// here, once there is enough to go by. With no pages it only answers.
    func readingPace(locationId: Int64, path: String, ms: UInt64, pages: UInt32) async throws -> UInt64?
    /// The bookmarked pages, counted from 0.
    func readingBookmarks(locationId: Int64, path: String) async throws -> [UInt32]
    /// Refused inside a vault. Answers with the bookmarks there are now.
    @discardableResult
    func setReadingBookmark(locationId: Int64, path: String, page: UInt32, on: Bool) async throws -> [UInt32]

    // MARK: One item

    func stat(locationId: Int64, path: String) async throws -> FileEntry
    func measure(locationId: Int64, paths: [String]) async throws -> SelectionSize
    func checksum(locationId: Int64, path: String) async throws -> String

    /// A setting's value as JSON text (SPEC §18), or `nil` when it cannot be
    /// read. Browse reads a few: embellishments, the device's name.
    func browseSetting(key: String) async -> String?

    // MARK: Search (SPEC §9.4)

    /// Starts a search by name under a folder. Read it with `nextBatch()`
    /// until that answers `nil`; `cancel()` stops it.
    func search(locationId: Int64, path: String, query: String, includeHidden: Bool) async throws
        -> any SearchRunProtocol

    // MARK: Immediate operations (SPEC §9.1)

    /// A name that is taken is refused with `Conflict`, never replaced.
    func createFolder(locationId: Int64, path: String) async throws -> FileEntry
    func rename(locationId: Int64, from: String, to: String) async throws -> FileEntry

    // MARK: The queue (SPEC §9.2, §9.7)

    func queueCopy(from: Int64, paths: [String], to: ItemPlace, clash: ClashPolicy) async throws -> TransferRecord
    func queueMove(from: Int64, paths: [String], to: ItemPlace, clash: ClashPolicy) async throws -> TransferRecord
    func queueDelete(locationId: Int64, paths: [String]) async throws -> TransferRecord
    func queueDuplicate(locationId: Int64, path: String) async throws -> TransferRecord
    func queueCompress(locationId: Int64, paths: [String]) async throws -> TransferRecord
    func queueExtract(archive: ItemPlace) async throws -> TransferRecord

    func transfers(after: Int64?, limit: UInt32) async throws -> TransferPage
    func transferReport(id: Int64) async -> TransferReport?
    func queueSummary() async throws -> QueueSummary
    @discardableResult
    func pauseTransfer(id: Int64) async throws -> TransferRecord
    @discardableResult
    func resumeTransfer(id: Int64) async throws -> TransferRecord
    @discardableResult
    func cancelTransfer(id: Int64) async throws -> TransferRecord
    func answerClash(id: Int64, choice: ClashChoice, applyToRest: Bool) async throws
    /// "Continue" to a large transfer on mobile data (SPEC §9.7). The other
    /// answer is `cancelTransfer`.
    func useMobileData(id: Int64) async throws
    func removeTransfer(id: Int64) async throws
    @discardableResult
    func clearFinishedTransfers() async throws -> UInt64

    // MARK: Thumbnails (SPEC §9.6)

    /// The thumbnail of a row, or `nil` when the file has none. Cancelling
    /// the task that waits abandons the request.
    func thumbnail(item: BrowseItem, large: Bool, priority: Int32) async throws -> ThumbnailRef?
    /// Whether the location's store makes pictures of its own files
    /// (Google Drive does): there every file is asked about, whatever its
    /// kind, and nothing is downloaded for it. Never true for the inside
    /// of a vault, where the store only ever sees ciphertext.
    func storeHasThumbnails(locationId: Int64) async -> Bool

    // MARK: iCloud Drive (SPEC §8.2)

    /// Where one item's content is, asked of iCloud now.
    func cloudStatus(locationId: Int64, path: String) async throws -> CloudItem?
    /// Download Now. Does not wait for the content.
    func cloudDownload(locationId: Int64, path: String) async throws
    /// Remove Download. Refused (`cloud.not-uploaded`) while iCloud does
    /// not have the file as it is now.
    func cloudEvict(locationId: Int64, path: String) async throws

    // MARK: The loopback player (SPEC §9.5)

    func playAddress(locationId: Int64, path: String) async throws -> PlayableFile
    func playRenew(registration: UInt64) async throws
    @discardableResult
    func playRelease(registration: UInt64) async -> Bool
    func playRecover() async throws -> Bool

    // MARK: Opening and saving (SPEC §9.3)

    /// Makes a file readable by a viewer: in place for a device file, as a
    /// working copy for a remote one, in memory for one inside a vault
    /// (a vault's file too large for that becomes a working copy the core
    /// deletes when the vault locks).
    /// `progress` is called with a fraction from 0 to 1 while it arrives.
    func openFile(item: BrowseItem, progress: @escaping @Sendable (Double) -> Void) async throws
        -> OpenedFile

    /// Saves new content over an opened file. With `.ifUnchanged`, a file
    /// that changed since it was opened is refused with `Conflict`, code
    /// `open.save.changed` (SPEC §9.3 step 4); the caller then asks and
    /// saves again with `.overwrite` or `.keepBoth`.
    func saveFile(_ file: OpenedFile, content: Data, rule: SaveRule) async throws -> OpenedFile

    /// Called when a viewer lets go of a file. A working copy stays for
    /// the next open; the core removes it after seven days.
    func closeFile(_ file: OpenedFile) async

    /// The first bytes of a file, at most 1 MB (ARCHITECTURE §9.1).
    func readHead(locationId: Int64, path: String, length: UInt64) async throws -> Data

    /// Whether a location can be written to at all, so that the app hides
    /// what cannot work there. A location that cannot be asked counts as
    /// writable: the operation itself then says why it failed.
    func isWritable(locationId: Int64) async -> Bool

    // MARK: New files and imports

    /// A new file with this content: text, Markdown or HTML (SPEC §17.1).
    /// Refused with `Conflict` when the name is taken (SPEC §9.1).
    func createFile(locationId: Int64, folder: String, name: String, content: Data) async throws -> BrowseItem

    /// Brings files from outside any location into a folder, as a job in
    /// the queue: progress in Transfers, pause, and the question when a
    /// name is taken (SPEC §9.3). Folders come with everything below them.
    func importFiles(_ urls: [URL], to folder: ItemPlace) async throws -> TransferRecord

    // MARK: Inside a zip (SPEC §9.1, "Open a zip")

    /// The entries directly under `inner` in a zip, from its index alone:
    /// nothing is unpacked. Empty `inner`: its top.
    func listArchive(archive: ItemPlace, inner: String) async throws -> ArchiveListing

    /// Unpacks one file of a zip to where a viewer can open it.
    func openArchiveEntry(archive: ItemPlace, entry: String) async throws -> URL
}

extension BrowseCore {
    /// A new file by its whole path, for callers that have one.
    @discardableResult
    func createFile(locationId: Int64, path: String, content: Data) async throws -> BrowseItem {
        try await createFile(
            locationId: locationId, folder: FileNames.parent(of: path), name: FileNames.name(of: path),
            content: content)
    }
}

/// A file that a viewer or the editor has open.
struct OpenedFile: Sendable, Equatable {
    /// Where its bytes are.
    enum Content: Sendable, Equatable {
        /// A real file: the device file itself, or a working copy.
        case file(URL)
        /// Bytes in memory: a file inside a vault, which is never written
        /// to the device decrypted (SPEC §10.5).
        case memory(Data)
    }

    /// The row it was opened from.
    var item: BrowseItem
    var content: Content
    /// A device file opened where it is (SPEC §9.7): another app's edits
    /// come back, and saving writes the file itself.
    var inPlace: Bool
    /// What the file looked like when it was opened: the guard for saving.
    var seen: FileStamp
    /// The core's name for the working copy, when the file is one.
    var workingCopy: String?

    /// The bytes, wherever they are.
    func data() throws -> Data {
        switch content {
        case .file(let url): try Data(contentsOf: url, options: .mappedIfSafe)
        case .memory(let data): data
        }
    }

    /// The file on disk, when there is one.
    var url: URL? {
        if case .file(let url) = content { return url }
        return nil
    }
}

/// What identifies one version of a file, as far as its store says.
struct FileStamp: Sendable, Equatable {
    var size: UInt64?
    var modifiedMs: Int64?
    var version: String?
    /// `LocationRecord.placeNumber` when it was read. `nil`: not known.
    var place: Int64?

    init(size: UInt64?, modifiedMs: Int64?, version: String?, place: Int64? = nil) {
        self.size = size
        self.modifiedMs = modifiedMs
        self.version = version
        self.place = place
    }

    init(_ item: BrowseItem) {
        self.init(size: item.size, modifiedMs: item.modifiedMs, version: item.version)
    }

    init(_ entry: FileEntry, place: Int64? = nil) {
        self.init(size: entry.size, modifiedMs: entry.modifiedMs, version: entry.version, place: place)
    }

    /// Whether both were read at the same place. A location that was led
    /// elsewhere in between shows other files, however alike (SPEC §6.19).
    func isSamePlace(as other: FileStamp) -> Bool {
        guard let place, let theirs = other.place else { return true }
        return place == theirs
    }

    /// Whether `other` is the same version. A version tag decides when both
    /// have one; otherwise size and modified time do. Neither says anything
    /// between two places.
    func matches(_ other: FileStamp) -> Bool {
        guard isSamePlace(as: other) else { return false }
        if let version, let theirs = other.version { return version == theirs }
        return size == other.size && modifiedMs == other.modifiedMs
    }
}

/// What a save does when the file changed underneath (SPEC §9.3 step 4).
enum SaveRule: Sendable, Equatable {
    /// Refuse, so the user can be asked.
    case ifUnchanged
    /// Replace what is there.
    case overwrite
    /// Leave what is there and save beside it as a conflict copy.
    case keepBoth
}

/// One entry of a zip that is being looked into.
struct ArchiveEntry: Sendable, Equatable, Identifiable {
    /// Its path inside the zip.
    var path: String
    var name: String
    var isFolder: Bool
    var size: UInt64?
    var modifiedMs: Int64?

    var id: String { path }
}

/// One folder of a zip.
struct ArchiveListing: Sendable, Equatable {
    var entries: [ArchiveEntry]
    /// Entries left out as unsafe: a name that climbs out of the archive,
    /// a link, an encrypted entry.
    var refused = 0
}

/// The codes this layer makes itself. Stable, like the core's.
enum BrowseCode {
    /// A save was refused because the file changed since it was opened.
    static let saveChanged = "open.save.changed"
    /// A file is too large to hold in memory.
    static let tooLarge = "open.too-large"
}

extension FerryError {
    /// The code under Details: stable, and what tests compare.
    var code: String { detail().code }
}

import FerryCore
import Foundation

/// What the system says about one item in an iCloud folder, gathered from
/// wherever it says it (the URL's resource values, a stand-in file, the
/// metadata query), before it becomes the record the core is given.
///
/// Kept apart from the calls that gather it, so that the rules of SPEC §8.2
/// can be tested without an account: which state wins, and what is left
/// out rather than guessed.
struct CloudFacts: Sendable, Equatable {
    /// The real name: `Report.pdf`, never `.Report.pdf.icloud`.
    var name: String
    var isFolder = false
    /// The size of the content, wherever the content is.
    var size: UInt64?
    var modified: Date?
    /// False for a file iCloud has not noticed yet, and for any file in a
    /// folder that is not iCloud's.
    var isUbiquitous = true
    /// Told by a stand-in on disk: the content is certainly not here.
    var isStandIn = false
    var status: URLUbiquitousItemDownloadingStatus?
    var isDownloading = false
    var isUploaded = true
    var isUploading = false
    var downloadError: String?
    var uploadError: String?
    /// From the metadata query, 0 to 100, when it has seen the item move.
    var percentDownloaded: Double?
    var percentUploaded: Double?
    var conflicts: [CloudVersion] = []

    /// The record for the core, or `nil` when the item must be left out.
    ///
    /// A file whose content is not here is described only by what iCloud
    /// says of it. Without a size and a modified time it is **left out**:
    /// the core then fails the listing as worth trying again, which a sync
    /// waits on. Guessing a size (the stand-in's own few hundred bytes, or
    /// zero) would make a sync replace the other side's copy with nothing
    /// (SPEC §7, P1).
    var item: CloudItem? {
        let content = content
        if !isFolder, content != .downloaded, size == nil || modified == nil { return nil }
        let failure = content == .downloaded ? uploadError : (downloadError ?? uploadError)
        return CloudItem(
            name: name, isFolder: isFolder, size: isFolder ? nil : size,
            modifiedMs: modified.map { Int64(($0.timeIntervalSince1970 * 1000).rounded()) }, content: content,
            uploaded: uploaded, uploading: uploading, percent: percent(content), conflicts: conflicts,
            error: failure)
    }

    /// Not being here outranks everything a file can be said to be.
    var content: CloudContent {
        if isFolder { return .downloaded }
        if isDownloading { return .downloading }
        if isStandIn || status == .notDownloaded { return .notDownloaded }
        return .downloaded
    }

    /// Whether iCloud has this version. A file iCloud has not noticed is
    /// not uploaded: its copy here is the only one, and Remove Download
    /// must refuse it. A file that is not here can only have come from
    /// iCloud.
    private var uploaded: Bool {
        if isFolder { return true }
        if content != .downloaded { return true }
        return isUbiquitous && isUploaded && uploadError == nil
    }

    private var uploading: Bool {
        !isFolder && content == .downloaded && isUbiquitous && isUploading
    }

    private func percent(_ content: CloudContent) -> UInt8? {
        let value: Double? =
            switch content {
            case .downloading: percentDownloaded
            case .downloaded: uploading ? percentUploaded : nil
            case .notDownloaded: nil
            }
        guard let value, value.isFinite else { return nil }
        return UInt8(min(100, max(0, value.rounded())))
    }
}

/// Names and paths: the part of iCloud that is arithmetic.
enum ICloudNames {
    /// A location's files are in iCloud Drive when its folder is under the
    /// system's "Mobile Documents": Ferry's own container
    /// (`iCloud~com~roadwaffle~ferry`), or a folder picked anywhere in
    /// iCloud Drive (`com~apple~CloudDocs`, another app's container).
    ///
    /// A test of the text alone, so that the core can be answered from
    /// memory (`CloudDrive.covers`) before anything of iCloud has been
    /// asked. ⚠ V-24: that every iCloud folder an app can hold is under a
    /// folder of this name is read from Apple's documentation and from the
    /// paths the simulator gives, not from a device.
    static func isICloud(path: String) -> Bool {
        path.contains("/Mobile Documents/")
    }

    /// Whether a folder is inside Ferry's own container, which Ferry may
    /// reach at any time and needs no bookmark for (SPEC §19.6).
    static func isOwnContainer(path: String) -> Bool {
        path.contains("/Mobile Documents/iCloud~com~roadwaffle~ferry/")
            || path.hasSuffix("/Mobile Documents/iCloud~com~roadwaffle~ferry")
    }

    /// The name of the file a stand-in stands for. A file that is not
    /// downloaded can be on disk as `.Report.pdf.icloud`: a small hidden
    /// file holding the real one's name and size. `nil` for any other name.
    static func realName(forStub name: String) -> String? {
        guard name.hasPrefix("."), name.hasSuffix(".icloud"), name.count > 8 else { return nil }
        return String(name.dropFirst().dropLast(7))
    }

    static func stubName(for name: String) -> String { "." + name + ".icloud" }

    /// The file a URL stands for: itself, unless it is a stand-in.
    static func realURL(for url: URL) -> URL {
        guard let real = realName(forStub: url.lastPathComponent) else { return url }
        return url.deletingLastPathComponent().appending(path: real)
    }

    /// Where the stand-in of a file would be.
    static func stubURL(for url: URL) -> URL {
        url.deletingLastPathComponent().appending(path: stubName(for: url.lastPathComponent))
    }

    /// The true size a stand-in records for its file. A stand-in is a
    /// property list with the name and the size.
    static func size(inStub data: Data) -> UInt64? {
        plist(data)?["NSURLFileSizeKey"].flatMap { $0 as? NSNumber }?.uint64Value
    }

    /// When the file a stand-in stands for was last changed, if the
    /// stand-in says. ⚠ V-24: whether the system's own stand-ins carry a
    /// date at all has not been seen; the pretend drive's do. A stand-in
    /// without one is described by the URL's resource values instead, and
    /// left out when those say nothing either.
    static func modified(inStub data: Data) -> Date? {
        guard let plist = plist(data) else { return nil }
        if let date = plist["NSURLContentModificationDateKey"] as? Date { return date }
        if let seconds = plist["NSURLContentModificationDateKey"] as? NSNumber {
            return Date(timeIntervalSince1970: seconds.doubleValue)
        }
        return nil
    }

    private static func plist(_ data: Data) -> [String: Any]? {
        try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any]
    }

    /// A path as the system may spell it either way: `/var` is a link to
    /// `/private/var`, a location's folder is kept as it was given, and
    /// the metadata query answers with whichever it likes. The core
    /// matches by text, so it is told both.
    static func spellings(of path: String) -> [String] {
        if path.hasPrefix("/private/var/") { return [path, String(path.dropFirst(8))] }
        if path.hasPrefix("/var/") { return [path, "/private" + path] }
        return [path]
    }
}

extension CloudState {
    /// What the row says of where the file is, or `nil` for a file that is
    /// here and that iCloud has: nothing to say (SPEC §17.2).
    enum Shown: Equatable, Sendable {
        /// In iCloud, not on this device.
        case inCloud
        case downloading(percent: UInt8?)
        /// iCloud could not bring it down.
        case downloadFailed
        case uploading(percent: UInt8?)
        /// Here, and iCloud does not have this version yet.
        case notUploaded
        case uploadFailed
    }

    var shown: Shown? {
        switch content {
        case .notDownloaded: return error == nil ? .inCloud : .downloadFailed
        case .downloading: return .downloading(percent: percent)
        case .downloaded:
            if uploaded { return nil }
            if error != nil { return .uploadFailed }
            return uploading ? .uploading(percent: percent) : .notUploaded
        }
    }

    /// Whether the content is on this device.
    var isHere: Bool { content == .downloaded }

    /// Download Now is for a file that is not here and not on its way.
    var offersDownload: Bool { content == .notDownloaded }

    /// Remove Download is for a file that is here and that iCloud has as
    /// it is now. Anything else would give up the only copy, and the core
    /// refuses it (`cloud.not-uploaded`).
    var offersRemoveDownload: Bool { content == .downloaded && uploaded && !uploading }
}

extension CloudState.Shown {
    var symbol: String {
        switch self {
        case .inCloud: "icloud.and.arrow.down"
        case .downloading: "arrow.down.circle.dotted"
        case .downloadFailed: "exclamationmark.icloud"
        case .uploading: "icloud.and.arrow.up"
        case .notUploaded: "arrow.clockwise.icloud"
        case .uploadFailed: "exclamationmark.icloud"
        }
    }

    /// The mark's spoken label (SPEC §17.2: none relies on colour alone).
    var label: String {
        switch self {
        case .inCloud: String(localized: "In iCloud, not downloaded")
        case .downloading(let percent?): String(localized: "Downloading from iCloud, \(Int(percent)) percent")
        case .downloading(nil): String(localized: "Downloading from iCloud")
        case .downloadFailed: String(localized: "Download from iCloud failed")
        case .uploading(let percent?): String(localized: "Uploading to iCloud, \(Int(percent)) percent")
        case .uploading(nil): String(localized: "Uploading to iCloud")
        case .notUploaded: String(localized: "Not uploaded to iCloud yet")
        case .uploadFailed: String(localized: "Upload to iCloud failed")
        }
    }

    /// The few characters beside the symbol while something moves.
    var progress: String? {
        switch self {
        case .downloading(let percent?), .uploading(let percent?):
            (Double(percent) / 100).formatted(.percent.precision(.fractionLength(0)))
        default: nil
        }
    }
}

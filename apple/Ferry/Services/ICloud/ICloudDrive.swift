import CryptoKit
import FerryCore
import Foundation
import Synchronization

/// What iCloud says about one file (SPEC §8.2, §17.2).
enum ICloudItemState: Sendable, Equatable {
    /// Here, and iCloud has it.
    case current
    /// In iCloud, not on this device: a placeholder.
    case inCloud
    case downloading
    /// Here, on its way up.
    case uploading
    /// Here, and iCloud could not take it. The text is iCloud's own.
    case uploadFailed(String)

    /// Whether the file's bytes are on this device.
    var isHere: Bool {
        switch self {
        case .inCloud, .downloading: false
        default: true
        }
    }
}

/// iCloud Drive, as much of it as the app reaches by itself (SPEC §8.2).
///
/// The core has no store for iCloud yet (ARCHITECTURE §7.2), so an iCloud
/// folder is a device folder to it: Ferry's own container by its path, a
/// picked folder through its bookmark. This is what iCloud adds on top of a
/// folder: whether the account is there, where Ferry's own folder is, what
/// state a file is in, Download Now and Remove Download.
protocol ICloudDrive: Sendable {
    /// Whether this device is signed in to iCloud with iCloud Drive on.
    func isSignedIn() -> Bool
    /// Ferry's own folder in iCloud Drive, made if it was not there. `nil`
    /// when iCloud is not available. Slow the first time: never on the main
    /// thread.
    func ownFolder() async -> URL?
    /// A file's state, or `nil` for a file iCloud does not keep.
    func state(of url: URL) -> ICloudItemState?
    /// Asks iCloud to bring a file's bytes here. Returns at once.
    func startDownload(_ url: URL) throws
    /// Gives a file's bytes back to iCloud and keeps its name here. Refused
    /// by iCloud while the file has not finished uploading.
    func evict(_ url: URL) throws
}

/// The real one.
struct SystemICloudDrive: ICloudDrive {
    static let container = "iCloud.com.roadwaffle.ferry"

    func isSignedIn() -> Bool {
        FileManager.default.ubiquityIdentityToken != nil
    }

    func ownFolder() async -> URL? {
        guard isSignedIn() else { return nil }
        // The first call sets the container up and may take seconds: Apple
        // asks for it off the main thread.
        return await Task.detached(priority: .userInitiated) { () -> URL? in
            guard let top = FileManager.default.url(forUbiquityContainerIdentifier: Self.container) else {
                return nil
            }
            // Only `Documents` shows in the Files app and in iCloud Drive.
            let documents = top.appending(path: "Documents", directoryHint: .isDirectory)
            do {
                try FileManager.default.createDirectory(at: documents, withIntermediateDirectories: true)
                return documents
            } catch {
                return nil
            }
        }.value
    }

    func state(of url: URL) -> ICloudItemState? {
        // A file not yet downloaded may be listed under a stand-in name; the
        // file to ask about is the one it stands for.
        let real = ICloudNames.realURL(for: url)
        var asked = real
        asked.removeAllCachedResourceValues()
        guard
            let values = try? asked.resourceValues(forKeys: [
                .isUbiquitousItemKey, .ubiquitousItemDownloadingStatusKey, .ubiquitousItemIsDownloadingKey,
                .ubiquitousItemIsUploadedKey, .ubiquitousItemIsUploadingKey, .ubiquitousItemUploadingErrorKey,
            ]), values.isUbiquitousItem == true
        else {
            // The stand-in is all there is to see of a file that is not here.
            return real == url ? nil : .inCloud
        }
        return ICloudNames.state(
            downloading: values.ubiquitousItemIsDownloading ?? false,
            status: values.ubiquitousItemDownloadingStatus,
            uploaded: values.ubiquitousItemIsUploaded ?? true,
            uploading: values.ubiquitousItemIsUploading ?? false,
            uploadError: values.ubiquitousItemUploadingError?.localizedDescription)
    }

    func startDownload(_ url: URL) throws {
        try FileManager.default.startDownloadingUbiquitousItem(at: ICloudNames.realURL(for: url))
    }

    func evict(_ url: URL) throws {
        try FileManager.default.evictUbiquitousItem(at: ICloudNames.realURL(for: url))
    }
}

/// Names, paths and states: the part of iCloud that is arithmetic, kept
/// apart so it can be tested without an account.
enum ICloudNames {
    /// A location's files are in iCloud Drive when its folder is under the
    /// system's "Mobile Documents": Ferry's own container
    /// (`iCloud~com~roadwaffle~ferry`), or a folder picked anywhere in
    /// iCloud Drive (`com~apple~CloudDocs`, another app's container).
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
    /// downloaded can be listed as `.Report.pdf.icloud`: a small hidden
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

    /// The real path for a path inside a location, stand-in or not.
    static func realPath(for path: String) -> String {
        guard let real = realName(forStub: FileNames.name(of: path)) else { return path }
        return FileNames.join(FileNames.parent(of: path), real)
    }

    /// The true size a stand-in records for its file. A stand-in is a
    /// property list with the name and the size.
    static func size(inStub data: Data) -> UInt64? {
        guard let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any],
            let size = plist["NSURLFileSizeKey"] as? NSNumber
        else { return nil }
        return size.uint64Value
    }

    /// One state from iCloud's several answers. Not being here outranks
    /// everything; then a failed upload, then an upload under way.
    static func state(
        downloading: Bool, status: URLUbiquitousItemDownloadingStatus?, uploaded: Bool, uploading: Bool,
        uploadError: String?
    ) -> ICloudItemState {
        if downloading { return .downloading }
        if status == .notDownloaded { return .inCloud }
        if let uploadError { return .uploadFailed(uploadError) }
        if uploading || !uploaded { return .uploading }
        return .current
    }
}

#if DEBUG
    /// A stand-in for previews and tests: a folder on disk that plays the
    /// part of Ferry's container, and states that are set by hand. Download
    /// and eviction swap a file with its stand-in, the way iCloud does.
    final class PreviewICloudDrive: ICloudDrive {
        private struct State {
            var signedIn: Bool
            var folder: URL?
            var states: [String: ICloudItemState] = [:]
            var downloads: [String] = []
            var evictions: [String] = []
            /// A download begun stays "downloading" until `finishDownloads`.
            var holdsDownloads = false
        }

        private let state: Mutex<State>

        init(signedIn: Bool = true, folder: URL? = nil) {
            state = Mutex(State(signedIn: signedIn, folder: folder))
        }

        var downloads: [String] { state.withLock { $0.downloads } }
        var evictions: [String] { state.withLock { $0.evictions } }

        func set(_ new: ICloudItemState, for url: URL) {
            state.withLock { $0.states[ICloudNames.realURL(for: url).path(percentEncoded: false)] = new }
        }

        func holdDownloads() { state.withLock { $0.holdsDownloads = true } }

        /// Lets every held download arrive.
        func finishDownloads() {
            let waiting = state.withLock { state -> [String] in
                state.holdsDownloads = false
                return state.states.filter { $0.value == .downloading }.map(\.key)
            }
            for path in waiting { arrive(URL(filePath: path)) }
        }

        func isSignedIn() -> Bool { state.withLock { $0.signedIn } }

        func ownFolder() async -> URL? {
            state.withLock { $0.signedIn ? $0.folder : nil }
        }

        func state(of url: URL) -> ICloudItemState? {
            let real = ICloudNames.realURL(for: url)
            if let set = state.withLock({ $0.states[real.path(percentEncoded: false)] }) { return set }
            if real != url { return .inCloud }
            // Anything inside the pretend container that nobody set is here.
            let inside = state.withLock { $0.folder }.map {
                real.path(percentEncoded: false).hasPrefix($0.path(percentEncoded: false))
            }
            return inside == true ? .current : nil
        }

        func startDownload(_ url: URL) throws {
            let real = ICloudNames.realURL(for: url)
            let held = state.withLock { state -> Bool in
                state.downloads.append(real.lastPathComponent)
                if state.holdsDownloads { state.states[real.path(percentEncoded: false)] = .downloading }
                return state.holdsDownloads
            }
            if !held { arrive(real) }
        }

        func evict(_ url: URL) throws {
            let real = ICloudNames.realURL(for: url)
            if state(of: real) == .uploading {
                throw CocoaError(.ubiquitousFileNotUploadedDueToQuota)
            }
            state.withLock { $0.evictions.append(real.lastPathComponent) }
            let stub = real.deletingLastPathComponent().appending(
                path: ICloudNames.stubName(for: real.lastPathComponent))
            let size =
                (try? FileManager.default.attributesOfItem(atPath: real.path(percentEncoded: false))[.size])
                as? NSNumber
            let plist: [String: Any] = ["NSURLNameKey": real.lastPathComponent, "NSURLFileSizeKey": size ?? 0]
            let data = try PropertyListSerialization.data(fromPropertyList: plist, format: .binary, options: 0)
            // What the file held is kept beside the stand-in, to give back.
            try? FileManager.default.moveItem(at: real, to: Self.kept(for: real))
            try data.write(to: stub)
            set(.inCloud, for: real)
        }

        private func arrive(_ real: URL) {
            let stub = real.deletingLastPathComponent().appending(
                path: ICloudNames.stubName(for: real.lastPathComponent))
            try? FileManager.default.removeItem(at: stub)
            if FileManager.default.fileExists(atPath: Self.kept(for: real).path(percentEncoded: false)) {
                try? FileManager.default.moveItem(at: Self.kept(for: real), to: real)
            } else if !FileManager.default.fileExists(atPath: real.path(percentEncoded: false)) {
                try? Data("from iCloud".utf8).write(to: real)
            }
            set(.current, for: real)
        }

        /// Where the pretend iCloud keeps an evicted file's bytes: outside
        /// the folder, so a listing never shows them.
        private static func kept(for real: URL) -> URL {
            // A name of its own for each path, and short: a path flattened
            // into a name is longer than a name may be.
            let digest = SHA256.hash(data: Data(real.path(percentEncoded: false).utf8))
            let name = digest.prefix(12).map { String(format: "%02x", $0) }.joined()
            return FileManager.default.temporaryDirectory.appending(path: "preview-icloud-" + name)
        }
    }
#endif

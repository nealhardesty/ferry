import FerryCore
import Foundation
import Synchronization

/// Which `ICloudDrive` the app uses: the system's, or in a debug build
/// launched with `-FerryICloud pretend` a folder in the app's own storage
/// that plays the part, so the screens can be walked on a simulator that is
/// signed in to nothing.
enum ICloud {
    private static let chosen = Mutex<(any ICloudDrive)?>(nil)

    static var drive: any ICloudDrive {
        chosen.withLock { held in
            if let held { return held }
            let made = make()
            held = made
            return made
        }
    }

    /// Replaces the drive: for tests.
    static func use(_ drive: any ICloudDrive) {
        chosen.withLock { $0 = drive }
    }

    private static func make() -> any ICloudDrive {
        #if DEBUG
            switch LaunchArguments.string("FerryICloud") {
            case "pretend": return PreviewICloudDrive(signedIn: true, folder: pretendFolder())
            case "absent": return PreviewICloudDrive(signedIn: false)
            default: break
            }
        #endif
        return SystemICloudDrive()
    }

    #if DEBUG
        /// A folder whose path looks like the real container's, so that
        /// everything that goes by the path behaves as it will on a device.
        static func pretendFolder() -> URL {
            let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            let folder = support.appending(
                path: "Pretend/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents", directoryHint: .isDirectory)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            return folder
        }
    #endif
}

/// What Browse does with a folder that is in iCloud Drive (SPEC §8.2,
/// §17.1): each row's state, the true name and size of a file that is not
/// downloaded, Download Now and Remove Download.
///
/// The core lists an iCloud folder as the device folder it also is. A file
/// that is not here may be listed under a stand-in name; `decorate` gives
/// such a row the name and size of the file it stands for. The row's `path`
/// stays the one the core knows, so every call about it still works.
struct ICloudFiles: Sendable {
    let drive: any ICloudDrive
    /// The location's folder on the device.
    let root: String
    /// How often a download is looked at, and for how long.
    var poll = Duration.milliseconds(250)
    var patience = Duration.seconds(600)

    func url(for path: String) -> URL {
        path.isEmpty ? URL(filePath: root, directoryHint: .isDirectory) : URL(filePath: root).appending(path: path)
    }

    /// The rows as a person should see them, and iCloud's state for each
    /// that has one, by path.
    func decorate(_ items: [BrowseItem]) -> (items: [BrowseItem], states: [String: ICloudItemState]) {
        var states: [String: ICloudItemState] = [:]
        var shown: [BrowseItem] = []
        let listed = Set(items.map(\.name))
        for item in items {
            let url = url(for: item.path)
            if let real = ICloudNames.realName(forStub: item.name) {
                // Both the file and its stand-in, mid-download: the file wins.
                if listed.contains(real) { continue }
                let size = (try? Data(contentsOf: url)).flatMap(ICloudNames.size(inStub:))
                shown.append(item.renamed(real, size: size))
                states[item.path] = drive.state(of: url) ?? .inCloud
            } else {
                shown.append(item)
                if item.kind != .folder, let state = drive.state(of: url) { states[item.path] = state }
            }
        }
        return (shown, states)
    }

    /// Download Now: asks for the file and waits until it is here. Returns
    /// the path the file has once it is, which differs from a stand-in's.
    @discardableResult
    func download(path: String, onState: @Sendable (ICloudItemState) -> Void = { _ in }) async throws -> String {
        let url = url(for: path)
        try drive.startDownload(url)
        let clock = ContinuousClock()
        let deadline = clock.now + patience
        while true {
            let state = drive.state(of: url) ?? .current
            onState(state)
            if state.isHere { return ICloudNames.realPath(for: path) }
            try Task.checkCancellation()
            guard clock.now < deadline else {
                throw FerryError.Unreachable(
                    detail: ErrorDetail(
                        code: ICloudCode.downloadSlow, retryable: true, path: ICloudNames.realPath(for: path),
                        message: "iCloud did not deliver the file in time"))
            }
            try await Task.sleep(for: poll)
        }
    }

    /// Remove Download: the bytes go back to iCloud, the name stays.
    func removeDownload(path: String) throws {
        let url = url(for: path)
        switch drive.state(of: url) {
        case .uploading, .uploadFailed:
            // Evicting a file iCloud does not have yet would lose it.
            throw FerryError.Conflict(
                detail: ErrorDetail(
                    code: ICloudCode.notUploaded, retryable: true, path: path,
                    message: "the file has not finished uploading to iCloud"))
        default:
            break
        }
        do {
            try drive.evict(url)
        } catch {
            throw FerryError.Permission(
                detail: ErrorDetail(
                    code: ICloudCode.evictRefused, retryable: true, path: path, message: error.localizedDescription))
        }
    }
}

/// The codes this layer makes itself. Stable, like the core's.
enum ICloudCode {
    static let downloadSlow = "icloud.download.slow"
    static let notUploaded = "icloud.evict.not-uploaded"
    static let evictRefused = "icloud.evict.refused"
    static let unavailable = "icloud.unavailable"
}

extension BrowseItem {
    /// The same row under another name: a stand-in shown as the file it
    /// stands for. The path is kept.
    func renamed(_ name: String, size: UInt64?) -> BrowseItem {
        BrowseItem(
            locationId: locationId, path: path, name: name, kind: kind, size: size ?? self.size,
            modifiedMs: modifiedMs, version: version, storeId: storeId, hidden: false, readOnly: readOnly,
            extension: FileNames.extension(of: name), mark: mark, source: source, isFavourite: isFavourite)
    }

    /// The same row at another path: a file that has arrived from iCloud.
    func moved(to path: String) -> BrowseItem {
        BrowseItem(
            locationId: locationId, path: path, name: FileNames.name(of: path), kind: kind, size: size,
            modifiedMs: modifiedMs, version: version, storeId: storeId, hidden: hidden, readOnly: readOnly,
            extension: FileNames.extension(of: path), mark: mark, source: source, isFavourite: isFavourite)
    }
}

extension ICloudItemState {
    var symbol: String {
        switch self {
        case .current: "checkmark.icloud"
        case .inCloud: "icloud.and.arrow.down"
        case .downloading: "arrow.down.circle.dotted"
        case .uploading: "icloud.and.arrow.up"
        case .uploadFailed: "exclamationmark.icloud"
        }
    }

    /// The mark's spoken label (SPEC §17.2: none relies on colour alone).
    var label: LocalizedStringResource {
        switch self {
        case .current: "In iCloud and on this device"
        case .inCloud: "In iCloud, not downloaded"
        case .downloading: "Downloading from iCloud"
        case .uploading: "Uploading to iCloud"
        case .uploadFailed: "Upload to iCloud failed"
        }
    }
}

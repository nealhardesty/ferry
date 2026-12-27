import FerryCore
import Foundation
import Synchronization

/// Where a folder really is, and who else can see it (SPEC §19.6).
///
/// "On this device" is three different places, and they do not behave
/// alike. The owner asked where a synced folder had gone: it was in the
/// one of the three that no other app can see, and nothing said so. This
/// says it, in words, wherever a folder is shown.
///
/// | A folder that is | Is on disk in | Seen by |
/// |---|---|---|
/// | In Ferry | the app's `Documents` | The Files app, under On My iPhone › Ferry; any app that opens files |
/// | In Ferry's iCloud folder | Ferry's iCloud container | The Files app, under iCloud Drive › Ferry; your other devices |
/// | Private in Ferry | the app's `Library/Application Support/Private` | Ferry alone |
/// | Picked from another app | wherever that app keeps it | That app, and Ferry while the permission lasts |
/// | Inside a vault | the vault's storage, encrypted | Ferry alone, while the vault is unlocked |
enum PlaceWhere: Equatable, Sendable {
    /// In Ferry's own storage. `crumbs` is the way to it in the Files
    /// app, from "On My iPhone".
    case files(crumbs: [String], path: String)
    /// In Ferry's folder in iCloud Drive.
    case iCloud(crumbs: [String], path: String)
    /// In iCloud Drive or another app, picked through the system.
    case picked(inICloud: Bool)
    /// Private in Ferry: outside `Documents`, by design.
    case hidden
    /// Inside a vault.
    case vault
    /// On a server.
    case server

    /// Ferry's own `Documents`, once the core has said where it is. A
    /// picked folder that is really this one, or inside it, is in the
    /// Files app under Ferry whatever it was picked as.
    static var ownDocuments: String? {
        get { ownDocumentsBox.withLock { $0 } }
        set { ownDocumentsBox.withLock { $0 = newValue } }
    }
    private static let ownDocumentsBox = Mutex<String?>(nil)

    /// Where a location is; `inside` goes on to a folder inside it.
    static func of(_ location: LocationRecord, inside: String = "") -> PlaceWhere {
        switch location.kind {
        case .remote: return .server
        case .vault: return .vault
        case .iCloud, .device: break
        }
        let path = join(location.path, inside)
        if ICloudNames.isOwnContainer(path: location.path) {
            return .iCloud(
                crumbs: ["iCloud Drive", "Ferry"] + parts(path, after: "/iCloud~com~roadwaffle~ferry/Documents"),
                path: path)
        }
        // Picked in the system's picker, and Ferry's own folder all the same.
        if location.hasBookmark, let documents = ownDocuments,
            let below = PickedFolderName.below(path, in: documents)
        {
            return .files(
                crumbs: [DeviceFolderName.current, "Ferry"] + below.split(separator: "/").map(String.init), path: path)
        }
        if location.hasBookmark || ICloudNames.isICloud(path: location.path) {
            return .picked(inICloud: ICloudNames.isICloud(path: location.path))
        }
        if location.path.contains("/Library/Application Support/") { return .hidden }
        return .files(crumbs: [DeviceFolderName.current, "Ferry"] + parts(path, after: "/Documents"), path: path)
    }

    /// The folders between a marker in the path and its end. A path with
    /// no such marker is the top itself.
    private static func parts(_ path: String, after marker: String) -> [String] {
        guard let found = path.range(of: marker + "/") else { return [] }
        return path[found.upperBound...].split(separator: "/").map(String.init)
    }

    private static func join(_ base: String, _ inside: String) -> String {
        let rest = inside.split(separator: "/").joined(separator: "/")
        guard !rest.isEmpty else { return base }
        return (base.hasSuffix("/") ? String(base.dropLast()) : base) + "/" + rest
    }

    /// Whether other apps and the Files app can see it.
    var isInFilesApp: Bool {
        switch self {
        case .files, .iCloud: true
        case .picked, .hidden, .vault, .server: false
        }
    }

    /// Where it is and who can see it, in a sentence or two.
    var sentence: String {
        switch self {
        case .files(let crumbs, _):
            return String(
                localized:
                    "In the Files app: \(crumbs.joined(separator: " › ")). Other apps can open and save here."
            )
        case .iCloud(let crumbs, _):
            return String(
                localized:
                    "In the Files app: \(crumbs.joined(separator: " › ")). Other apps can open it, and it reaches your other devices."
            )
        case .picked(let inICloud):
            return inICloud
                ? String(localized: "A folder you picked in iCloud Drive. It is where it always was, in the Files app.")
                : String(
                    localized:
                        "A folder you picked from another app. It is where that app keeps it; Ferry reaches it while iOS lets it."
                )
        case .hidden:
            return String(
                localized:
                    "Hidden from other apps. Only Ferry can see these files: they are not in the Files app. Show in Files moves the folder to where other apps can open it."
            )
        case .vault:
            return String(
                localized:
                    "Inside a vault. Its files are encrypted, and can be read only in Ferry while it is unlocked."
            )
        case .server:
            return String(localized: "On a server. Nothing of it is on this device unless a sync keeps a copy here.")
        }
    }

    /// A short form for a row's second line.
    var short: String {
        switch self {
        case .files(let crumbs, _), .iCloud(let crumbs, _):
            String(localized: "Files app: \(crumbs.joined(separator: " › "))")
        case .picked: String(localized: "A folder you picked")
        case .hidden: String(localized: "Hidden from other apps · not in Files")
        case .vault: String(localized: "Encrypted, in a vault")
        case .server: String(localized: "On a server")
        }
    }

    var symbol: String {
        switch self {
        case .files: "folder"
        case .iCloud: "icloud"
        case .picked: "folder.badge.questionmark"
        case .hidden: "eye.slash"
        case .vault: "lock.shield"
        case .server: "server.rack"
        }
    }

    /// The address that opens the Files app at the folder, for the
    /// folders the Files app shows.
    ///
    /// `shareddocuments:` is the Files app's own scheme, with the folder's
    /// path. On the iOS 27.3 simulator (2026-12-27) it opens Files at On My
    /// iPhone with Ferry's folder in view, and does not go further in for
    /// a folder inside; a file's address shows the file. It is opened
    /// without asking whether anything answers it, so nothing is declared
    /// for it (SPEC §19.2).
    var filesURL: URL? {
        switch self {
        case .files(_, let path), .iCloud(_, let path):
            var parts = URLComponents()
            parts.scheme = "shareddocuments"
            parts.host = ""
            parts.path = path.hasPrefix("/") ? path : "/" + path
            return parts.url
        case .picked, .hidden, .vault, .server:
            return nil
        }
    }
}

/// Where a device location's folder is on disk, said without a name in
/// it: for the diagnostic report and a location's own screen. This is
/// what tells "Ferry's folder, which the Files app shows" from "some
/// other folder called Documents" on somebody else's device (SPEC §19.6).
enum DiskPlace {
    static func describe(path: String, documents: String?, support: String?) -> String {
        func depth(_ below: String) -> String {
            let count = below.split(separator: "/").count
            return count == 0 ? "at its top" : "\(count) down"
        }
        if let documents, let below = PickedFolderName.below(path, in: documents) {
            return "in Ferry's own folder (the Files app shows it), \(depth(below))"
        }
        if let support, let below = PickedFolderName.below(path, in: support) {
            return "in Ferry's Application Support (hidden from the Files app), \(depth(below))"
        }
        if let app = PickedFolderName.appFolder(holding: path) {
            // The same shape as Ferry's own, and not Ferry's: another app's
            // folder, or Ferry's container as it was before the system moved it.
            return "in an app container's own folder that is not Ferry's present one, \(depth(app.below))"
        }
        if path.contains("/File Provider Storage") { return "in the Files app's own storage, outside any app" }
        if ICloudNames.isOwnContainer(path: path) { return "in Ferry's iCloud folder" }
        if ICloudNames.isICloud(path: path) { return "in iCloud Drive" }
        if path.contains("/Containers/Shared/AppGroup/") { return "in an app group's folder" }
        if path.contains("/Containers/Data/Application/") { return "in an app container, outside its own folder" }
        return "somewhere else on this device"
    }

    /// Whether the folder is there to be read now.
    static func state(path: String) -> String {
        var isFolder: ObjCBool = false
        guard FileManager.default.fileExists(atPath: path, isDirectory: &isFolder) else { return "not there now" }
        return isFolder.boolValue ? "there" : "there, and not a folder"
    }
}

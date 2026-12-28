import Foundation

/// What kind of place a folder from the system's picker is, read from the
/// shape of its path alone (SPEC §8.1).
///
/// The picker hands over an address and no name. What the Files app shows
/// as "Obsidian" is `…/Containers/Data/Application/‹ID›/Documents` on a
/// device, and nothing public says which app the ID is.
enum PickedPlace: Equatable, Sendable {
    /// An app's own folder under On My iPhone, or a folder inside it.
    case app(root: String, below: String)
    /// An app's folder in iCloud Drive, whose container names its maker:
    /// `iCloud~md~obsidian`.
    case appInICloud(container: String, below: String)
    /// iCloud Drive itself, or a folder a person made in it.
    case iCloudDrive(below: String)
    /// `File Provider Storage`: where the Files app keeps what is straight
    /// in On My iPhone, and where some other apps' files are too.
    case provider(root: String, below: String)
    /// A drive, or anywhere else.
    case elsewhere

    static func of(_ path: String) -> PickedPlace {
        if let app = PickedFolderName.appFolder(holding: path) { return .app(root: app.root, below: app.below) }
        let parts = path.split(separator: "/").map(String.init)
        func from(_ index: Int) -> String { parts.dropFirst(index).joined(separator: "/") }
        if let at = parts.firstIndex(of: "Mobile Documents"), parts.count > at + 1 {
            let container = parts[at + 1]
            if container == "com~apple~CloudDocs" { return .iCloudDrive(below: from(at + 2)) }
            let inside = parts.count > at + 2 && parts[at + 2] == "Documents" ? at + 3 : at + 2
            return .appInICloud(container: container, below: from(inside))
        }
        if let at = parts.firstIndex(of: "File Provider Storage") {
            return .provider(root: "/" + parts[...at].joined(separator: "/"), below: from(at + 1))
        }
        return .elsewhere
    }

    /// Whether this is all of a place and not a folder in it.
    var isTop: Bool {
        switch self {
        case .app(_, let below), .appInICloud(_, let below), .iCloudDrive(let below), .provider(_, let below):
            below.isEmpty
        case .elsewhere: false
        }
    }
}

/// The name a picked folder gets as a location, and whether it is only a
/// guess that the person should be asked about, once (SPEC §8.1).
struct PickedName: Equatable, Sendable {
    var name: String
    var asks: Bool

    /// - `onDisk`: the last part of the path.
    /// - `answers`: every name the system gave for the folder, best first.
    /// - `app`: the app's name, when it is known from somewhere else.
    static func decide(
        _ place: PickedPlace, onDisk: String, answers: [String?], app: String? = nil,
        pad: Bool = DeviceFolderName.isPad
    ) -> PickedName {
        let shown = answers.compactMap { $0 }.first { tells($0) }
        let own = shown ?? (tells(onDisk) ? onDisk : nil)
        switch place {
        case .iCloudDrive(let below) where below.isEmpty:
            return PickedName(name: WholePlace.iCloudDrive.name(pad: pad), asks: false)
        case .provider(_, let below) where below.isEmpty:
            // The Files app's own storage and another app's look the same.
            return PickedName(name: shown ?? WholePlace.onDevice.name(pad: pad), asks: shown == nil)
        case .app(_, let below) where below.isEmpty:
            if let name = shown ?? app { return PickedName(name: name, asks: false) }
            return PickedName(name: String(localized: "App Folder"), asks: true)
        case .appInICloud(let container, let below) where below.isEmpty:
            if let name = shown ?? app { return PickedName(name: name, asks: false) }
            return PickedName(name: maker(container) ?? String(localized: "App Folder"), asks: true)
        case .app:
            return inside(own, app: app, guess: nil)
        case .appInICloud(let container, _):
            return inside(own, app: app, guess: maker(container))
        case .iCloudDrive, .provider, .elsewhere:
            return PickedName(name: own ?? String(localized: "Folder"), asks: own == nil)
        }
    }

    private static func inside(_ own: String?, app: String?, guess: String?) -> PickedName {
        let folder = own ?? String(localized: "Folder")
        if let app { return PickedName(name: String(localized: "\(folder) in \(app)"), asks: own == nil) }
        return PickedName(name: guess.map { String(localized: "\(folder) in \($0)") } ?? folder, asks: true)
    }

    /// Whether a name says anything to a person. "Documents" is what every
    /// app's folder is called on disk, and the system also answers with
    /// the container's ID.
    static func tells(_ name: String) -> Bool {
        let name = name.trimmingCharacters(in: .whitespaces)
        if name.isEmpty || name.contains("/") || name.contains("~") { return false }
        if UUID(uuidString: name) != nil { return false }
        return !["documents", "file provider storage"].contains(name.lowercased())
    }

    /// A guess from an iCloud container's name: `iCloud~md~obsidian` is
    /// probably Obsidian. Only ever a suggestion in the question.
    static func maker(_ container: String) -> String? {
        guard let last = container.split(separator: "~").last, last.count > 1, let first = last.first,
            container.contains("~")
        else { return nil }
        return first.uppercased() + last.dropFirst()
    }
}

/// A place taken as a whole: "iCloud Drive" and "On My iPhone" with no
/// "Ferry" in the name (SPEC §8.1).
enum WholePlace: String, CaseIterable, Identifiable, Sendable {
    case iCloudDrive
    case onDevice

    var id: String { rawValue }

    func name(pad: Bool = DeviceFolderName.isPad) -> String {
        switch self {
        case .iCloudDrive: String(localized: "iCloud Drive")
        case .onDevice: DeviceFolderName.name(pad: pad)
        }
    }

    var symbol: String {
        switch self {
        case .iCloudDrive: "icloud"
        case .onDevice: DeviceFolderName.isPad ? "ipad" : "iphone"
        }
    }

    /// Whether a path is the top of this place.
    func isTop(_ path: String) -> Bool {
        switch (self, PickedPlace.of(path)) {
        case (.iCloudDrive, .iCloudDrive(let below)): below.isEmpty
        case (.onDevice, .provider(_, let below)): below.isEmpty
        default: false
        }
    }
}

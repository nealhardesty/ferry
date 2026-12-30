import Foundation

/// Where the user was when the app was last open, so it opens there again:
/// the place, and in Browse the folder.
struct LastPlace: Codable, Equatable, Sendable {
    var place: String
    var locationId: Int64?
    var path: String?
}

/// A window's panes as it was left: which there were, in which order, each
/// with its place, and the one in use.
struct WindowMemory: Codable, Equatable, Sendable {
    struct Pane: Codable, Equatable, Sendable {
        var id: PaneID
        var last: LastPlace
    }
    var panes: [Pane]
    var active: PaneID

    /// As text, for the system's own memory of a window (`SceneStorage`).
    var text: String {
        (try? JSONEncoder().encode(self)).flatMap { String(data: $0, encoding: .utf8) } ?? ""
    }

    init(panes: [Pane], active: PaneID) {
        self.panes = panes
        self.active = active
    }

    init?(text: String) {
        guard let kept = try? JSONDecoder().decode(WindowMemory.self, from: Data(text.utf8)), !kept.panes.isEmpty
        else { return nil }
        self = kept
    }
}

/// Remembers and gives back `LastPlace` (SPEC §16.1: the app opens where it
/// was left).
///
/// Kept in the app's own defaults: a place and a folder's path, nothing of
/// a file's contents. A folder inside a vault is never remembered: a vault
/// is locked when the app starts, and its names are not written to the
/// device (SPEC §10.5).
enum Restoration {
    private static let key = "FerryLastPlace"
    private static let windowKey = "FerryLastWindow"

    /// Off when the app was launched with any of the tests' and
    /// screenshots' arguments (`LaunchArguments.keepsAcrossLaunches`).
    /// `-FerryRestore YES` turns it on regardless, for the test of this.
    static let isOn = LaunchArguments.keepsAcrossLaunches(.place)

    /// What was remembered before this launch does not count: neither here
    /// nor in the system's memory of a window, which `forget` cannot reach.
    static let startsFresh = LaunchArguments.bool("FerryFreshStart")

    static func load(from defaults: UserDefaults = .standard) -> LastPlace? {
        guard let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(LastPlace.self, from: data)
    }

    static func save(_ last: LastPlace, to defaults: UserDefaults = .standard) {
        guard let data = try? JSONEncoder().encode(last) else { return }
        defaults.set(data, forKey: key)
    }

    /// The window that was used last: for one the system remembers nothing
    /// of, as after the app was swiped away.
    static func loadWindow(from defaults: UserDefaults = .standard) -> WindowMemory? {
        defaults.string(forKey: windowKey).flatMap(WindowMemory.init(text:))
    }

    static func save(_ window: WindowMemory, to defaults: UserDefaults = .standard) {
        defaults.set(window.text, forKey: windowKey)
    }

    static func forget(in defaults: UserDefaults = .standard) {
        defaults.removeObject(forKey: key)
        defaults.removeObject(forKey: windowKey)
    }

    /// What to remember for a place and the folder Browse is showing.
    /// `keepsFolder` is false for a folder that may not be remembered: one
    /// inside a vault.
    static func record(place: Place, folder: (locationId: Int64, path: String)?, keepsFolder: Bool) -> LastPlace {
        guard let folder, keepsFolder else { return LastPlace(place: place.rawValue, locationId: nil, path: nil) }
        return LastPlace(place: place.rawValue, locationId: folder.locationId, path: folder.path)
    }
}

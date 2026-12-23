import Foundation

/// Where the user was when the app was last open, so it opens there again:
/// the place, and in Browse the folder.
struct LastPlace: Codable, Equatable, Sendable {
    var place: String
    var locationId: Int64?
    var path: String?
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

    /// Off when the app was launched with any of the tests' and
    /// screenshots' arguments, which say where to start themselves.
    /// `-FerryRestore YES` turns it on regardless, for the test of this.
    static let isOn: Bool = {
        #if DEBUG
            if UserDefaults.standard.bool(forKey: "FerryRestore") { return true }
            let given = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
            if given.keys.contains(where: { $0.hasPrefix("Ferry") }) { return false }
            // The host of the unit tests starts nowhere in particular.
            if ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil { return false }
        #endif
        return true
    }()

    static func load(from defaults: UserDefaults = .standard) -> LastPlace? {
        guard let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(LastPlace.self, from: data)
    }

    static func save(_ last: LastPlace, to defaults: UserDefaults = .standard) {
        guard let data = try? JSONEncoder().encode(last) else { return }
        defaults.set(data, forKey: key)
    }

    static func forget(in defaults: UserDefaults = .standard) {
        defaults.removeObject(forKey: key)
    }

    /// What to remember for a place and the folder Browse is showing.
    /// `keepsFolder` is false for a folder that may not be remembered: one
    /// inside a vault.
    static func record(place: Place, folder: (locationId: Int64, path: String)?, keepsFolder: Bool) -> LastPlace {
        guard let folder, keepsFolder else { return LastPlace(place: place.rawValue, locationId: nil, path: nil) }
        return LastPlace(place: place.rawValue, locationId: folder.locationId, path: folder.path)
    }
}

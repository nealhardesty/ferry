import FerryCore
import Foundation

/// One-tap sync (SPEC §16.2, "One tap"): what a folder's menu offers, and
/// where a sync made in one tap puts the other side.
///
/// | The folder | The menu offers | One tap |
/// |---|---|---|
/// | Is a side of a sync | Sync Now, with how the sync stands; Stop Sync while it runs | Runs it |
/// | Is inside a side of a sync | Sync Now, "Part of ‹sync›" | Runs that sync |
/// | Is on a server, and Ferry's folder is there | Sync to On My iPhone | Makes the sync and starts it |
/// | Is on this device, and a destination is known | Sync to ‹destination› | Makes the sync and starts it |
/// | Anything else that can be synced | Sync This Folder… | Opens New Sync with this side filled in |
/// | Cannot be a side | Why not, in the item's place | Nothing |
///
/// The other side of a one-tap sync is `‹destination›/‹this folder's name›`.
/// It is made if it is not there, and used if it is: the core's first-run
/// rule (SPEC §6.10) then decides whether the run must ask, so one tap
/// never replaces or deletes anything.
enum QuickSync {
    /// Where one-tap syncs go: a listed place, and a folder inside it
    /// that the new folders are made in ("" for the place's top).
    struct Destination: Codable, Equatable, Sendable {
        var locationId: Int64
        var folder: String

        /// As a launch argument gives it: "2:Backups".
        init?(argument: String) {
            let parts = argument.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
            guard let id = parts.first.flatMap({ Int64($0) }) else { return nil }
            locationId = id
            folder = parts.count > 1 ? String(parts[1]) : ""
        }

        init(locationId: Int64, folder: String) {
            self.locationId = locationId
            self.folder = folder
        }
    }

    /// What a folder's menu offers.
    enum Offer: Equatable, Sendable {
        /// The folder is carried by this sync. `partOf`: it is inside a
        /// side and not the side itself.
        case syncNow(syncId: Int64, name: String, partOf: Bool)
        case stop(syncId: Int64, name: String)
        /// One tap makes a sync to `path` in `destination`.
        case syncTo(destination: Destination, path: String, label: String)
        /// Nothing is known about where to: New Sync asks.
        case choose
        case refused(Refusal)
    }

    enum Refusal: Equatable, Sendable {
        case lockedVault(String)
        case ferrysOwn
        case holdsASync(String)

        var words: String {
            switch self {
            case .lockedVault(let name): String(localized: "Unlock “\(name)” and Sync")
            case .ferrysOwn: String(localized: "Ferry Keeps This Folder for Itself")
            case .holdsASync(let name): String(localized: "A Folder in Here Is Already Synced (“\(name)”)")
            }
        }
    }

    /// Everything the choice depends on, so that it can be worked out
    /// (and tested) without a screen.
    struct Scene: Sendable {
        var syncs: [SyncOverview]
        /// Every location, the hidden ones that are syncs' folders too.
        var locations: [LocationRecord]
        /// The syncs running now.
        var running: Set<Int64> = []
        /// The places that are locked vaults, by location, with their names.
        var locked: [Int64: String] = [:]
        /// Where the person syncs to: chosen in Settings, or the last used.
        var destination: Destination?
        /// Locations whose top is a server's list of shares: no folder can
        /// be made beside them (SPEC §8.11).
        var shareTops: Set<Int64> = []
    }

    // MARK: The offer

    static func offer(locationId: Int64, path rawPath: String, in scene: Scene) -> Offer {
        let path = trimmed(rawPath)
        guard let location = scene.locations.first(where: { $0.id == locationId }) else { return .choose }
        if let name = scene.locked[locationId] { return .refused(.lockedVault(name)) }
        if path.split(separator: "/").contains(".sync-trash") {
            return .refused(.ferrysOwn)
        }

        // A sync already carries it: run that one.
        var inside: SyncOverview?
        for sync in scene.syncs {
            for side in sides(of: sync, in: scene) {
                guard let found = SyncPlaces.path(path, in: locationId, insideSide: side) else { continue }
                if found.isEmpty {
                    let name = sync.sync.settings.name
                    return scene.running.contains(sync.sync.id) || sync.running
                        ? .stop(syncId: sync.sync.id, name: name)
                        : .syncNow(syncId: sync.sync.id, name: name, partOf: false)
                }
                inside = inside ?? sync
            }
        }
        if let inside {
            let name = inside.sync.settings.name
            return scene.running.contains(inside.sync.id) || inside.running
                ? .stop(syncId: inside.sync.id, name: name)
                : .syncNow(syncId: inside.sync.id, name: name, partOf: true)
        }
        // A sync's side is somewhere below it: the two would overlap (SPEC §6.12).
        if let holder = sync(withASideInside: path, of: locationId, in: scene) {
            return .refused(.holdsASync(holder.sync.settings.name))
        }

        // Where to. A folder on a server comes down to Ferry's own folder;
        // a folder here goes where this person's syncs go. A vault's inside
        // is never sent anywhere by one tap: where its files are readable
        // is a thing to choose.
        let destination: Destination?
        switch location.kind {
        case .remote: destination = ownFolder(in: scene.locations).map { Destination(locationId: $0.id, folder: "") }
        case .device, .iCloud: destination = scene.destination
        case .vault: destination = nil
        }
        guard let destination,
            let place = scene.locations.first(where: { $0.id == destination.locationId && !$0.hidden }),
            scene.locked[place.id] == nil,
            !(scene.shareTops.contains(place.id) && trimmed(destination.folder).isEmpty)
        else { return .choose }
        let name = folderName(path: path, location: location)
        let target = join(destination.folder, name)
        // Onto itself, into itself, or into or over another sync's side:
        // not something to do without asking.
        if place.id == locationId, overlaps(target, path) { return .choose }
        if carried(target, of: place.id, in: scene) || sync(withASideInside: target, of: place.id, in: scene) != nil {
            return .choose
        }
        return .syncTo(destination: destination, path: target, label: label(of: destination, place: place))
    }

    /// The name a one-tap sync's new folder gets, which is also the sync's:
    /// the folder's own, or the place's when the folder is its top.
    static func folderName(path: String, location: LocationRecord) -> String {
        let path = trimmed(path)
        let name = path.isEmpty ? location.name : FileNames.name(of: path)
        return name.replacingOccurrences(of: "/", with: "-")
    }

    /// "NAS", or "NAS › Backups".
    static func label(of destination: Destination, place: LocationRecord) -> String {
        let folder = trimmed(destination.folder)
        return folder.isEmpty ? place.name : place.name + SyncPlaces.separator + folder
    }

    /// The destination a sync's second folder gives the next one-tap sync:
    /// the place it is in, and the folder that holds it. A whole place as
    /// the second folder gives that place. A private folder gives nothing:
    /// it is nowhere another folder can be put beside.
    static func destination(after target: LocationRecord, among locations: [LocationRecord]) -> Destination? {
        guard let place = SyncPlaces.place(of: target, among: locations), place.kind != .vault else { return nil }
        if !target.hidden, PlaceWhere.of(target) == .hidden { return nil }
        let folder = SyncPlaces.folder(of: target)
        let parent = folder.split(separator: "/").dropLast().joined(separator: "/")
        return Destination(locationId: place.id, folder: parent)
    }

    /// Ferry's own folder among the locations: the app's `Documents`.
    static func ownFolder(in locations: [LocationRecord]) -> LocationRecord? {
        locations.first { location in
            guard location.kind == .device, !location.hidden, !location.hasBookmark else { return false }
            if case .files(let crumbs, _) = PlaceWhere.of(location) { return crumbs.count == 2 }
            return false
        }
    }

    // MARK: Paths

    private static func sides(of sync: SyncOverview, in scene: Scene) -> [LocationRecord] {
        let ids = [sync.sync.settings.hubLocationId] + sync.targets.map(\.locationId)
        return ids.compactMap { id in scene.locations.first { $0.id == id } }
    }

    /// Whether a folder is a side of a sync, or inside one.
    private static func carried(_ path: String, of locationId: Int64, in scene: Scene) -> Bool {
        scene.syncs.contains { sync in
            sides(of: sync, in: scene).contains { SyncPlaces.path(path, in: locationId, insideSide: $0) != nil }
        }
    }

    /// A sync with a side strictly inside a folder.
    private static func sync(withASideInside path: String, of locationId: Int64, in scene: Scene) -> SyncOverview? {
        scene.syncs.first { sync in
            sides(of: sync, in: scene).contains { side in
                guard side.hidden, side.parentLocationId == locationId else { return false }
                let folder = SyncPlaces.folder(of: side)
                return path.isEmpty ? !folder.isEmpty : folder.hasPrefix(path + "/")
            }
        }
    }

    private static func overlaps(_ one: String, _ other: String) -> Bool {
        one == other || one.isEmpty || other.isEmpty || one.hasPrefix(other + "/") || other.hasPrefix(one + "/")
    }

    private static func trimmed(_ path: String) -> String {
        path.split(separator: "/").joined(separator: "/")
    }

    private static func join(_ folder: String, _ name: String) -> String {
        let folder = trimmed(folder)
        return folder.isEmpty ? name : folder + "/" + name
    }
}

/// Where one-tap syncs go, kept between launches (SPEC §16.2).
///
/// Two answers, the first that there is: the one chosen in Settings, and
/// the place the last sync made was sent to.
@MainActor
@Observable
final class QuickSyncStore {
    static let shared = QuickSyncStore()

    private static let chosenKey = "quickSync.chosen"
    private static let lastKey = "quickSync.last"

    /// Chosen in Settings. `nil`: wherever the last sync went.
    var chosen: QuickSync.Destination? { didSet { save(chosen, Self.chosenKey) } }
    /// Where the last sync that was made went.
    var last: QuickSync.Destination? { didSet { save(last, Self.lastKey) } }

    var destination: QuickSync.Destination? { chosen ?? last }

    /// Whether this launch reads and writes what is kept: not one a test
    /// started, which must not meet what another left (`LaunchArguments`).
    private let keeps = LaunchArguments.keepsAcrossLaunches(.place)

    init() {
        if keeps {
            chosen = Self.read(Self.chosenKey)
            last = Self.read(Self.lastKey)
        } else if let given = LaunchArguments.string("FerryQuickDestination") {
            // `-FerryQuickDestination 2:Backups`, or `name:NAS` for a place
            // whose number a test cannot know: for the interface tests.
            if given.hasPrefix("name:") {
                placeNamedByATest = String(given.dropFirst(5))
            } else {
                last = QuickSync.Destination(argument: given)
            }
        }
    }

    /// A place a test named as where to sync to; found by its name once
    /// the places are known (`resolved(among:)`). Never set by a person.
    private var placeNamedByATest: String?

    /// The destination, with a place a test named looked up.
    func resolved(among locations: [LocationRecord]) -> QuickSync.Destination? {
        if let destination { return destination }
        guard let name = placeNamedByATest, let place = locations.first(where: { $0.name == name && !$0.hidden })
        else { return nil }
        return QuickSync.Destination(locationId: place.id, folder: "")
    }

    private static func read(_ key: String) -> QuickSync.Destination? {
        UserDefaults.standard.data(forKey: key).flatMap {
            try? JSONDecoder().decode(QuickSync.Destination.self, from: $0)
        }
    }

    private func save(_ value: QuickSync.Destination?, _ key: String) {
        guard keeps else { return }
        if let value, let data = try? JSONEncoder().encode(value) {
            UserDefaults.standard.set(data, forKey: key)
        } else {
            UserDefaults.standard.removeObject(forKey: key)
        }
    }
}

/// What the app says after one tap made a sync: where it is going, with
/// Options, and for a few seconds Cancel.
struct QuickSyncNotice: Identifiable, Equatable, Sendable {
    let id = UUID()
    /// The sync that was made. `nil` once it was cancelled: the notice
    /// then only says what became of it.
    var syncId: Int64?
    var text: String
}

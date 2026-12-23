import FerryCore
import Foundation

/// Folders as the two sides of a sync.
///
/// The core joins **locations** (`SyncDraft` holds location IDs). A folder
/// below a location's top becomes a side through `addSyncFolder`, which
/// answers with a location of its own that is `hidden`: it is no place to
/// browse, it is never listed, and it is named by the place it is inside
/// and the path to it (SPEC §6.21).
enum SyncPlaces {
    /// What sits between a place and the folder inside it: "NAS › Photos/2026".
    static let separator = " › "

    /// The location that is exactly this folder: the one given when the
    /// folder is its top, or the core's hidden location for it. A target's
    /// folder is made when it is not there; a hub's must be.
    static func location(for folder: String, in location: LocationRecord, role: SyncSideRole, core: any CoreClient)
        async throws -> LocationRecord
    {
        if folder.isEmpty { return location }
        return try await core.addSyncFolder(locationId: location.id, path: folder, createFolder: role == .target)
    }

    /// The place a location is reached through: itself, or for a sync's
    /// folder the listed location it is inside.
    static func place(of location: LocationRecord, among locations: [LocationRecord]) -> LocationRecord? {
        guard location.hidden else { return location }
        return locations.first { $0.id == location.parentLocationId && !$0.hidden }
    }

    /// The path of a sync's folder inside its place, without slashes at
    /// either end. Empty for a place itself.
    static func folder(of location: LocationRecord) -> String {
        guard location.hidden, var path = location.parentPath else { return "" }
        while path.hasPrefix("/") { path.removeFirst() }
        while path.hasSuffix("/") { path.removeLast() }
        return path
    }

    /// How a side of a sync is named, everywhere one is: a place by its
    /// name ("NAS"), a folder inside one by the place and the path
    /// ("NAS › Photos/2026"). Never the hidden location's own name.
    static func label(_ location: LocationRecord, among locations: [LocationRecord]) -> String {
        guard location.hidden else { return location.name }
        let place = place(of: location, among: locations)?.name ?? String(localized: "A removed location")
        let folder = folder(of: location)
        return folder.isEmpty ? place : place + separator + folder
    }

    /// Where an item of a location is inside a side of a sync: its path
    /// below the side's top. `nil` when the side does not hold it. Empty
    /// when the item is the side's own folder.
    static func path(_ path: String, in locationId: Int64, insideSide side: LocationRecord) -> String? {
        if side.id == locationId { return path }
        guard side.hidden, side.parentLocationId == locationId else { return nil }
        let folder = folder(of: side)
        if folder.isEmpty { return path }
        if path == folder { return "" }
        return path.hasPrefix(folder + "/") ? String(path.dropFirst(folder.count + 1)) : nil
    }

    /// The name a sync is offered when this is what it syncs: the folder's
    /// own name, or the place's.
    static func suggestedName(for location: LocationRecord) -> String {
        let folder = folder(of: location)
        return folder.isEmpty ? location.name : FileNames.name(of: folder)
    }

    /// "Private in Ferry" (SPEC §19.6): a folder in the app's own support
    /// directory, hidden from Files and other apps.
    static func privateLocation(named name: String, among known: [LocationRecord], core: any CoreClient) async throws
        -> LocationRecord
    {
        let support = try await core.folders().supportDir
        let base = support.hasSuffix("/") ? String(support.dropLast()) : support
        let safe = name.replacingOccurrences(of: "/", with: "-").trimmingCharacters(in: .whitespaces)
        let path = base + "/Private/" + (safe.isEmpty ? "Sync" : safe)
        if let existing = known.first(where: { $0.kind == .device && $0.path == path }) { return existing }
        return try await core.addLocation(
            draft: LocationDraft(
                name: String(localized: "\(safe.isEmpty ? "Sync" : safe) (Private in Ferry)"), connectionId: nil,
                path: path, bookmark: nil, createFolder: true, probe: true))
    }
}

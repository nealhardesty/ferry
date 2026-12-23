import FerryCore
import Foundation

/// Folders as the two sides of a sync.
///
/// The core joins **locations**, not folders inside them (`SyncDraft` holds
/// location IDs). So choosing a folder below a location's top means making
/// a location for that folder, or finding the one already made for it.
enum SyncPlaces {
    /// A location's path with a folder below it.
    static func path(of location: LocationRecord, adding folder: String) -> String {
        let base =
            location.path.count > 1 && location.path.hasSuffix("/") ? String(location.path.dropLast()) : location.path
        if folder.isEmpty { return base }
        return base.isEmpty ? folder : base + "/" + folder
    }

    /// The name a folder's own location gets: "Notes (On My iPhone)".
    static func name(for folder: String, in location: LocationRecord) -> String {
        String(localized: "\(FileNames.name(of: folder)) (\(location.name))")
    }

    /// The location that is exactly this folder: the one given when the
    /// folder is its top, one made earlier for the same folder, or a new one.
    /// A vault is joined whole: a folder inside one cannot be a location.
    static func location(
        for folder: String, in location: LocationRecord, among known: [LocationRecord], core: any CoreClient
    ) async throws -> LocationRecord {
        if folder.isEmpty || location.kind == .vault { return location }
        let wanted = path(of: location, adding: folder)
        if let existing = known.first(where: {
            $0.kind == location.kind && $0.connectionId == location.connectionId && $0.path == wanted
        }) {
            return existing
        }
        let made = try await core.addLocation(
            draft: LocationDraft(
                name: name(for: folder, in: location), connectionId: location.connectionId, path: wanted,
                bookmark: nil, createFolder: false, probe: true))
        // Browse and the pickers leave it out while `location` is listed:
        // the folder is already reached through it (`PlaceVisibility`).
        await PlaceVisibility.noteMadeForSync(made.id, core: core)
        return made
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

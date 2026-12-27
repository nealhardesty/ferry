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

    /// The name a new sync is offered, made from its two folders, so that
    /// nobody has to think of one: "Photos" when both sides are folders of
    /// that name, "Photos and NAS" otherwise, and the first folder's own
    /// name while there is only one. A folder Ferry made for the sync
    /// ("Private in Ferry") does not name it: that folder is named after
    /// the sync.
    static func suggestedName(hub: LocationRecord?, target: LocationRecord?, among locations: [LocationRecord])
        -> String?
    {
        func short(_ location: LocationRecord) -> String {
            let folder = folder(of: location)
            if !folder.isEmpty { return FileNames.name(of: folder) }
            return place(of: location, among: locations)?.name ?? location.name
        }
        func isPrivate(_ location: LocationRecord) -> Bool {
            location.kind == .device && !location.hidden && location.path.contains("/Private/")
        }
        guard let hub else { return target.map(short) }
        let first = short(hub)
        guard let target, !isPrivate(target) else { return first }
        let second = short(target)
        if isPrivate(hub) { return second }
        if first.compare(second, options: [.caseInsensitive, .diacriticInsensitive]) == .orderedSame { return first }
        return String(localized: "\(first) and \(second)")
    }

    /// Names a new sync's private folder after the sync. The folder is
    /// made when it is chosen, which is usually before the sync has the
    /// name it ends with: "On My iPhone (Private in Ferry)" tells nobody
    /// which sync it belongs to. One that another sync also uses keeps
    /// its name.
    static func namePrivateFolders(of sync: SyncOverview, core: any CoreClient) async {
        guard let support = try? await core.folders().supportDir,
            let locations = try? await core.locations(), let syncs = try? await core.syncs()
        else { return }
        let base = (support.hasSuffix("/") ? String(support.dropLast()) : support) + "/Private/"
        let settings = sync.sync.settings
        let wanted = privateName(settings.name)
        for id in [settings.hubLocationId] + settings.targetLocationIds {
            guard let location = locations.first(where: { $0.id == id }), location.kind == .device,
                !location.hidden, location.path.hasPrefix(base), location.name != wanted,
                !locations.contains(where: { $0.name == wanted })
            else { continue }
            let shared = syncs.contains { other in
                other.sync.id != sync.sync.id
                    && ([other.sync.settings.hubLocationId] + other.sync.settings.targetLocationIds).contains(id)
            }
            if !shared { _ = try? await core.renameLocation(id: id, name: wanted) }
        }
    }

    private static func privateName(_ name: String) -> String {
        let safe = name.replacingOccurrences(of: "/", with: "-").trimmingCharacters(in: .whitespaces)
        return String(localized: "\(safe.isEmpty ? "Sync" : safe) (Hidden from Other Apps)")
    }

    /// "A New Folder in Ferry" (SPEC §19.6): a folder made in Ferry's own
    /// Documents, named after the sync, as a side. It is in the Files app
    /// under On My iPhone › Ferry, where other apps can open it: what
    /// "on this device" is expected to mean.
    ///
    /// `own` is Ferry's own folder as a location. A name already taken by
    /// something else there gets a number, so that a new sync never lands
    /// in a folder that holds other things.
    static func visibleLocation(named name: String, in own: LocationRecord, core: any CoreClient) async throws
        -> LocationRecord
    {
        let safe = name.replacingOccurrences(of: "/", with: "-").trimmingCharacters(in: .whitespaces)
        let base = safe.isEmpty ? String(localized: "Sync") : safe
        let page = try await core.browse(
            request: BrowseRequest(
                locationId: own.id, path: "", sort: nil, showHidden: true, mode: .refresh, offset: 0, limit: 5000))
        let taken = Set(page.items.map { $0.name.lowercased() })
        var folder = base
        var number = 2
        while taken.contains(folder.lowercased()) {
            folder = "\(base) \(number)"
            number += 1
        }
        _ = try await core.createFolder(locationId: own.id, path: folder)
        return try await location(for: folder, in: own, role: .target, core: core)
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
                name: privateName(name), connectionId: nil,
                path: path, bookmark: nil, createFolder: true, probe: true))
    }
}

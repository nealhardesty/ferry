import FerryCore
import Foundation

/// Which locations are left out of a list of places to browse or to pick
/// from, and why.
///
/// Two kinds of location exist only because of how something is stored, and
/// are noise beside the places a person added:
///
/// - **A vault's encrypted files.** Create Vault makes a folder and a
///   location on it, "<vault> (encrypted files)". Its files are reached
///   through the vault; the ciphertext is of no use to look at, and a file
///   copied into it by hand could damage the vault (`VaultStorage`).
/// - **A folder a sync was pointed at.** The core joins locations, not
///   folders, so choosing "NAS › Photos › 2026" as a side of a sync makes a
///   location "2026 (NAS)". The same folder is already reached through NAS.
///   It is left out **while the location it is inside is still listed**: a
///   folder with no other way in ("Private in Ferry") always shows.
///
/// Settings → Files and Transfers → "Show storage locations" lists them all
/// (`app.show_storage_locations`). Nothing is ever hidden from Settings →
/// Places, where every location can be renamed and removed.
enum PlaceVisibility {
    /// The locations a sync made for a folder below another location's top,
    /// as a JSON array of location IDs. Under `app.`, which the core keeps
    /// for the apps' own values; Android can keep the same key.
    static let syncFoldersKey = "app.sync_folder_locations"
    /// Whether the locations left out are listed after all.
    static let showAllKey = "app.show_storage_locations"

    /// The locations to leave out of Browse and of the pickers.
    static func tuckedAway(core: any SetupCore, locations: [LocationRecord], vaults: [VaultStatus]) async -> Set<Int64>
    {
        if await showsAll(core: core) { return [] }
        let storage = await VaultStorage.hidden(core: core, vaults: vaults)
        let made = await ids(core: core, key: syncFoldersKey)
        return storage.union(reachableElsewhere(made, among: locations, without: storage))
    }

    /// Of the locations a sync made, the ones whose folder is inside another
    /// location that is itself listed.
    static func reachableElsewhere(_ made: Set<Int64>, among locations: [LocationRecord], without hidden: Set<Int64>)
        -> Set<Int64>
    {
        let listed = locations.filter { !made.contains($0.id) && !hidden.contains($0.id) }
        return Set(
            locations.filter { location in
                made.contains(location.id) && listed.contains { holds($0, location) }
            }.map(\.id))
    }

    /// Whether `inner`'s folder is below `outer`'s, on the same store.
    static func holds(_ outer: LocationRecord, _ inner: LocationRecord) -> Bool {
        guard outer.kind == inner.kind, outer.connectionId == inner.connectionId, outer.id != inner.id else {
            return false
        }
        let base = trimmed(outer.path)
        let path = trimmed(inner.path)
        if base.isEmpty { return !path.isEmpty }
        return path.hasPrefix(base + "/")
    }

    /// Notes that a location was made for a sync's folder.
    static func noteMadeForSync(_ locationId: Int64, core: any SetupCore) async {
        let known = await ids(core: core, key: syncFoldersKey)
        guard !known.contains(locationId) else { return }
        let json = "[" + known.union([locationId]).sorted().map(String.init).joined(separator: ",") + "]"
        try? await core.setSetting(key: syncFoldersKey, json: json)
    }

    static func showsAll(core: any SetupCore) async -> Bool {
        (try? await core.settingJSON(key: showAllKey)) == "true"
    }

    private static func ids(core: any SetupCore, key: String) async -> Set<Int64> {
        // Unset reads as an error or as `null`: either way, none.
        guard let json = try? await core.settingJSON(key: key),
            let ids = try? JSONDecoder().decode([Int64].self, from: Data(json.utf8))
        else { return [] }
        return Set(ids)
    }

    private static func trimmed(_ path: String) -> String {
        var path = path
        while path.hasSuffix("/") { path.removeLast() }
        while path.hasPrefix("/") { path.removeFirst() }
        return path
    }
}

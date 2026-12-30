import FerryCore
import Foundation

/// Which locations are left out of a list of places to browse or to pick
/// from, and why (SPEC §16.5).
///
/// Two kinds of location exist only because of how something is stored, and
/// are noise beside the places a person added:
///
/// - **A folder that is a side of a sync.** The core joins locations, so a
///   sync of "NAS › Photos › 2026" has a location for that folder. The core
///   makes it (`add_sync_folder`), marks it `hidden`, says which location
///   and path it stands for, and removes it when nothing uses it. It is
///   never listed anywhere, and wherever it is named it is named as what it
///   stands for: "NAS › Photos/2026".
/// - **A vault's encrypted files.** Create Vault makes a folder and a
///   location on it, "<vault> (encrypted files)". Its files are reached
///   through the vault; the ciphertext is of no use to look at, and a file
///   copied into it by hand could damage the vault (`VaultStorage`). The
///   app remembers which locations it made for this. Settings › Files ›
///   "Show storage locations" lists them (`app.show_storage_locations`).
///
/// **A repository is a place, wherever it is kept** (SPEC §11.1). One inside
/// another location is a folder of it to the core, `hidden` like a sync's
/// side, but it has a name of its own and is listed under it.
enum PlaceVisibility {
    /// Whether a vault's storage locations are listed after all.
    static let showAllKey = "app.show_storage_locations"

    /// The locations to leave out of Browse and of the pickers.
    static func tuckedAway(
        core: any SetupCore & GitCore, locations: [LocationRecord], vaults: [VaultStatus]
    ) async -> Set<Int64> {
        var hidden = Set(locations.filter(\.hidden).map(\.id))
        if !hidden.isEmpty {
            hidden.subtract(((try? await core.gitRepositories()) ?? []).map(\.locationId))
        }
        if await showsAll(core: core) { return hidden }
        return hidden.union(await VaultStorage.hidden(core: core, vaults: vaults))
    }

    /// A location's name as a person knows it: its own, or for a folder
    /// standing in as a sync's side, the location it is in and the path.
    static func name(of location: LocationRecord, among locations: [LocationRecord]) -> String {
        guard location.hidden, let parent = locations.first(where: { $0.id == location.parentLocationId }) else {
            return location.name
        }
        let path = (location.parentPath ?? "").trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return path.isEmpty ? parent.name : "\(parent.name) › \(path)"
    }

    static func showsAll(core: any SetupCore) async -> Bool {
        (try? await core.settingJSON(key: showAllKey)) == "true"
    }
}

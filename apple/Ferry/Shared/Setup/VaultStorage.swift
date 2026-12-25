import FerryCore
import Foundation

/// Which locations back a vault, for any screen that lists places.
///
/// A vault is two locations: its inside (`kind == .vault`) and the one that
/// holds its encrypted files (`VaultRecord.storageLocationId`). Create Vault
/// usually makes that second one itself, in a folder of its own, named
/// "<vault> (encrypted files)". Such a location is noise in a list of places
/// to browse, and this says which they are:
///
///     let hidden = await VaultStorage.hidden(core: core, vaults: vaults)
///     locations.filter { !hidden.contains($0.id) }
///
/// A location the user added themselves is never hidden, even when a vault
/// sits at its top: it was theirs first. Screens under the root can read
/// the same thing live from `SetupSession.hiddenStorageLocations`.
enum VaultStorage {
    /// The locations Create Vault made, whether or not a vault is still in
    /// them. Kept by the core as the setting `app.vault_storage_locations`.
    static func madeForVaults(core: any SetupCore) async -> Set<Int64> {
        // Unset reads as an error or as `null`: either way, none.
        guard let json = try? await core.settingJSON(key: SetupSession.vaultStorageKey),
            let ids = try? JSONDecoder().decode([Int64].self, from: Data(json.utf8))
        else { return [] }
        return Set(ids)
    }

    /// The locations to leave out of a list of places: made for a vault and
    /// still holding one.
    static func hidden(core: any SetupCore, vaults: [VaultStatus]) async -> Set<Int64> {
        await madeForVaults(core: core).intersection(vaults.map(\.vault.storageLocationId))
    }
}

extension VaultStatus {
    /// Whether this vault's encrypted files are kept in the location.
    func isStored(in locationId: Int64) -> Bool { vault.storageLocationId == locationId }
}

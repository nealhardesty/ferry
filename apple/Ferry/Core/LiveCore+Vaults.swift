import FerryCore

/// The vault calls, forwarded to the generated `Core` (SPEC §10).
extension LiveCore {
    nonisolated var vaultNotices: [VaultNotice] { FerryCore.vaultNotices() }

    func vaults() async throws -> [VaultStatus] {
        try await running().vaults()
    }

    func vault(id: Int64) async throws -> VaultStatus {
        try await running().vault(vaultId: id)
    }

    func detectVault(locationId: Int64) async throws -> VaultDetection {
        try await running().detectVault(locationId: locationId)
    }

    func createVault(request: VaultCreateRequest) async throws -> VaultStatus {
        try await running().createVault(request: request)
    }

    func addVault(locationId: Int64, name: String) async throws -> VaultStatus {
        try await running().addVault(locationId: locationId, name: name)
    }

    func unlockVault(id: Int64, password: String?) async throws -> VaultStatus {
        // Entries that cannot be read fail the listing; they are never left
        // out, because a sync would take a missing entry for a deletion
        // (SPEC §10.4).
        try await running().unlockVault(vaultId: id, password: password, skipUnreadable: false)
    }

    func lockVault(id: Int64) async throws -> Bool {
        try running().lockVault(vaultId: id)
    }

    func lockAllVaults() async throws -> UInt32 {
        try running().lockAllVaults()
    }

    func updateVault(id: Int64, settings: VaultSettings, password: String?) async throws -> VaultStatus {
        try await running().updateVault(vaultId: id, settings: settings, password: password)
    }

    func removeVault(id: Int64) async throws {
        try await running().removeVault(vaultId: id)
    }
}

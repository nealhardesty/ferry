#if DEBUG
    import FerryCore

    /// The vault calls, answered from `PreviewSetup` (SPEC §10). The sample
    /// vaults open with `PreviewSetup.vaultPassword` and refuse anything else in
    /// the core's own words, so the unlock screen can be tried in a preview.
    extension PreviewCore {
        var vaultNotices: [VaultNotice] {
            [
                VaultNotice(
                    code: "vault.unaudited", level: .caution, title: "Unaudited: keep a second copy",
                    text: "Ferry reads and writes Cryptomator vaults with its own implementation of the "
                        + "published vault format. It is tested in both directions against the official "
                        + "Cryptomator command-line tool, but it has not been independently audited, and "
                        + "the official Cryptomator apps have not yet been checked against a vault Ferry "
                        + "wrote. Keep a second copy of anything in a vault that Ferry creates or writes to."
                ),
                VaultNotice(
                    code: "vault.format.shape-visible", level: .information,
                    title: "Sizes and structure are visible",
                    text: "File sizes, the number of files in each folder, the times of changes and the "
                        + "shape of the folder tree can be read from the encrypted vault. Names and "
                        + "contents cannot."),
                VaultNotice(
                    code: "vault.format.truncation", level: .information,
                    title: "A file cut short at a chunk boundary reads as a shorter file",
                    text: "Each 32 KiB chunk is sealed with its position, not with the file's length. If "
                        + "whole chunks are removed from the end of an encrypted file, what is left reads "
                        + "as a shorter file."),
                VaultNotice(
                    code: "vault.format.content-not-bound", level: .information,
                    title: "Contents are not sealed to names",
                    text: "Someone who can write to the vault's storage can exchange two encrypted "
                        + "files' contents, or put back an old version of a file, without the key."),
            ]
        }

        func vaults() async throws -> [VaultStatus] {
            setup.read { state in
                state.vaults.map { Self.status($0, state) }
                    .sorted { $0.vault.name.localizedStandardCompare($1.vault.name) == .orderedAscending }
            }
        }

        func vault(id: Int64) async throws -> VaultStatus {
            try setup.read { state in
                guard let vault = state.vaults.first(where: { $0.record.id == id }) else {
                    throw PreviewSetup.error(.notFound, "vault.not-found")
                }
                return Self.status(vault, state)
            }
        }

        func detectVault(locationId: Int64) async throws -> VaultDetection {
            await setup.pause()
            return setup.read { state in
                if state.vaults.contains(where: { $0.record.storageLocationId == locationId }) {
                    return .cryptomator
                }
                return state.unclaimedVaults[locationId] ?? .notAVault
            }
        }

        func createVault(request: VaultCreateRequest) async throws -> VaultStatus {
            let name = request.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { throw PreviewSetup.error(.unsupported, "vault.name.empty") }
            guard !request.password.isEmpty else { throw PreviewSetup.error(.auth, "vault.password.empty") }
            await setup.pause()
            let status = try setup.change { state -> VaultStatus in
                guard state.locations.contains(where: { $0.id == request.locationId && $0.kind != .vault })
                else { throw PreviewSetup.error(.notFound, "location.not-found") }
                guard state.unclaimedVaults[request.locationId] == nil,
                    !state.vaults.contains(where: { $0.record.storageLocationId == request.locationId })
                else { throw PreviewSetup.error(.conflict, "vault.exists") }
                let vault = Self.insert(
                    into: &state, name: name, storage: request.locationId, password: request.password,
                    unlocked: true, cipher: request.cipher, lockAfter: request.lockAfterSecs,
                    keep: request.keepPassword, unattended: request.unattended)
                return Self.status(vault, state)
            }
            announceVaults()
            send(.vaultUnlocked(vaultId: status.vault.id))
            return status
        }

        func addVault(locationId: Int64, name: String) async throws -> VaultStatus {
            let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { throw PreviewSetup.error(.unsupported, "vault.name.empty") }
            let status = try setup.change { state -> VaultStatus in
                if state.vaults.contains(where: { $0.record.storageLocationId == locationId }) {
                    throw PreviewSetup.error(.conflict, "vault.already-added")
                }
                switch state.unclaimedVaults[locationId] {
                case .cryptomator:
                    break
                case .legacy, .uvf:
                    throw PreviewSetup.error(.unsupported, "vault.unsupported")
                case .notAVault, nil:
                    throw PreviewSetup.error(.notFound, "vault.not-a-vault")
                }
                state.unclaimedVaults[locationId] = nil
                let vault = Self.insert(
                    into: &state, name: name, storage: locationId, password: PreviewSetup.vaultPassword,
                    unlocked: false, cipher: .aesCtrHmac, lockAfter: nil, keep: false, unattended: false)
                return Self.status(vault, state)
            }
            announceVaults()
            return status
        }

        func unlockVault(id: Int64, password: String?) async throws -> VaultStatus {
            await setup.pause()
            let status = try setup.change { state -> VaultStatus in
                guard let index = state.vaults.firstIndex(where: { $0.record.id == id }) else {
                    throw PreviewSetup.error(.notFound, "vault.not-found")
                }
                let vault = state.vaults[index]
                switch vault.fault {
                case .corrupt:
                    throw PreviewSetup.error(
                        .corrupt, "vault.corrupt", path: "masterkey.cryptomator",
                        message: "the master key file is damaged")
                case .unsupported:
                    throw PreviewSetup.error(
                        .unsupported, "vault.unsupported", message: "vault format 7; Ferry reads format 8")
                case .unreachable:
                    throw PreviewSetup.error(.unreachable, "store.unreachable", message: "connection timed out")
                case nil:
                    break
                }
                guard let given = password ?? (vault.record.keepPassword ? vault.password : nil) else {
                    throw PreviewSetup.error(.auth, "vault.password.needed")
                }
                guard given.precomposedStringWithCanonicalMapping == vault.password else {
                    throw PreviewSetup.error(.auth, "vault.password.wrong")
                }
                state.vaults[index].unlocked = true
                return Self.status(state.vaults[index], state)
            }
            send(.vaultUnlocked(vaultId: id))
            return status
        }

        func lockVault(id: Int64) async throws -> Bool {
            let was = try setup.change { state -> Bool in
                guard let index = state.vaults.firstIndex(where: { $0.record.id == id }) else {
                    throw PreviewSetup.error(.notFound, "vault.not-found")
                }
                defer { state.vaults[index].unlocked = false }
                return state.vaults[index].unlocked
            }
            if was { send(.vaultLocked(vaultId: id, reason: .user)) }
            return was
        }

        func lockAllVaults() async throws -> UInt32 {
            let ids = setup.change { state -> [Int64] in
                var ids: [Int64] = []
                for index in state.vaults.indices where state.vaults[index].unlocked {
                    state.vaults[index].unlocked = false
                    ids.append(state.vaults[index].record.id)
                }
                return ids
            }
            for id in ids { send(.vaultLocked(vaultId: id, reason: .user)) }
            return UInt32(ids.count)
        }

        func updateVault(id: Int64, settings: VaultSettings, password: String?) async throws -> VaultStatus {
            let name = settings.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { throw PreviewSetup.error(.unsupported, "vault.name.empty") }
            if settings.unattended, !settings.keepPassword {
                throw PreviewSetup.error(.unsupported, "vault.unattended.needs-password")
            }
            let status = try setup.change { state -> VaultStatus in
                guard let index = state.vaults.firstIndex(where: { $0.record.id == id }) else {
                    throw PreviewSetup.error(.notFound, "vault.not-found")
                }
                let old = state.vaults[index]
                let given = (password ?? "").isEmpty ? nil : password
                if settings.keepPassword {
                    if let given {
                        guard given == old.password else {
                            throw PreviewSetup.error(.auth, "vault.password.wrong")
                        }
                        state.vaults[index].unlocked = true
                    } else if !old.record.keepPassword {
                        throw PreviewSetup.error(.auth, "vault.password.needed")
                    }
                }
                state.vaults[index].record = VaultRecord(
                    id: id, name: name, storageLocationId: old.record.storageLocationId,
                    locationId: old.record.locationId, lockAfterSecs: settings.lockAfterSecs,
                    keepPassword: settings.keepPassword,
                    unattended: settings.keepPassword && settings.unattended,
                    createdMs: old.record.createdMs, updatedMs: PreviewData.now)
                if let inside = old.record.locationId,
                    let at = state.locations.firstIndex(where: { $0.id == inside })
                {
                    state.locations[at] = PreviewData.location(
                        id: inside, name: name, kind: .vault, path: "", vault: id)
                }
                return Self.status(state.vaults[index], state)
            }
            announceVaults()
            return status
        }

        func removeVault(id: Int64) async throws {
            let wasUnlocked = try setup.change { state -> Bool in
                guard let vault = state.vaults.first(where: { $0.record.id == id }) else {
                    throw PreviewSetup.error(.notFound, "vault.not-found")
                }
                state.vaults.removeAll { $0.record.id == id }
                state.locations.removeAll { $0.vaultId == id }
                // The encrypted files stay where they are: it can be added again.
                state.unclaimedVaults[vault.record.storageLocationId] = .cryptomator
                return vault.unlocked
            }
            if wasUnlocked { send(.vaultLocked(vaultId: id, reason: .removed)) }
            announceVaults()
        }

        // MARK: Helpers

        private func announceVaults() {
            send(.definitionsChanged(what: .vaults))
            send(.definitionsChanged(what: .locations))
        }

        private static func insert(
            into state: inout PreviewSetup.State, name: String, storage: Int64, password: String,
            unlocked: Bool, cipher: VaultCipher, lockAfter: UInt32?, keep: Bool, unattended: Bool
        ) -> PreviewSetup.Vault {
            state.nextId += 2
            let id = state.nextId - 1
            let inside = state.nextId
            let vault = PreviewSetup.Vault(
                record: VaultRecord(
                    id: id, name: name, storageLocationId: storage, locationId: inside,
                    lockAfterSecs: lockAfter, keepPassword: keep, unattended: unattended,
                    createdMs: PreviewData.now, updatedMs: PreviewData.now),
                password: password.precomposedStringWithCanonicalMapping, unlocked: unlocked, cipher: cipher,
                fault: nil)
            state.vaults.append(vault)
            state.locations.append(
                PreviewData.location(id: inside, name: name, kind: .vault, path: "", vault: id))
            return vault
        }

        private static func status(_ vault: PreviewSetup.Vault, _ state: PreviewSetup.State) -> VaultStatus {
            let standard =
                state.settings["security.vault_lock_after_secs"].flatMap { UInt32($0) } ?? 600
            return VaultStatus(
                vault: vault.record, unlocked: vault.unlocked, cipher: vault.unlocked ? vault.cipher : nil,
                vaultUuid: vault.unlocked ? "0193f1a2-7c3e-7b1d-9a55-\(String(format: "%012d", vault.record.id))" : nil,
                abilities: nil, idleSecs: vault.unlocked ? 42 : nil,
                lockAfterSecs: vault.record.lockAfterSecs ?? standard, unaudited: true)
        }
    }
#endif

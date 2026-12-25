import FerryCore
import Observation
import SwiftUI

/// One vault's own screen: its name, when it locks, whether its password is
/// kept, what the format does not protect, lock, remove (SPEC §10.5, §10.9).
@MainActor
@Observable
final class VaultDetailModel {
    private let session: SetupSession
    let vaultId: Int64

    private(set) var problem: Problem?
    private(set) var isWorking = false
    /// The vault was removed from Ferry: the screen should go.
    private(set) var removed = false

    init(session: SetupSession, vaultId: Int64) {
        self.session = session
        self.vaultId = vaultId
    }

    var status: VaultStatus? { session.vault(vaultId) }
    var storage: LocationRecord? { status.flatMap { session.location($0.vault.storageLocationId) } }
    var storageConnection: ConnectionRecord? { session.connection(storage?.connectionId) }
    var biometry: BiometryKind { session.services.authenticator.biometry() }

    /// What the format does not protect (SPEC §10.9), in the core's words.
    var notices: [VaultNotice] { session.core.vaultNotices }

    /// The lock-after time of the app's setting, for the "default" choice.
    var standardLockAfter: UInt32 { UInt32(clamping: session.settings.value(.vaultLockAfterSecs)) }

    func clearProblem() { problem = nil }

    func lock() async {
        await perform { _ = try await self.session.core.lockVault(id: self.vaultId) }
    }

    func rename(to name: String) async {
        guard let vault = status?.vault else { return }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed != vault.name else { return }
        await update(
            VaultSettings(
                name: trimmed, lockAfterSecs: vault.lockAfterSecs, keepPassword: vault.keepPassword,
                unattended: vault.unattended), password: nil)
    }

    /// `nil`: follow the setting. Zero: never for idleness.
    func setLockAfter(_ seconds: UInt32?) async {
        guard let vault = status?.vault, vault.lockAfterSecs != seconds else { return }
        await update(
            VaultSettings(
                name: vault.name, lockAfterSecs: seconds, keepPassword: vault.keepPassword,
                unattended: vault.unattended), password: nil)
    }

    /// Starts keeping the password behind Face ID. The core checks it
    /// against the vault before it is kept. Returns whether it was kept.
    @discardableResult
    func keepPassword(_ password: String) async -> Bool {
        guard let vault = status?.vault else { return false }
        return await update(
            VaultSettings(name: vault.name, lockAfterSecs: vault.lockAfterSecs, keepPassword: true, unattended: false),
            password: password)
    }

    /// Stops keeping the password, and deletes the kept one.
    func forgetPassword() async {
        guard let vault = status?.vault else { return }
        await update(
            VaultSettings(name: vault.name, lockAfterSecs: vault.lockAfterSecs, keepPassword: false, unattended: false),
            password: nil)
    }

    /// Removes the vault from Ferry. Its encrypted files are not touched,
    /// and it can be added again.
    func remove() async {
        await perform {
            try await self.session.core.removeVault(id: self.vaultId)
            self.removed = true
        }
    }

    @discardableResult
    private func update(_ settings: VaultSettings, password: String?) async -> Bool {
        await perform {
            _ = try await self.session.core.updateVault(id: self.vaultId, settings: settings, password: password)
        }
    }

    @discardableResult
    private func perform(_ work: @MainActor () async throws -> Void) async -> Bool {
        isWorking = true
        defer { isWorking = false }
        do {
            try await work()
            await session.refresh()
            problem = nil
            return true
        } catch {
            problem = VaultWords.problem(for: FerryError.from(error), storage: storage?.name)
            return false
        }
    }
}

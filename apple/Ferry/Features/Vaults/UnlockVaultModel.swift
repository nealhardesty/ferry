import FerryCore
import Observation
import SwiftUI

/// Unlocking one vault (SPEC §10.3, §10.6).
///
/// The password is typed, handed to the core, and cleared. When the vault
/// keeps its password, the Keychain gives it to the core behind Face ID and
/// this model never sees it (SPEC §14.2).
@MainActor
@Observable
final class UnlockVaultModel {
    enum Stage: Equatable, Sendable {
        case waiting
        case unlocking
        case unlocked
    }

    private let session: SetupSession
    let vaultId: Int64

    var password = ""
    /// Keep the password behind Face ID from now on.
    var keepFromNow = false

    private(set) var stage: Stage = .waiting
    private(set) var problem: Problem?
    /// How many times a typed password was refused, to say so plainly.
    private(set) var refusals = 0
    /// The kept password was tried and did not work, or the user chose to
    /// type instead.
    private(set) var typingInstead = false

    init(session: SetupSession, vaultId: Int64) {
        self.session = session
        self.vaultId = vaultId
    }

    var status: VaultStatus? { session.vault(vaultId) }
    var name: String { status?.vault.name ?? "" }

    /// The location the vault's encrypted files are in.
    var storage: LocationRecord? {
        status.flatMap { session.location($0.vault.storageLocationId) }
    }

    var biometry: BiometryKind { session.services.authenticator.biometry() }

    /// Whether the kept password is offered: one is kept, and it has not
    /// already failed.
    var offersKept: Bool {
        (status?.vault.keepPassword ?? false) && !typingInstead
    }

    /// Whether to offer keeping the password: the device has biometrics and
    /// the vault does not keep it already.
    var offersKeeping: Bool {
        biometry.hasBiometrics && !(status?.vault.keepPassword ?? false)
    }

    var canUnlock: Bool { !password.isEmpty && stage == .waiting }

    func typeInstead() {
        typingInstead = true
        problem = nil
    }

    /// Unlocks with the typed password.
    func unlock() async {
        guard canUnlock else { return }
        let typed = password
        await run(password: typed)
        if stage == .unlocked, keepFromNow, let vault = status?.vault {
            // Checked against the vault by the core before it is kept.
            _ = try? await session.core.updateVault(
                id: vaultId,
                settings: VaultSettings(
                    name: vault.name, lockAfterSecs: vault.lockAfterSecs, keepPassword: true, unattended: false),
                password: typed)
            await session.refresh()
        }
    }

    /// Unlocks with the kept password. The Keychain asks for Face ID.
    func unlockWithKept() async {
        guard stage == .waiting else { return }
        await run(password: nil)
    }

    private func run(password: String?) async {
        stage = .unlocking
        problem = nil
        do {
            _ = try await session.core.unlockVault(id: vaultId, password: password)
            self.password = ""
            await session.refresh()
            stage = .unlocked
            session.noteUnlocked(vaultId)
        } catch {
            let error = FerryError.from(error)
            stage = .waiting
            if password == nil {
                // Face ID dismissed: say nothing. Anything else: the kept
                // password is no use now, so offer the field.
                if error.kind() == .cancelled { return }
                typingInstead = true
                if error.detail().code == "vault.password.wrong" {
                    problem = Problem(
                        "The kept password no longer opens this vault.",
                        advice: "Its password was changed somewhere else. Type the new one.")
                    return
                }
            } else if error.detail().code == "vault.password.wrong" {
                refusals += 1
                self.password = ""
            }
            problem = VaultWords.problem(for: error, storage: storage?.name)
        }
    }
}

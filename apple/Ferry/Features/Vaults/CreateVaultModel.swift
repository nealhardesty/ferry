import FerryCore
import Observation
import SwiftUI

/// Creating a vault (SPEC §10.7): a name, where its encrypted files go, a
/// password typed twice, beside the notice that Ferry's vault code is
/// unaudited and that there is no way back from a forgotten password. The
/// notice asks for nothing: no switch (SPEC §10.6).
///
/// The password is held only while the sheet is up and is cleared the moment
/// the core has taken it.
@MainActor
@Observable
final class CreateVaultModel {
    /// Where in the chosen location the vault's folder goes.
    enum Placement: Hashable, Sendable {
        /// In a new folder named after the vault, which is what Cryptomator
        /// does and what lets one location hold several vaults.
        case newFolder
        /// At the top of the location itself.
        case top
    }

    enum Stage: Equatable, Sendable {
        case editing
        case creating
        case done(VaultStatus)
    }

    private let session: SetupSession
    private var core: any CoreClient { session.core }

    var name = ""
    var locationId: Int64?
    var placement: Placement = .newFolder
    var password = ""
    var confirmation = ""
    var cipher: VaultCipher = .aesGcm
    var keepPassword = false
    /// Lock after this many seconds without use. `nil`: the setting.
    var lockAfterSecs: UInt32?
    /// The user has read the unaudited notice and the no-recovery warning.

    private(set) var stage: Stage = .editing
    private(set) var problem: Problem?

    init(session: SetupSession, locationId: Int64? = nil) {
        self.session = session
        self.locationId = locationId
    }

    // MARK: What the form shows

    /// The notice to show plainly before a vault is made (SPEC §10.6).
    var caution: VaultNotice? {
        core.vaultNotices.first { $0.level == .caution }
    }

    /// The locations a vault's files can go in. Not a server's list of
    /// shares: nothing is made beside a share (SPEC §8.11).
    var locations: [LocationRecord] {
        let all = session.storageLocations
        let shares = ShareLevel.tops(among: all, connections: session.connections)
        return all.filter { !shares.contains($0.id) }
    }

    var location: LocationRecord? {
        locationId.flatMap { session.location($0) }
    }

    var strength: PasswordStrength { PasswordStrength.assess(password) }

    var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// The folder the vault will be made in, when it gets one of its own.
    var folderName: String {
        let cleaned = trimmedName.map { "/\\:".contains($0) ? "-" : $0 }
        return String(cleaned).trimmingCharacters(in: CharacterSet(charactersIn: ". "))
    }

    /// Whether the two passwords are both typed and differ.
    var mismatch: Bool {
        !confirmation.isEmpty && password != confirmation
    }

    var biometry: BiometryKind { session.services.authenticator.biometry() }

    /// Why Create is not available yet, in the order the form is filled.
    var missing: LocalizedStringResource? {
        if trimmedName.isEmpty { return "Give the vault a name." }
        if location == nil { return "Choose where the vault's files go." }
        if placement == .newFolder, folderName.isEmpty { return "Give the vault a name a folder can have." }
        if !strength.isAcceptable {
            return strength.level == .empty ? "Choose a password." : "The password is too short."
        }
        if confirmation.isEmpty { return "Type the password again." }
        if mismatch { return "The two passwords are different." }
        return nil
    }

    var canCreate: Bool { missing == nil && stage == .editing }

    // MARK: Doing it

    /// Chooses a location when none was given: Ferry's own folder, added
    /// here if this is the very first thing the user does.
    func prepare() async {
        if !locations.contains(where: { $0.id == locationId }) {
            if let own = await session.ownFolder() {
                locationId = own.id
            } else if let first = locations.first {
                locationId = first.id
            } else if let made = try? await session.addOwnFolder() {
                locationId = made.id
            }
        }
        if location.map({ session.vault(storedIn: $0.id) != nil }) == true { placement = .newFolder }
    }

    /// Creates the vault and leaves it unlocked.
    func create() async {
        guard canCreate, let base = location else { return }
        stage = .creating
        problem = nil
        var madeLocation: Int64?
        do {
            let storage: LocationRecord
            switch placement {
            case .top:
                storage = base
            case .newFolder:
                storage = try await makeStorage(in: base)
                madeLocation = storage.id
            }
            let status = try await core.createVault(
                request: VaultCreateRequest(
                    locationId: storage.id, name: trimmedName, password: password, cipher: cipher,
                    keepPassword: keepPassword, unattended: false, lockAfterSecs: lockAfterSecs))
            // The core has it; nothing here needs it any more.
            password = ""
            confirmation = ""
            // The folder made for its encrypted files is not a place to
            // browse: say so, for any list of places.
            if let madeLocation { await session.noteMadeForVault(madeLocation) }
            await session.refresh()
            stage = .done(status)
        } catch {
            let error = FerryError.from(error)
            // A location made only to hold this vault goes again. No file of
            // the user's is touched: the folder, if it was made, is empty.
            if let madeLocation { try? await session.removeLocation(madeLocation) }
            problem = VaultWords.problem(for: error, storage: base.name)
            stage = .editing
        }
    }

    /// The location for the vault's own folder: an existing one when the
    /// folder is already a location, a new one otherwise.
    private func makeStorage(in base: LocationRecord) async throws -> LocationRecord {
        let name = String(localized: "\(trimmedName) (encrypted files)")
        switch base.kind {
        case .device, .iCloud:
            let path = base.path.hasSuffix("/") ? base.path + folderName : base.path + "/" + folderName
            return try await core.addLocation(
                draft: LocationDraft(
                    name: name, connectionId: nil, path: path, bookmark: nil, createFolder: true, probe: true))
        case .remote, .vault:
            try await core.makeFolder(locationId: base.id, path: folderName)
            let path = base.path.isEmpty ? folderName : base.path + "/" + folderName
            return try await core.addLocation(
                draft: LocationDraft(
                    name: name, connectionId: base.connectionId, path: path, bookmark: nil,
                    createFolder: false, probe: true))
        }
    }
}

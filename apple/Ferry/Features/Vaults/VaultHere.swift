import FerryCore
import SwiftUI

/// The signs of a Cryptomator vault in a folder's listing (SPEC §10.3),
/// from the published format: `vault.cryptomator` (the vault's settings),
/// `masterkey.cryptomator` (its wrapped keys) and the folder `d` (its
/// encrypted files). Read from the listing the screen already has: no
/// request is made to find out.
///
/// | The folder holds | It is |
/// |---|---|
/// | `vault.cryptomator`, `masterkey.cryptomator` and `d` | A vault, to be looked at properly when asked |
/// | `masterkey.cryptomator` and `d`, no `vault.cryptomator` | A vault of the older format |
/// | `vault.cryptomator` and one of the other two | A vault with a part missing |
/// | One of the three among other things | Not a vault: a file that merely has the name |
enum VaultSigns {
    enum Finding: Equatable, Sendable {
        case vault
        case legacy
        /// `vault.cryptomator` is here, and this is not.
        case incomplete(missing: String)
    }

    static let settings = "vault.cryptomator"
    static let key = "masterkey.cryptomator"
    static let data = "d"

    /// What a listing shows. `entries`: each name, and whether it is a folder.
    static func find(in entries: [(name: String, isFolder: Bool)]) -> Finding? {
        let hasSettings = entries.contains { $0.name == settings && !$0.isFolder }
        let hasKey = entries.contains { $0.name == key && !$0.isFolder }
        let hasData = entries.contains { $0.name == data && $0.isFolder }
        switch (hasSettings, hasKey, hasData) {
        case (true, true, true): return .vault
        case (false, true, true): return .legacy
        case (true, false, true): return .incomplete(missing: key)
        case (true, true, false): return .incomplete(missing: data)
        default: return nil
        }
    }

    static func find(in items: [BrowseItem]) -> Finding? {
        find(in: items.map { (name: $0.name, isFolder: $0.kind == .folder) })
    }
}

/// The folders seen to be vaults while browsing, so that the listing
/// above one can mark it without asking anything (SPEC §16.2). Kept for
/// the life of the app only.
@MainActor
@Observable
final class VaultsSeen {
    static let shared = VaultsSeen()
    private(set) var folders: Set<String> = []

    private static func key(_ locationId: Int64, _ path: String) -> String {
        "\(locationId):" + path.split(separator: "/").joined(separator: "/")
    }

    func note(locationId: Int64, path: String) {
        let key = Self.key(locationId, path)
        if !folders.contains(key) { folders.insert(key) }
    }

    func isVault(locationId: Int64, path: String) -> Bool {
        folders.contains(Self.key(locationId, path))
    }
}

/// "This folder is a Cryptomator vault": shown at the top of a folder
/// whose listing has the signs of one (SPEC §10.3). Unlock adds the vault
/// to Ferry where it is and opens it, in one flow; a vault already in
/// Ferry is opened. Nothing is added unless the password opens it.
struct VaultHereCard: View {
    @Environment(BrowseServices.self) private var services
    @Environment(BrowsePane.self) private var pane
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    let ref: FolderRef
    let finding: VaultSigns.Finding

    @State private var working = false
    @State private var problem: Problem?
    /// The vault whose unlock sheet is up, and whether this card added it.
    @State private var unlocking: Unlocking?
    @State private var ending: Unlocking?

    private struct Unlocking: Identifiable {
        var id: Int64
        var addedHere: Bool
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label {
                Text(title).font(.headline)
            } icon: {
                Image(systemName: "lock.shield.fill").foregroundStyle(.tint)
            }
            Text(detail)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let problem {
                ProblemRow(problem: problem)
                    .accessibilityIdentifier("vaulthere.problem")
            }
            if finding == .vault, setup != nil {
                Button {
                    Task { await open() }
                } label: {
                    if working {
                        ProgressView()
                    } else {
                        Text(existing == nil ? "Unlock" : existing?.unlocked == true ? "Open" : "Unlock and Open")
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(working)
                .accessibilityIdentifier("vaulthere.unlock")
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.tint.opacity(0.1), in: .rect(cornerRadius: 14))
        .padding(.horizontal, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("vaulthere")
        .task(id: ref.id) { VaultsSeen.shared.note(locationId: ref.locationId, path: ref.path) }
        // Acted on once the sheet has gone: a stack whose path changes
        // while a sheet over it is leaving goes somewhere else (SPEC §27).
        .sheet(
            item: $unlocking,
            onDismiss: {
                guard let target = ending else { return }
                ending = nil
                Task { await unlockEnded(target) }
            }
        ) { target in
            if let setup {
                UnlockVaultView(session: setup, vaultId: target.id)
                    .onAppear { ending = target }
            }
        }
    }

    private var title: LocalizedStringKey {
        switch finding {
        case .vault: existing == nil ? "This folder is a Cryptomator vault" : "This folder is a vault in Ferry"
        case .legacy: "This folder is a Cryptomator vault of an older format"
        case .incomplete: "This folder is a Cryptomator vault with a part missing"
        }
    }

    private var detail: String {
        switch finding {
        case .vault:
            if let existing {
                return String(
                    localized:
                        "These are the encrypted files of “\(existing.vault.name)”. Open the vault to see what is in it."
                )
            }
            return String(
                localized:
                    "What you see here are its encrypted files. Unlock it with its password to see what is in it. Ferry adds the vault where it is: nothing is moved or changed."
            )
        case .legacy:
            return String(
                localized:
                    "Ferry reads vaults of format 8. Open this one once in Cryptomator, which brings it up to date, then come back."
            )
        case .incomplete(let missing):
            return String(
                localized:
                    "vault.cryptomator is here, but “\(missing)” is not. Ferry will not guess at a vault with a part missing. Restore it from a backup, or check the vault in Cryptomator."
            )
        }
    }

    /// The vault of Ferry's whose encrypted files this folder is.
    private var existing: VaultStatus? {
        guard let setup else { return nil }
        let path = ref.path.split(separator: "/").joined(separator: "/")
        return setup.vaults.first { status in
            let storage = status.vault.storageLocationId
            if storage == ref.locationId { return path.isEmpty }
            guard let folder = syncs?.location(storage), folder.hidden, folder.parentLocationId == ref.locationId
            else { return false }
            return SyncPlaces.folder(of: folder) == path
        }
    }

    private func open() async {
        guard let setup else { return }
        problem = nil
        if let existing {
            if existing.unlocked {
                show(existing)
            } else {
                unlocking = Unlocking(id: existing.vault.id, addedHere: false)
            }
            return
        }
        working = true
        defer { working = false }
        do {
            guard let location = services.location(ref.locationId) else { return }
            // The folder as a location of its own, hidden: what a sync's
            // folder is too (SPEC §6.21). Nothing is created.
            let folder = try await SyncPlaces.location(for: ref.path, in: location, role: .hub, core: services.core)
            // Looked at properly now: the listing only suggested it.
            let detection = try await setup.core.detectVault(locationId: folder.id)
            if let refusal = detection.problem {
                problem = refusal
                return
            }
            let name = ref.path.isEmpty ? AddVaultModel.suggestedName(for: location) : FileNames.name(of: ref.path)
            let added = try await setup.core.addVault(locationId: folder.id, name: name)
            await setup.refresh()
            await syncs?.reloadPlaces()
            unlocking = Unlocking(id: added.vault.id, addedHere: true)
        } catch {
            problem = VaultWords.problem(for: FerryError.from(error), storage: services.locationName(ref.locationId))
        }
    }

    /// The unlock sheet has gone. Unlocked: the vault's inside is shown,
    /// right here. Not unlocked, and added by this card a moment ago: it
    /// is taken out of Ferry again, so that a wrong password or a change
    /// of mind adds nothing. The encrypted files are never touched.
    private func unlockEnded(_ target: Unlocking) async {
        guard let setup else { return }
        await setup.refresh()
        if let status = setup.vault(target.id), status.unlocked {
            // By way of Browse's home. The screen at the foot of the stack
            // keeps the folder it was made for, so going from one
            // location's top straight to another's shows the old one.
            pane.root = nil
            pane.path = []
            try? await Task.sleep(for: .milliseconds(450))
            show(status)
        } else if target.addedHere {
            try? await setup.core.removeVault(id: target.id)
            await setup.refresh()
            await syncs?.reloadPlaces()
        }
    }

    private func show(_ status: VaultStatus) {
        guard let inside = status.vault.locationId else { return }
        pane.show(FolderRef(locationId: inside, path: "", locationName: status.vault.name))
    }
}

/// The mark of a folder known to be a vault, on its row in the listing
/// above it: known because the vault is in Ferry, or because the folder
/// was opened and seen to be one. Nothing is asked of the storage.
struct VaultFolderMark: View {
    @Environment(SetupSession.self) private var setup: SetupSession?
    @Environment(SyncsSession.self) private var syncs: SyncsSession?
    let locationId: Int64
    let path: String

    var body: some View {
        if known {
            Image(systemName: "lock.shield.fill")
                .font(.footnote)
                .foregroundStyle(.tint)
                .accessibilityLabel("A vault")
                .accessibilityIdentifier("item.vaultmark")
        }
    }

    private var known: Bool {
        if VaultsSeen.shared.isVault(locationId: locationId, path: path) { return true }
        guard let setup, let syncs else { return false }
        return setup.vaults.contains { status in
            guard let folder = syncs.location(status.vault.storageLocationId), folder.hidden,
                folder.parentLocationId == locationId
            else { return false }
            return SyncPlaces.folder(of: folder) == path.split(separator: "/").joined(separator: "/")
        }
    }
}

import FerryCore
import SwiftUI

/// Said wherever something is switched off because a vault of the sync is
/// open skipping unreadable entries (SPEC §10.4).
///
/// Through such a vault an entry that cannot be read is simply not listed,
/// and what is not listed looks deleted. So the core refuses whatever
/// removes for good on the strength of a listing: settling a conflict,
/// emptying the trash, deleting a sync with its trash, removing the copies
/// of something left out (`sync.locked.skipping_unreadable`). The buttons
/// are off before anyone can be refused, and this says why and how to end
/// it.
struct SkippingNotice: View {
    @Environment(SyncsSession.self) private var syncs
    @Environment(SetupSession.self) private var setup: SetupSession?
    let syncId: Int64
    /// What cannot be done here, as a sentence.
    let what: LocalizedStringResource

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label {
                Text(what).font(.subheadline.weight(.medium))
            } icon: {
                Image(systemName: "eye.slash").foregroundStyle(.orange)
            }
            Text(
                "A vault of this sync is unlocked skipping damaged files. A file that is skipped looks deleted, so nothing is deleted permanently while the vault is open this way."
            )
            .font(.footnote)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            if let vault, let setup {
                // An ordinary unlock ends the skipping: the core replaces
                // the vault's handle.
                Button("Unlock “\(vault.vault.name)” Without Skipping") {
                    setup.present(.unlock(vaultId: vault.vault.id))
                }
                .font(.subheadline.weight(.medium))
                .buttonStyle(.borderless)
                .accessibilityIdentifier("skipping.unlock-normally")
            } else {
                Text("Lock the vault, then unlock it without skipping.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("skipping.notice")
    }

    private var vault: VaultStatus? {
        syncs.sync(syncId).flatMap { syncs.skippingVault(of: $0) }
    }
}

extension SyncsSession {
    /// Whether a sync has a side in a vault that is open skipping
    /// unreadable entries, as the core last said (`SyncOverview`). Asked
    /// again whenever a vault locks or unlocks.
    func isSkipping(_ syncId: Int64) -> Bool {
        sync(syncId)?.skippingUnreadable ?? false
    }

    /// The same for one conflict: the session's answer when it knows the
    /// sync, since it is the newer, and the record's own otherwise.
    func isSkipping(_ conflict: ConflictRecord) -> Bool {
        sync(conflict.syncId)?.skippingUnreadable ?? conflict.skippingUnreadable
    }
}

import FerryCore
import SwiftUI

/// Every vault, with its lock (SPEC §10.6): unlock, lock, lock all, add.
/// Pushed inside whatever stack shows it.
struct VaultsView: View {
    @Environment(SetupSession.self) private var setup
    @State private var sheet: SetupSheet?
    @State private var problem: Problem?

    var body: some View {
        List {
            if setup.vaults.isEmpty {
                Section {
                    ContentUnavailableView {
                        Label("No vaults yet", systemImage: "lock.shield")
                    } description: {
                        Text(
                            "A vault is an encrypted folder, kept anywhere Ferry can reach. Cryptomator on a computer can open it too."
                        )
                    } actions: {
                        Button("New Vault") { sheet = .createVault(locationId: nil) }
                            .buttonStyle(.borderedProminent)
                            .accessibilityIdentifier("vaults.empty.create")
                        Button("Add Existing Vault") { sheet = .addVault(locationId: nil) }
                            .accessibilityIdentifier("vaults.empty.add")
                    }
                }
                .listRowBackground(Color.clear)
            } else {
                Section {
                    ForEach(setup.vaults, id: \.vault.id) { status in
                        NavigationLink(value: SettingsRoute.vault(status.vault.id)) {
                            VaultRow(status: status, storage: setup.location(status.vault.storageLocationId))
                        }
                        .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                            if status.unlocked {
                                Button {
                                    Task { await lock(status.vault.id) }
                                } label: {
                                    Label("Lock", systemImage: "lock")
                                }
                                .tint(.orange)
                            } else {
                                Button {
                                    sheet = .unlock(vaultId: status.vault.id)
                                } label: {
                                    Label("Unlock", systemImage: "lock.open")
                                }
                                .tint(.accentColor)
                            }
                        }
                        .accessibilityIdentifier("vaults.row.\(status.vault.name)")
                        .vaultActions(status.vault.id)
                        .linkRow()
                    }
                } footer: {
                    Text("Ferry's vault code is unaudited. Keep a second copy of what you put in a vault.")
                }
                if setup.vaults.contains(where: \.unlocked) {
                    Section {
                        Button {
                            Task { await lockAll() }
                        } label: {
                            Label("Lock All Vaults", systemImage: "lock.fill")
                        }
                        .accessibilityIdentifier("vaults.lock-all")
                    }
                }
            }
            Section {
                HandbookLink(.vaults)
            }
        }
        .navigationTitle("Vaults")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button {
                        sheet = .createVault(locationId: nil)
                    } label: {
                        Label("New Vault", systemImage: "plus")
                    }
                    .accessibilityIdentifier("vaults.add.create")
                    Button {
                        sheet = .addVault(locationId: nil)
                    } label: {
                        Label("Add Existing Vault", systemImage: "tray.and.arrow.down")
                    }
                    .accessibilityIdentifier("vaults.add.existing")
                } label: {
                    Label("Add", systemImage: "plus")
                }
                .accessibilityIdentifier("vaults.add")
            }
        }
        .setupSheets($sheet)
        .problemAlert($problem)
    }

    private func lock(_ id: Int64) async {
        do {
            _ = try await setup.core.lockVault(id: id)
            await setup.refresh()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    private func lockAll() async {
        do {
            _ = try await setup.core.lockAllVaults()
            await setup.refresh()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}

/// One vault in a list: its lock is a symbol and a word, never a colour
/// alone.
struct VaultRow: View {
    let status: VaultStatus
    let storage: LocationRecord?

    var body: some View {
        HStack(spacing: 12) {
            SymbolBadge(
                symbol: status.unlocked ? "lock.open.fill" : "lock.fill", tint: status.unlocked ? .green : .gray)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: status.vault.name)
                // On one line where it fits; at the largest text sizes,
                // one under the other, in full.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 4) {
                        Text(status.stateWords)
                        if let storage {
                            Text(verbatim: "·")
                            Text(verbatim: storage.name)
                        }
                    }
                    .lineLimit(1)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(status.stateWords)
                        if let storage {
                            Text(verbatim: storage.name)
                        }
                    }
                }
                .font(.subheadline)
                .foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

#if DEBUG
    #Preview {
        SetupPreview { _ in
            NavigationStack { VaultsView() }
        }
    }
#endif

import FerryCore
import SwiftUI

/// Add an existing vault (SPEC §16.2, "Vault sheets").
struct AddVaultView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    @State private var model: AddVaultModel
    @State private var unlocks: Int64?

    init(session: SetupSession, locationId: Int64? = nil) {
        _model = State(initialValue: AddVaultModel(session: session, locationId: locationId))
    }

    var body: some View {
        @Bindable var model = model
        NavigationStack {
            Form {
                Section {
                    if model.locations.isEmpty {
                        Text("Add the folder or server that holds the vault first, as a location.")
                            .foregroundStyle(.secondary)
                    } else {
                        Picker("Location", selection: $model.locationId) {
                            Text("Choose").tag(Int64?.none)
                            ForEach(model.locations, id: \.id) { location in
                                Text(verbatim: location.name).tag(Optional(location.id))
                            }
                        }
                        .accessibilityIdentifier("vault.add.location")
                    }
                } header: {
                    Text("Where the vault is")
                } footer: {
                    Text(
                        "Choose the location whose top folder holds vault.cryptomator. If the vault is in a folder further down, open that folder in Browse instead: Ferry sees the vault there and offers to unlock it."
                    )
                }

                switch model.finding {
                case .notLooked:
                    EmptyView()
                case .looking:
                    Section {
                        HStack(spacing: 10) {
                            ProgressView()
                            Text("Looking for a vault…")
                        }
                    }
                case .found:
                    Section {
                        Label("A Cryptomator vault is here.", systemImage: "checkmark.seal")
                            .accessibilityIdentifier("vault.add.found")
                        TextField("Name", text: $model.name)
                            .accessibilityIdentifier("vault.add.name")
                    } footer: {
                        Text("It is added locked. Nothing is read but the two files at its top.")
                    }
                case .refused(let problem):
                    Section {
                        ProblemRow(problem: problem)
                            .accessibilityIdentifier("vault.add.refused")
                    }
                }

                if let problem = model.problem {
                    Section { ProblemRow(problem: problem) }
                }
            }
            .navigationTitle("Add Existing Vault")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") {
                        Task { await model.add() }
                    }
                    .disabled(!model.canAdd)
                    .accessibilityIdentifier("vault.add.confirm")
                }
            }
            .task(id: model.locationId) { await model.look() }
            .onChange(of: model.added) { _, added in
                // Straight on to unlocking it: that is why it was added.
                if let added { unlocks = added.vault.id }
            }
            .sheet(
                isPresented: Binding(get: { unlocks != nil }, set: { if !$0 { unlocks = nil } }),
                onDismiss: { dismiss() }
            ) {
                if let unlocks { UnlockVaultView(session: setup, vaultId: unlocks) }
            }
        }
    }
}

#if DEBUG
    #Preview {
        SetupPreview { session in AddVaultView(session: session, locationId: 6) }
    }
#endif

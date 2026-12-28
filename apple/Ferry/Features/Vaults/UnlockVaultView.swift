import FerryCore
import SwiftUI

/// Unlock (SPEC §16.2, "Vault sheets"): the vault's name, where it is kept,
/// one field and one button. With a kept password, Face ID comes first and
/// the field is one tap away.
struct UnlockVaultView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var model: UnlockVaultModel
    @FocusState private var focused: Bool

    init(session: SetupSession, vaultId: Int64) {
        _model = State(initialValue: UnlockVaultModel(session: session, vaultId: vaultId))
    }

    private static let confirmRow = "vault.unlock.confirm-row"

    var body: some View {
        @Bindable var model = model
        NavigationStack {
            ScrollViewReader { scroller in
                Form {
                    Section {
                        VStack(spacing: 10) {
                            Image(systemName: model.stage == .unlocked ? "lock.open.fill" : "lock.fill")
                                .font(.largeTitle)
                                .foregroundStyle(.tint)
                                .contentTransition(.symbolEffect(.replace))
                                .accessibilityHidden(true)
                            Text(verbatim: model.name)
                                .font(.title2.bold())
                                .multilineTextAlignment(.center)
                                .accessibilityAddTraits(.isHeader)
                                .accessibilityIdentifier("vault.unlock.name")
                            if let storage = model.storage {
                                Text("Kept in \(storage.name)")
                                    .font(.subheadline)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 6)
                        .listRowBackground(Color.clear)
                    }

                    if model.offersKept {
                        Section {
                            Button {
                                Task { await model.unlockWithKept() }
                            } label: {
                                Label {
                                    Text("Unlock with \(Text(model.biometry.name))")
                                } icon: {
                                    Image(systemName: model.biometry.symbol)
                                }
                            }
                            .disabled(model.stage != .waiting)
                            .accessibilityIdentifier("vault.unlock.biometry")
                            Button("Type the Password Instead") { model.typeInstead() }
                                .accessibilityIdentifier("vault.unlock.type-instead")
                        }
                    } else {
                        Section {
                            SecretField(
                                title: "Password", text: $model.password, identifier: "vault.unlock.password",
                                focus: $focused
                            )
                            .submitLabel(.go)
                            .onSubmit { unlock() }
                            if model.offersKeeping {
                                Toggle(isOn: $model.keepFromNow) {
                                    Text("Unlock with \(Text(model.biometry.name)) from now on")
                                }
                                .accessibilityIdentifier("vault.unlock.keep")
                            }
                        } footer: {
                            if model.refusals >= 3 {
                                Text(
                                    "The password has been refused \(model.refusals) times. Ferry cannot recover or reset a vault's password; nobody can."
                                )
                                .accessibilityIdentifier("vault.unlock.refusals")
                            }
                        }
                    }

                    if let problem = model.problem {
                        Section {
                            ProblemRow(problem: problem)
                                .accessibilityIdentifier("vault.unlock.problem")
                            // The server the vault is kept on wants its
                            // sign-in again: here, not three screens away.
                            if let connectionId = model.storage?.connectionId {
                                SignInButton(connectionId: connectionId)
                            }
                        }
                    }

                    if !model.offersKept {
                        Section {
                            Button {
                                unlock()
                            } label: {
                                HStack {
                                    Spacer()
                                    if model.stage == .unlocking {
                                        ProgressView().padding(.trailing, 6)
                                        Text("Unlocking…")
                                    } else {
                                        Text("Unlock").fontWeight(.semibold)
                                    }
                                    Spacer()
                                }
                            }
                            .disabled(!model.canUnlock)
                            .accessibilityIdentifier("vault.unlock.confirm")
                            .id(Self.confirmRow)
                        }
                    }
                }
                // A refusal takes the place Unlock had and pushes it under
                // the keyboard on a phone: brought back, with the refusal
                // above it.
                .onChange(of: model.problem == nil) { _, none in
                    if !none { withAnimation { scroller.scrollTo(Self.confirmRow, anchor: .bottom) } }
                }
            }
            .navigationTitle("Unlock Vault")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .accessibilityIdentifier("vault.unlock.cancel")
                }
            }
            .onChange(of: model.stage) { _, stage in
                if stage == .unlocked { dismiss() }
            }
            .task {
                if model.offersKept {
                    await model.unlockWithKept()
                } else {
                    focused = true
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func unlock() {
        Task {
            await model.unlock()
            if model.stage == .waiting { focused = true }
        }
    }
}

#if DEBUG
    #Preview("Password") {
        SetupPreview { session in UnlockVaultView(session: session, vaultId: 1) }
    }
#endif

#if DEBUG
    #Preview("Kept password") {
        SetupPreview { session in UnlockVaultView(session: session, vaultId: 2) }
    }
#endif

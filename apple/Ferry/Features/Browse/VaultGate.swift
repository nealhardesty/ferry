import FerryCore
import SwiftUI

/// How Browse asks for a vault to be unlocked.
///
/// Browse shows a vault as a place, and a locked one as "Locked" with an
/// Unlock button (SPEC §16.4). The unlock screen itself belongs to the
/// vault screens, which supply it here, once, at the root:
///
///     .environment(\.vaultGate, VaultGate { location, done in
///         AnyView(VaultUnlockSheet(locationID: location.id, onDone: done))
///     })
///
/// `done` is called when the sheet should close, unlocked or not; Browse
/// hears about the unlock itself from the core's `VaultUnlocked` event.
/// Until one is supplied, Browse asks for the password with a plain sheet
/// of its own, so that it works standing alone.
struct VaultGate {
    var unlock: @MainActor (_ location: LocationRecord, _ done: @escaping @MainActor () -> Void) -> AnyView
}

extension EnvironmentValues {
    @Entry var vaultGate: VaultGate?
}

/// The sheet Browse presents for a locked vault: the supplied gate, or the
/// plain one.
struct VaultGateSheet: View {
    @Environment(\.vaultGate) private var gate
    @Environment(\.dismiss) private var dismiss
    let location: LocationRecord

    var body: some View {
        if let gate {
            gate.unlock(location) { dismiss() }
        } else {
            PlainUnlockSheet(location: location)
        }
    }
}

/// A password, and the core's answer in words. Nothing is kept: the
/// password crosses to the core once and is cleared (SPEC §10.5).
private struct PlainUnlockSheet: View {
    @Environment(BrowseServices.self) private var services
    @Environment(\.dismiss) private var dismiss
    let location: LocationRecord

    @State private var password = ""
    @State private var working = false
    @State private var failure: FerryError?
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    SecureField("Password", text: $password)
                        .textContentType(.password)
                        .focused($focused)
                        .submitLabel(.go)
                        .onSubmit { unlock() }
                        .accessibilityIdentifier("unlock.password")
                } footer: {
                    if let failure {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(failure.kind() == .auth ? "That password did not open the vault." : failure.headline)
                                .foregroundStyle(.red)
                            ErrorDetails(error: failure)
                        }
                        .accessibilityIdentifier("unlock.failure")
                    }
                }
            }
            .navigationTitle(Text("Unlock “\(location.name)”"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if working {
                        ProgressView()
                    } else {
                        Button("Unlock") { unlock() }
                            .disabled(password.isEmpty)
                            .accessibilityIdentifier("unlock.confirm")
                    }
                }
            }
            .onAppear { focused = true }
        }
        .presentationDetents([.medium])
    }

    private func unlock() {
        guard !password.isEmpty, !working, let vaultId = location.vaultId else { return }
        working = true
        let given = password
        Task {
            defer { working = false }
            do {
                _ = try await services.core.unlockVault(id: vaultId, password: given)
                password = ""
                dismiss()
            } catch let error as FerryError {
                failure = error
            } catch {
                failure = .unexpected(error)
            }
        }
    }
}

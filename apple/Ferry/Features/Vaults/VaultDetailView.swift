import FerryCore
import SwiftUI

/// One vault's own screen (SPEC §16.2, "vault settings").
struct VaultDetailView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    @State private var model: VaultDetailModel
    @State private var name = ""
    @State private var showsUnlock = false
    @State private var asksPassword = false
    @State private var passwordToKeep = ""

    init(session: SetupSession, vaultId: Int64) {
        _model = State(initialValue: VaultDetailModel(session: session, vaultId: vaultId))
    }

    var body: some View {
        Group {
            if let status = model.status {
                content(status)
            } else {
                ContentUnavailableView("This vault is no longer in Ferry", systemImage: "lock.slash")
            }
        }
        .navigationTitle(Text(verbatim: model.status?.vault.name ?? ""))
        .navigationBarTitleDisplayMode(.inline)
        .removeInToolbar(.vault(model.vaultId), title: "Remove from Ferry…") { dismiss() }
        .sheet(isPresented: $showsUnlock) {
            UnlockVaultView(session: setup, vaultId: model.vaultId)
        }
        .onChange(of: model.removed) { _, removed in
            if removed { dismiss() }
        }
        .onAppear { name = model.status?.vault.name ?? "" }
    }

    private func content(_ status: VaultStatus) -> some View {
        Form {
            Section {
                HStack(spacing: 14) {
                    SymbolBadge(
                        symbol: status.unlocked ? "lock.open.fill" : "lock.fill",
                        tint: status.unlocked ? .green : .gray, size: 44)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(status.stateWords)
                            .font(.headline)
                        Text(stateLine(status))
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("vault.detail.state")
                if status.unlocked, status.skippingUnreadable {
                    // Open in the mode that hides what cannot be read:
                    // no sync runs through it (SPEC §10.4).
                    Text(
                        "Files this vault cannot read are hidden, so its syncs wait. Lock it, then unlock it without skipping, and they run."
                    )
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    Button {
                        showsUnlock = true
                    } label: {
                        Label("Unlock Without Skipping…", systemImage: "lock.open")
                    }
                    .accessibilityIdentifier("vault.detail.unlock-normally")
                }
                if status.unlocked {
                    Button {
                        Task { await model.lock() }
                    } label: {
                        Label("Lock Now", systemImage: "lock")
                    }
                    .accessibilityIdentifier("vault.detail.lock")
                    if let inside = status.vault.locationId {
                        Button {
                            setup.openRequest = inside
                            setup.sheet = nil
                        } label: {
                            Label("Open in Browse", systemImage: "folder")
                        }
                        .accessibilityIdentifier("vault.detail.open")
                    }
                } else {
                    Button {
                        showsUnlock = true
                    } label: {
                        Label("Unlock…", systemImage: "lock.open")
                    }
                    .accessibilityIdentifier("vault.detail.unlock")
                }
            }

            if let problem = model.problem {
                Section {
                    ProblemRow(problem: problem)
                        .accessibilityIdentifier("vault.detail.problem")
                }
            }

            Section("Name") {
                TextField("Name", text: $name)
                    .submitLabel(.done)
                    .onSubmit { Task { await model.rename(to: name) } }
                    .accessibilityIdentifier("vault.detail.name")
            }

            Section {
                Picker(
                    "Lock after",
                    selection: Binding(
                        get: { status.vault.lockAfterSecs },
                        set: { value in Task { await model.setLockAfter(value) } })
                ) {
                    Text("The setting (\(VaultWords.lockAfter(model.standardLockAfter)))").tag(UInt32?.none)
                    ForEach(VaultWords.lockAfterChoices, id: \.self) { seconds in
                        Text(verbatim: VaultWords.lockAfter(seconds)).tag(Optional(seconds))
                    }
                }
                .accessibilityIdentifier("vault.detail.lock-after")
                if model.biometry.hasBiometrics || status.vault.keepPassword {
                    Toggle(
                        isOn: Binding(
                            get: { status.vault.keepPassword },
                            set: { keep in
                                if keep {
                                    passwordToKeep = ""
                                    asksPassword = true
                                } else {
                                    Task { await model.forgetPassword() }
                                }
                            })
                    ) {
                        Text("Unlock with \(Text(model.biometry.name))")
                    }
                    .accessibilityIdentifier("vault.detail.keep")
                }
            } header: {
                Text("Locking")
            } footer: {
                Text(
                    "A vault also locks when App Lock applies and when you lock it. Locking drops its keys at once. A kept password stays in this device's Keychain and is given up only to \(Text(model.biometry.name))."
                )
            }

            Section("Where it is") {
                if let storage = model.storage {
                    LabeledContent("Encrypted files") {
                        Text(verbatim: storage.name)
                    }
                    if let connection = model.storageConnection {
                        LabeledContent("On") {
                            Text(verbatim: connection.name)
                        }
                    }
                }
                if let cipher = status.cipher {
                    LabeledContent("Cipher") { Text(cipher.title) }
                }
                LabeledContent("Format") {
                    Text("Cryptomator, format 8")
                }
                if let uuid = status.vaultUuid {
                    LabeledContent("Identifier") {
                        Text(verbatim: uuid)
                            .font(.footnote.monospaced())
                            .textSelection(.enabled)
                    }
                }
            }

            Section {
                ForEach(model.notices, id: \.code) { notice in
                    VaultNoticeCard(notice: notice)
                }
                HandbookLink(.vaults)
            } header: {
                Text("What to know")
            } footer: {
                Text(
                    "The last three are properties of the vault format itself, the same in every app that reads it."
                )
            }

            Section {
                RemoveFromFerryButton(subject: .vault(status.vault.id)) { dismiss() }
            } footer: {
                Text(
                    "Removing a vault only takes it out of Ferry. Its encrypted files stay exactly where they are, and it can be added again."
                )
            }
        }
        .disabled(model.isWorking)
        .alert("Keep the Password", isPresented: $asksPassword) {
            SecureField("Password", text: $passwordToKeep)
                .accessibilityIdentifier("vault.detail.keep.password")
            Button("Keep") {
                let typed = passwordToKeep
                passwordToKeep = ""
                Task { await model.keepPassword(typed) }
            }
            Button("Cancel", role: .cancel) { passwordToKeep = "" }
        } message: {
            Text("Type this vault's password once more. Ferry checks it, then keeps it in the Keychain.")
        }
    }

    private func stateLine(_ status: VaultStatus) -> LocalizedStringResource {
        if !status.unlocked {
            return status.vault.keepPassword
                ? "Locked. The password is kept in the Keychain."
                : "Locked. Only the password opens it."
        }
        if status.lockAfterSecs == 0 {
            return "Stays unlocked until you lock it or App Lock applies."
        }
        return "Locks after \(VaultWords.lockAfter(status.lockAfterSecs)) without use."
    }
}

#if DEBUG
    #Preview("Locked") {
        SetupPreview { session in
            NavigationStack { VaultDetailView(session: session, vaultId: 1) }
        }
    }
#endif

#if DEBUG
    #Preview("Unlocked") {
        SetupPreview { session in
            NavigationStack { VaultDetailView(session: session, vaultId: 2) }
        }
    }
#endif

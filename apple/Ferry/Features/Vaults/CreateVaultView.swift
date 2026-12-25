import FerryCore
import SwiftUI

/// New Vault (SPEC §16.2, "Vault sheets"; §10.7).
///
/// One form, in the order it is filled: a name, where the encrypted files
/// go, a password typed twice with guidance, and the notice that Ferry's
/// vault code is unaudited, shown plainly with the advice to keep a second
/// copy (SPEC §10.6). Nothing here is playful (SPEC §22.6).
struct CreateVaultView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(\.dismiss) private var dismiss
    @State private var model: CreateVaultModel
    @FocusState private var focus: Field?

    private enum Field: Hashable {
        case name
    }

    init(session: SetupSession, locationId: Int64? = nil) {
        _model = State(initialValue: CreateVaultModel(session: session, locationId: locationId))
    }

    var body: some View {
        NavigationStack {
            Group {
                if case .done(let status) = model.stage {
                    CreatedVaultView(status: status, storage: model.location?.name) { open in
                        if open { setup.openRequest = status.vault.locationId }
                        dismiss()
                    }
                } else {
                    form
                }
            }
            .navigationTitle("New Vault")
            .navigationBarTitleDisplayMode(.inline)
        }
        .interactiveDismissDisabled(model.stage == .creating || !model.password.isEmpty)
        .task { await model.prepare() }
    }

    private var form: some View {
        @Bindable var model = model
        return Form {
            Section {
                TextField("Name", text: $model.name)
                    .focused($focus, equals: .name)
                    .submitLabel(.next)
                    .accessibilityIdentifier("vault.create.name")
            } footer: {
                Text("A vault is an encrypted folder. Cryptomator on a Mac or PC can open it too.")
            }

            Section("Where its files go") {
                Picker("Location", selection: $model.locationId) {
                    ForEach(model.locations, id: \.id) { location in
                        Text(verbatim: location.name).tag(Optional(location.id))
                    }
                }
                .accessibilityIdentifier("vault.create.location")
                Picker("Folder", selection: $model.placement) {
                    Text("A new folder").tag(CreateVaultModel.Placement.newFolder)
                    Text("The top of the location").tag(CreateVaultModel.Placement.top)
                }
                if let location = model.location {
                    LabeledContent("Will be made in") {
                        Text(verbatim: destination(in: location))
                            .multilineTextAlignment(.trailing)
                    }
                    .font(.subheadline)
                    .accessibilityIdentifier("vault.create.destination")
                }
            }

            Section {
                SecretField(title: "Password", text: $model.password, isNew: true, identifier: "vault.create.password")
                SecretField(
                    title: "Password, again", text: $model.confirmation, isNew: true,
                    identifier: "vault.create.confirm")
                PasswordStrengthMeter(strength: model.strength)
                if model.mismatch {
                    Label("The two passwords are different.", systemImage: "xmark.circle")
                        .font(.subheadline)
                        .foregroundStyle(.red)
                        .accessibilityIdentifier("vault.create.mismatch")
                }
            } header: {
                Text("Password")
            } footer: {
                Text(
                    "There is no recovery key and no way to reset this password. If it is forgotten, nobody can open the vault: not you, not Ferry, not Cryptomator."
                )
            }

            Section {
                if let caution = model.caution {
                    VaultNoticeCard(notice: caution)
                }
                Toggle(isOn: $model.acknowledged) {
                    Text("I will keep a second copy of what I put in this vault")
                }
                .accessibilityIdentifier("vault.create.acknowledge")
                HandbookLink(.vaults)
            } header: {
                Text("Before you rely on it")
            }

            Section {
                if model.biometry.hasBiometrics {
                    Toggle(isOn: $model.keepPassword) {
                        Text("Unlock with \(Text(model.biometry.name))")
                        Text("Keeps the password in this device's Keychain, behind \(Text(model.biometry.name)).")
                    }
                    .accessibilityIdentifier("vault.create.keep")
                }
                Picker("Lock after", selection: $model.lockAfterSecs) {
                    Text("The setting (\(VaultWords.lockAfter(UInt32(setup.settings.value(.vaultLockAfterSecs)))))")
                        .tag(UInt32?.none)
                    ForEach(VaultWords.lockAfterChoices, id: \.self) { seconds in
                        Text(verbatim: VaultWords.lockAfter(seconds)).tag(Optional(seconds))
                    }
                }
                Picker("Cipher", selection: $model.cipher) {
                    Text(VaultCipher.aesGcm.title).tag(VaultCipher.aesGcm)
                    Text(VaultCipher.aesCtrHmac.title).tag(VaultCipher.aesCtrHmac)
                }
                .accessibilityIdentifier("vault.create.cipher")
            } header: {
                Text("Options")
            } footer: {
                Text(model.cipher.blurb)
            }

            if let problem = model.problem {
                Section {
                    ProblemRow(problem: problem)
                        .accessibilityIdentifier("vault.create.problem")
                }
            }

            Section {
                Button {
                    focus = nil
                    Task { await model.create() }
                } label: {
                    HStack {
                        Spacer()
                        if model.stage == .creating {
                            ProgressView().padding(.trailing, 6)
                            Text("Creating the vault…")
                        } else {
                            Text("Create Vault").fontWeight(.semibold)
                        }
                        Spacer()
                    }
                }
                .disabled(!model.canCreate)
                .accessibilityIdentifier("vault.create.confirm-button")
            } footer: {
                if let missing = model.missing, model.stage == .editing {
                    Text(missing)
                        .accessibilityIdentifier("vault.create.missing")
                }
            }
        }
        .disabled(model.stage == .creating)
        // The form is longer than a phone with its keyboard up: reading
        // on puts the keyboard away, and Create Vault is not left under it.
        .scrollDismissesKeyboard(.immediately)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { dismiss() }
                    .disabled(model.stage == .creating)
                    .accessibilityIdentifier("vault.create.cancel")
            }
        }
        .onAppear { if model.name.isEmpty { focus = .name } }
    }

    private func destination(in location: LocationRecord) -> String {
        switch model.placement {
        case .top:
            location.name
        case .newFolder:
            model.folderName.isEmpty ? location.name : "\(location.name) › \(model.folderName)"
        }
    }
}

/// What New Vault shows once the vault exists: that it is there, unlocked,
/// and what to remember.
struct CreatedVaultView: View {
    let status: VaultStatus
    let storage: String?
    /// Called with `true` for Open, `false` for Done.
    let finish: (Bool) -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                Image(systemName: "lock.open.fill")
                    .font(.largeTitle)
                    .foregroundStyle(.tint)
                    .padding(.top, 32)
                    .accessibilityHidden(true)
                Text("\(status.vault.name) is ready")
                    .font(.title2.bold())
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("vault.created.title")
                Text(
                    "It is unlocked now. It locks by itself after \(VaultWords.lockAfter(status.lockAfterSecs)) without use, and whenever you lock it."
                )
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
                VStack(alignment: .leading, spacing: 12) {
                    reminder("key", "Only the password opens it. Write it down somewhere safe: it cannot be reset.")
                    reminder(
                        "doc.on.doc",
                        "Keep a second copy of what you put in it, until Ferry's vault code has been audited.")
                    if let storage {
                        reminder(
                            "externaldrive", "Its encrypted files are in \(storage). Cryptomator can open them there.")
                    }
                }
                .padding()
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 14, style: .continuous))

                VStack(spacing: 10) {
                    Button {
                        finish(true)
                    } label: {
                        Text("Open Vault").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("vault.created.open")
                    Button {
                        finish(false)
                    } label: {
                        Text("Done").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .accessibilityIdentifier("vault.created.done")
                }
                .controlSize(.large)
                .padding(.top, 8)
            }
            .padding(.horizontal, 24)
            .frame(maxWidth: 520)
            .frame(maxWidth: .infinity)
        }
        .navigationBarBackButtonHidden()
    }

    private func reminder(_ symbol: String, _ text: LocalizedStringResource) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol)
                .foregroundStyle(.secondary)
                .frame(width: 24)
                .accessibilityHidden(true)
            Text(text)
                .font(.subheadline)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

#if DEBUG
    #Preview("New Vault") {
        SetupPreview { session in CreateVaultView(session: session) }
    }
#endif

#if DEBUG
    #Preview("Created") {
        NavigationStack {
            CreatedVaultView(
                status: PreviewData.vault(id: 9, name: "Papers", storage: 1, inside: 10, unlocked: true),
                storage: "On My iPhone", finish: { _ in })
        }
    }
#endif

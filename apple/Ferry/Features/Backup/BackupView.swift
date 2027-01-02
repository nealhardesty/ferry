import FerryCore
import SwiftUI

/// Settings › Backup (SPEC §13).
struct BackupView: View {
    @Environment(SetupSession.self) private var setup
    @Environment(BrowseServices.self) private var browse: BrowseServices?
    @State private var model: BackupModel
    @State private var choosesLocation = false
    @State private var restores = false

    init(session: SetupSession) { _model = State(initialValue: BackupModel(session: session)) }

    var body: some View {
        Form {
            if !setup.restoreTasks.isEmpty {
                Section {
                    NavigationLink(value: SettingsRoute.restoreLeft) {
                        LabeledContent {
                            Text(verbatim: "\(setup.restoreTasks.count)")
                        } label: {
                            Label("Left to Do After Restoring", systemImage: "checklist")
                        }
                    }
                    .accessibilityIdentifier("backup.left")
                }
            }
            whereSection
            whatSection
            nowSection
            lacksSection
            Section {
                Button {
                    restores = true
                } label: {
                    Label("Restore from a Backup…", systemImage: "arrow.counterclockwise")
                }
                .accessibilityIdentifier("backup.restore")
            } footer: {
                Text("Shows what the file holds first. Nothing that is here is changed or removed.")
            }
        }
        .navigationTitle("Backup")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
        .onDisappear { model.forgetTyped() }
        .sheet(isPresented: $choosesLocation) {
            if let browse {
                DestinationPicker(
                    request: DestinationRequest(
                        locationId: 0, paths: [], move: false, incoming: true, keepsBackups: true)
                ) { place in
                    Task { await model.use(.location(id: place.locationId, path: place.path)) }
                }
                .environment(browse)
                .environment(setup)
            }
        }
        .sheet(isPresented: $restores) {
            RestoreView(session: setup).environment(setup)
        }
        .sheet(item: $model.shared) { copy in
            ActivityView(items: [copy.file]) { model.doneSharing(copy) }
                .ignoresSafeArea()
                .onDisappear { BackupMaker.discard(copy.file) }
        }
    }

    // MARK: Where

    private var whereSection: some View {
        Section {
            if let name = model.placeName {
                LabeledContent {
                    Menu("Change") {
                        choices
                        Divider()
                        Button("Stop Backing Up", role: .destructive) { model.stop() }
                            .accessibilityIdentifier("backup.stop")
                    }
                    .accessibilityIdentifier("backup.change")
                } label: {
                    Label {
                        Text(verbatim: name)
                    } icon: {
                        Image(systemName: "folder")
                    }
                }
                .accessibilityIdentifier("backup.place")
            } else if model.loaded {
                choices
            }
        } header: {
            Text("Where the Copies Go")
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                Text(
                    "A backup is one small file with how Ferry is set up. Your files are not in it. Ferry makes a new one by itself after a change, at most once a day, and keeps the last five."
                )
                if model.goesWithFerry {
                    Text("This folder goes when Ferry is deleted from this device. Another one is safer.")
                        .accessibilityIdentifier("backup.goes-with-ferry")
                } else if model.onlyWhileOpen {
                    Text("iOS lets Ferry into this folder only while Ferry is open, so copies are made then.")
                }
            }
        }
    }

    @ViewBuilder private var choices: some View {
        if model.offersICloud {
            Button {
                Task { await model.use(.iCloud) }
            } label: {
                Label("iCloud Drive", systemImage: "icloud")
            }
            .disabled(model.isWorking)
            .accessibilityIdentifier("backup.choose.icloud")
        }
        Button {
            Task { await model.pickFolder() }
        } label: {
            Label("Choose a Folder…", systemImage: "folder")
        }
        .disabled(model.isWorking)
        .accessibilityIdentifier("backup.choose.folder")
        if browse != nil {
            Button {
                choosesLocation = true
            } label: {
                Label("One of Ferry's Locations…", systemImage: "externaldrive.connected.to.line.below")
            }
            .disabled(model.isWorking)
            .accessibilityIdentifier("backup.choose.location")
        }
    }

    // MARK: What is in it

    private var whatSection: some View {
        Section {
            Toggle(
                "Include Passwords",
                isOn: Binding(get: { model.passwords }, set: { on in Task { await model.set(passwords: on) } })
            )
            .accessibilityIdentifier("backup.passwords")
            VStack(alignment: .leading, spacing: 4) {
                Toggle(
                    "Protect with a Passphrase",
                    isOn: Binding(get: { model.protect }, set: { on in Task { await model.set(protect: on) } })
                )
                .accessibilityIdentifier("backup.protect")
                if model.saysPasswordsAreOpen {
                    Text("Anyone who can open the file can use the passwords in it.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("backup.open-passwords")
                }
            }
            if model.asksForPassphrase {
                SecretField(
                    title: "Passphrase", text: $model.passphrase, isNew: true, identifier: "backup.passphrase")
                SecretField(
                    title: "Passphrase again", text: $model.again, isNew: true, identifier: "backup.passphrase.again")
                if model.typed == .different {
                    Text("The two are not the same.")
                        .font(.footnote)
                        .foregroundStyle(.red)
                        .accessibilityIdentifier("backup.passphrase.different")
                }
                if model.changesPassphrase {
                    Button("Use This Passphrase") { Task { await model.keepTyped() } }
                        .disabled(model.typed != .same)
                        .accessibilityIdentifier("backup.passphrase.keep")
                    Button("Cancel", role: .cancel) { model.forgetTyped() }
                }
            } else if model.protect, model.loaded {
                Button("Change the Passphrase…") { model.changesPassphrase = true }
                    .accessibilityIdentifier("backup.passphrase.change")
            }
        } header: {
            Text("What Is in the File")
        } footer: {
            if model.protect {
                Text(
                    model.changesPassphrase
                        ? "Copies made before keep the passphrase they were made with."
                        : "Without the passphrase nobody can open the file, you included. Keep it in your password manager."
                )
            }
        }
    }

    // MARK: Now

    private var nowSection: some View {
        Section {
            if model.place != nil {
                Button {
                    Task { await model.makeNow() }
                } label: {
                    HStack {
                        Label("Back Up Now", systemImage: "arrow.up.doc")
                        if model.isWorking {
                            Spacer()
                            ProgressView()
                        }
                    }
                }
                .disabled(!model.canMake)
                .foregroundStyle(model.canMake ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                .listItemTint(model.canMake ? nil : .gray)
                .accessibilityIdentifier("backup.now")
            }
            Button {
                Task { await model.share() }
            } label: {
                Label("Share a Copy…", systemImage: "square.and.arrow.up")
            }
            .disabled(!model.canMake)
            .foregroundStyle(model.canMake ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
            .listItemTint(model.canMake ? nil : .gray)
            .accessibilityIdentifier("backup.share")
            if let last = model.status?.lastMs {
                LabeledContent("Last backup") {
                    Text(Date(timeIntervalSince1970: Double(last) / 1000), format: .relative(presentation: .named))
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("backup.last")
            }
            if let problem = model.problem {
                ProblemRow(problem: problem).accessibilityIdentifier("backup.problem")
            } else if let failure = model.lastFailure, model.place != nil {
                // No alarm: a folder that is away comes back.
                ProblemRow(problem: Problem(failure), symbol: "clock.arrow.circlepath")
                    .accessibilityIdentifier("backup.failed")
            }
        } footer: {
            if !model.canMake, !model.isWorking, model.loaded {
                Text("Type the passphrase twice first, or turn off Protect with a Passphrase.")
                    .accessibilityIdentifier("backup.needs-passphrase")
            }
        }
    }

    private var lacksSection: some View {
        Section("Not in the File") {
            Text("Your files, and what Ferry has synced. Syncs come back switched off.")
            Text("Permission to open folders on this device. You choose those again.")
            if !model.passwords {
                Text("Passwords, keys and sign-ins. You give those again.")
            }
            ForEach(model.lacks, id: \.self) { lack in
                Text(verbatim: BackupWords.lacks(lack))
                    .accessibilityIdentifier("backup.lacks.\(lack.name)")
            }
        }
        .font(.subheadline)
        .foregroundStyle(.secondary)
    }
}

/// Words the backup screens share.
enum BackupWords {
    /// What will be asked for, and for what.
    static func lacks(_ lack: BackupLacks) -> String {
        switch lack.kind {
        case .password: String(localized: "The password of \(lack.name)")
        case .sshKey: String(localized: "The key of \(lack.name)")
        case .signIn: String(localized: "The sign-in of \(lack.name)")
        case .vaultPassword: String(localized: "The password of the vault \(lack.name)")
        case .sharePassword: String(localized: "The password of the web share \(lack.name)")
        case .token: String(localized: "The token of the repository \(lack.name)")
        }
    }
}

#if DEBUG
    #Preview {
        SetupPreview { session in NavigationStack { BackupView(session: session) } }
    }
#endif

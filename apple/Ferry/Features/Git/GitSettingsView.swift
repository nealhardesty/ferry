import FerryCore
import SwiftUI

/// Settings › Git and GitHub (SPEC §11.1, §11.4): the account, who commits
/// are made as, and what the Sync button writes.
struct GitSettingsView: View {
    @Environment(GitSession.self) private var git
    @Environment(SetupSession.self) private var setup
    @State private var signsIn = false
    /// GitHub's page where the permission is taken back.
    @State private var access: URL?
    @State private var asksToSignOut = false
    @State private var problem: Problem?
    @State private var name = ""
    @State private var email = ""
    @State private var message = ""
    @FocusState private var focus: Bool

    var body: some View {
        Form {
            Section("GitHub") {
                if let account = git.account {
                    LabeledContent("Signed in as") { Text(verbatim: account.login) }
                        .accessibilityIdentifier("settings.github.account")
                    if account.expired {
                        Button("Sign In Again…") { signsIn = true }
                    }
                    if let page = access {
                        Link(destination: page) {
                            Label("Ferry’s Access on GitHub", systemImage: "arrow.up.right.square")
                        }
                    }
                    Button("Sign Out", role: .destructive) { asksToSignOut = true }
                        .accessibilityIdentifier("settings.github.sign-out")
                        .confirmationDialog(
                            "Sign out of GitHub?", isPresented: $asksToSignOut, titleVisibility: .visible
                        ) {
                            Button("Sign Out", role: .destructive) { Task { await signOut() } }
                                .accessibilityIdentifier("settings.github.sign-out.confirm")
                            Button("Cancel", role: .cancel) {}
                        } message: {
                            Text("Your repositories stay on this device. They cannot sync until you sign in again.")
                        }
                } else {
                    Button("Sign In to GitHub…") { signsIn = true }
                        .accessibilityIdentifier("settings.github.sign-in")
                }
            }
            Section {
                TextField("Name", text: $name, prompt: git.account?.name.map { Text(verbatim: $0) })
                    .textContentType(.name)
                    .focused($focus)
                    .accessibilityIdentifier("settings.git.name")
                TextField("Email", text: $email, prompt: git.account?.commitEmail.map { Text(verbatim: $0) })
                    .textContentType(.emailAddress)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .focused($focus)
                    .accessibilityIdentifier("settings.git.email")
            } header: {
                Text("Your commits")
            } footer: {
                Text(
                    "Your commits are made with this name and email. Left empty, Ferry uses your GitHub account’s name and its private address."
                )
            }
            Section {
                TextField("Message", text: $message, axis: .vertical)
                    .focused($focus)
                    .accessibilityIdentifier("settings.git.message")
            } header: {
                Text("Sync’s commit message")
            } footer: {
                Text("\(Text(verbatim: "{device}, {count}, {date}, {branch}")) are filled in.")
            }
            Section { HandbookLink(.git) }
        }
        .navigationTitle("Git and GitHub")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $signsIn) { GitHubSignInView() }
        .problemAlert($problem)
        .task {
            await git.readAccount()
            access = (try? await git.core.gitHubSignInInfo())?.revokePage
        }
        .onAppear(perform: read)
        .onChange(of: setup.settings.loaded) { _, _ in read() }
        .onChange(of: focus) { _, focused in if !focused { save() } }
        .onSubmit(save)
        .onDisappear(perform: save)
        .accessibilityIdentifier("settings.git.screen")
    }

    private func read() {
        name = setup.settings.value(.gitAuthorName) ?? ""
        email = setup.settings.value(.gitAuthorEmail) ?? ""
        message = setup.settings.value(.gitCommitMessage)
    }

    private func save() {
        guard setup.settings.loaded else { return }
        let settings = setup.settings
        let (name, email) = (name.nilWhenBlank, email.nilWhenBlank)
        let message = message.nilWhenBlank ?? SettingKey<String>.gitCommitMessage.fallback
        self.message = message
        Task {
            if name != settings.value(.gitAuthorName) { await settings.set(.gitAuthorName, to: name) }
            if email != settings.value(.gitAuthorEmail) { await settings.set(.gitAuthorEmail, to: email) }
            if message != settings.value(.gitCommitMessage) { await settings.set(.gitCommitMessage, to: message) }
        }
    }

    private func signOut() async {
        do {
            try await git.core.gitHubSignOut()
            git.signedIn(nil)
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}

extension String {
    /// Without the spaces around it; `nil` when nothing is left.
    var nilWhenBlank: String? {
        let text = trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? nil : text
    }
}

/// One repository's own settings.
struct RepositorySettingsView: View {
    @Environment(GitSession.self) private var git
    @Environment(SetupSession.self) private var setup: SetupSession?
    let repositoryId: Int64
    @State private var name = ""
    @State private var email = ""
    @State private var usual = GitIdentity()
    @State private var asksToRemove = false
    @FocusState private var focus: Bool

    /// The choices of when to sync, without the ones with numbers in them.
    private enum When: Hashable, CaseIterable {
        case changes, quarter, hour, day

        var setting: GitAutoSync {
            switch self {
            case .changes: .afterChanges
            case .quarter: .every(minutes: 15)
            case .hour: .every(minutes: 60)
            case .day: .daily(hour: 8, minute: 0)
            }
        }

        init(_ setting: GitAutoSync) {
            switch setting {
            case .off, .onChange: self = .changes
            case .every(let minutes): self = minutes < 60 ? .quarter : .hour
            case .daily: self = .day
            }
        }

        var title: LocalizedStringResource {
            switch self {
            case .changes: "After Changes"
            case .quarter: "Every 15 Minutes"
            case .hour: "Every Hour"
            case .day: "Every Day"
            }
        }
    }

    var body: some View {
        if let repository = git.repository(repositoryId) {
            Form {
                autoSync(repository)
                Section {
                    TextField("Name", text: $name, prompt: usual.name.map { Text(verbatim: $0) })
                        .focused($focus)
                        .accessibilityIdentifier("git.settings.name")
                    TextField("Email", text: $email, prompt: usual.email.map { Text(verbatim: $0) })
                        .keyboardType(.emailAddress)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focus)
                        .accessibilityIdentifier("git.settings.email")
                } header: {
                    Text("Your commits here")
                } footer: {
                    Text("Left empty, they are as in Settings › Git and GitHub.")
                }
                Section {
                    LabeledContent("Address") {
                        Text(verbatim: repository.remote).textSelection(.enabled)
                    }
                    RepositorySignInButton(repository: repository)
                }
                Section {
                    Button("Remove from Ferry…", role: .destructive) { asksToRemove = true }
                        .accessibilityIdentifier("git.remove")
                        .confirmationDialog(
                            "Remove “\(repository.name)” from Ferry?", isPresented: $asksToRemove,
                            titleVisibility: .visible
                        ) {
                            Button("Remove", role: .destructive) {
                                Task {
                                    await git.attempt("Could not remove the repository", on: repositoryId) {
                                        try await git.core.removeGitRepository(id: repositoryId)
                                    }
                                }
                            }
                            .accessibilityIdentifier("git.remove.confirm")
                            Button("Cancel", role: .cancel) {}
                        } message: {
                            Text("No file is touched, on this device or on the server.")
                        }
                }
            }
            .navigationTitle("Repository Settings")
            .navigationBarTitleDisplayMode(.inline)
            .task {
                name = repository.authorName ?? ""
                email = repository.authorEmail ?? ""
                usual = (try? await git.core.gitIdentity(id: repositoryId)) ?? GitIdentity()
            }
            .onChange(of: focus) { _, focused in if !focused { saveIdentity(repository) } }
            .onDisappear { saveIdentity(repository) }
        }
    }

    private func autoSync(_ repository: GitRepository) -> some View {
        Section {
            Toggle(
                "Sync Automatically",
                isOn: Binding(
                    get: { repository.autoSync != .off },
                    set: { on in change(repository) { $0.autoSync = on ? .afterChanges : .off } })
            )
            .accessibilityIdentifier("git.settings.auto-sync")
            if repository.autoSync != .off {
                Picker(
                    "When",
                    selection: Binding(
                        get: { When(repository.autoSync) },
                        set: { when in change(repository) { $0.autoSync = when.setting } })
                ) {
                    ForEach(When.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .accessibilityIdentifier("git.settings.when")
                NotificationPermissionRow()
            }
        } footer: {
            Text(
                "Does what the Sync button does: commits what changed, and pulls and pushes. If both have changed the same files it pushes nothing and tells you."
            )
        }
    }

    private func change(_ repository: GitRepository, _ body: (inout GitRepositorySettings) -> Void) {
        var settings = repository.settings
        body(&settings)
        guard settings != repository.settings else { return }
        Task {
            await git.attempt("Could not change the setting", on: repository.id) {
                try await git.core.gitUpdate(id: repository.id, settings)
            }
        }
    }

    private func saveIdentity(_ repository: GitRepository) {
        change(git.repository(repository.id) ?? repository) {
            $0.authorName = name.nilWhenBlank
            $0.authorEmail = email.nilWhenBlank
        }
    }
}

#if DEBUG
    #Preview("Repository settings") {
        GitPreview { RepositorySettingsView(repositoryId: 1) }
    }
#endif

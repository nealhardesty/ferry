import FerryCore
import SwiftUI

/// One repository (SPEC §16.2): its branch, Sync, what needs attention, and
/// the ways to its changes, history, branches and pull requests.
struct RepositoryView: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(GitSession.self) private var git
    let repositoryId: Int64

    var body: some View {
        if let repository = git.repository(repositoryId) {
            form(repository)
                .navigationTitle(Text(verbatim: repository.name))
                .navigationBarTitleDisplayMode(.inline)
                .task { await git.refresh(repositoryId) }
                .refreshable { await git.refresh(repositoryId) }
                .accessibilityIdentifier("git.repository")
        } else {
            ContentUnavailableView("This repository is no longer in Ferry", systemImage: "questionmark.folder")
        }
    }

    private func form(_ repository: GitRepository) -> some View {
        Form {
            Section {
                GitSyncButton(repository: repository, wide: true)
                    .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
                    .listRowSeparator(.hidden)
                // What needs attention is said below, once.
                if !repository.needsAttention || git.notices[repository.id] != nil {
                    Label {
                        Text(verbatim: git.notices[repository.id] ?? GitWords.standing(repository))
                    } icon: {
                        Image(systemName: "info.circle")
                    }
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("git.standing")
                }
            } footer: {
                if let last = FileFormat.date(repository.lastSyncMs) {
                    Text("Last synced \(last.formatted(.relative(presentation: .named)))")
                }
            }

            if !repository.givenBack.isEmpty { GivenBackSection(repository: repository) }

            attention(repository)

            Section {
                NavigationLink(value: GitRoute.changes) {
                    row("Changes", "plusminus", count: repository.changed)
                }
                .accessibilityIdentifier("git.changes")
                NavigationLink(value: GitRoute.history) {
                    row("History", "clock.arrow.circlepath")
                }
                .accessibilityIdentifier("git.history")
                NavigationLink(value: GitRoute.branches) {
                    row("Branches", "arrow.triangle.branch", detail: repository.branch)
                }
                .accessibilityIdentifier("git.branches")
                if repository.isOnGitHub {
                    NavigationLink(value: GitRoute.pullRequests) {
                        row("Pull Requests", "arrow.triangle.pull")
                    }
                    .accessibilityIdentifier("git.requests")
                }
            }

            Section {
                NavigationLink(value: GitRoute.settings) {
                    row("Repository Settings", "gearshape")
                }
                .accessibilityIdentifier("git.settings")
                if let address = repository.webAddress {
                    Link(destination: address) {
                        Label("Open in GitHub", systemImage: "arrow.up.right.square")
                    }
                    .accessibilityIdentifier("git.open-in-github")
                }
                HandbookLink(.git)
            }
        }
    }

    @ViewBuilder private func attention(_ repository: GitRepository) -> some View {
        if let unusual = repository.unusual {
            Section {
                ProblemRow(problem: Problem(GitWords.unusual(unusual), advice: GitWords.advice(unusual)))
                    .accessibilityIdentifier("git.unusual")
                if unusual == .detached {
                    NavigationLink("Choose a Branch", value: GitRoute.branches)
                }
            }
        } else {
            switch repository.attention {
            case .conflict(let conflict):
                Section {
                    ProblemRow(problem: Problem(ConflictExitView.headline(conflict), advice: ConflictExitView.advice))
                    NavigationLink("See What to Do", value: GitRoute.conflict)
                        .accessibilityIdentifier("git.attention.conflict")
                }
            case .signIn:
                Section {
                    ProblemRow(
                        problem: Problem(
                            "The sign-in was not accepted.",
                            advice: "Sign in again, and sync. Your commits are safe on this device."))
                    RepositorySignInButton(repository: repository)
                }
            case .failed(let code):
                // A reason with words of its own says them: "Sync again" is no
                // help when the server was emptied.
                let error = FerryError.Internal(
                    detail: ErrorDetail(code: code, retryable: true, path: nil, message: nil))
                Section {
                    ProblemRow(
                        problem: Problem(
                            error.gitWords?.headline ?? "The last sync did not finish.",
                            advice: error.gitWords?.advice ?? "Nothing was lost. Sync again.",
                            error: error))
                }
            case nil:
                EmptyView()
            }
        }
    }

    private func row(
        _ title: LocalizedStringResource, _ symbol: String, count: Int = 0, detail: String = ""
    ) -> some View {
        LabeledContent {
            if count > 0 {
                Text(verbatim: "\(count)")
            } else if !detail.isEmpty {
                Text(verbatim: detail).lineLimit(1).truncationMode(.middle)
            }
        } label: {
            if typeSize.isAccessibilitySize {
                Text(title)
            } else {
                Label {
                    Text(title)
                } icon: {
                    Image(systemName: symbol)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// Files another app saved while Ferry was changing the folder, all kept
/// (SPEC §11.2). A quiet message: it stays until OK, over a relaunch too.
struct GivenBackSection: View {
    @Environment(GitSession.self) private var git
    let repository: GitRepository
    @State private var showsFiles = false

    private var files: [GitGivenBack] { repository.givenBack }

    var body: some View {
        Section {
            Label {
                Text(verbatim: GitWords.givenBack(files).joined(separator: " "))
            } icon: {
                Image(systemName: "checkmark.shield")
                    .foregroundStyle(.tint)
                    .accessibilityHidden(true)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("git.given-back")
            if files.count > 1 {
                Button(showsFiles ? "Hide Files" : "Show Files") { withAnimation { showsFiles.toggle() } }
                    .accessibilityIdentifier("git.given-back.files")
                if showsFiles {
                    ForEach(files, id: \.self) { file in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: file.isNameless ? file.nowAt : file.path)
                            if file.isBeside {
                                Text("Now “\(FileNames.name(of: file.nowAt))”")
                                    .font(.subheadline)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("git.given-back.file.\(file.isNameless ? file.nowAt : file.path)")
                    }
                }
            }
            NavigationLink("See Changes", value: GitRoute.changes)
                .accessibilityIdentifier("git.given-back.changes")
            Button("OK") {
                let shown = files
                Task { await git.dismissGivenBack(shown, of: repository.id) }
            }
            .accessibilityIdentifier("git.given-back.ok")
        }
    }
}

/// Signing in again for one repository: GitHub's sheet for a repository
/// there, a user name and token for any other.
struct RepositorySignInButton: View {
    @Environment(GitSession.self) private var git
    let repository: GitRepository
    @State private var asks = false

    var body: some View {
        Button("Sign In…") { asks = true }
            .accessibilityIdentifier("git.sign-in")
            .sheet(isPresented: $asks) {
                if repository.isOnGitHub {
                    GitHubSignInView { _ in
                        Task {
                            await git.attempt("Could not use the sign-in", on: repository.id) {
                                try await git.core.gitSetCredentials(id: repository.id, .gitHub)
                            }
                        }
                    }
                } else {
                    RepositoryTokenView(repository: repository)
                }
            }
    }
}

/// A repository's user name and token, asked again.
private struct RepositoryTokenView: View {
    @Environment(GitSession.self) private var git
    @Environment(\.dismiss) private var dismiss
    let repository: GitRepository
    @State private var user = ""
    @State private var token = ""
    @State private var problem: Problem?
    @State private var working = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("User name", text: $user)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("git.token.user")
                    SecretField(title: "Token", text: $token, isToken: true, identifier: "git.token.token")
                } footer: {
                    Text("For \(repository.remote)")
                }
                if let problem { ProblemRow(problem: problem) }
            }
            .interactiveDismissDisabled(!(user + token).isEmpty)
            .navigationTitle("Sign In")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Sign In") { Task { await save() } }
                        .disabled(token.isEmpty || working)
                        .accessibilityIdentifier("git.token.save")
                }
            }
        }
    }

    private func save() async {
        working = true
        defer { working = false }
        do {
            try await git.core.gitSetCredentials(
                id: repository.id,
                .token(
                    user: user.trimmingCharacters(in: .whitespacesAndNewlines),
                    token: token.trimmingCharacters(in: .whitespacesAndNewlines)))
            await git.refresh(repository.id)
            // Emptied before the form goes, or the system offers to save it.
            token = ""
            dismiss()
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}

#if DEBUG
    /// Everything a git screen needs from the environment, over the
    /// stand-in core's sample repositories.
    struct GitPreview<Content: View>: View {
        @State private var git: GitSession
        private let content: Content

        init(@ViewBuilder content: () -> Content) {
            _git = State(
                initialValue: GitSession(core: PreviewCore(setup: PreviewSetup(scenario: .git, delay: .zero))))
            self.content = content()
        }

        var body: some View {
            NavigationStack { content }
                .environment(git)
                .task { await git.start() }
        }
    }

    #Preview("Repository") {
        GitPreview { RepositoryView(repositoryId: 1) }
    }

    #Preview("Left unfinished") {
        GitPreview { RepositoryView(repositoryId: 3) }
    }
#endif

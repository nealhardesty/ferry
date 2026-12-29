import FerryCore
import SwiftUI

/// A repository's pull requests on GitHub (SPEC §11.4): to read, and to open
/// a new one. Reviewing and merging are one tap away, on GitHub.
struct PullRequestsView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    @State private var open = true
    @State private var requests: [GitPullRequest]?
    @State private var error: FerryError?

    var body: some View {
        List {
            Section {
                Picker("Show", selection: $open) {
                    Text("Open").tag(true)
                    Text("Closed").tag(false)
                }
                .pickerStyle(.segmented)
                .accessibilityIdentifier("git.requests.filter")
            }
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets())
            if let requests {
                if requests.isEmpty {
                    ContentUnavailableView {
                        Label("No Pull Requests", systemImage: "arrow.triangle.pull")
                    } description: {
                        Text(open ? "None are open." : "None have been closed.")
                    }
                    .listRowBackground(Color.clear)
                }
                ForEach(requests) { request in
                    NavigationLink(value: GitRoute.pullRequest(request.number)) { PullRequestRow(request: request) }
                        .accessibilityIdentifier("git.request.\(request.number)")
                }
            } else if let error {
                ProblemRow(problem: Problem(error))
                if error.kind() == .auth, let repository = git.repository(repositoryId) {
                    RepositorySignInButton(repository: repository)
                } else {
                    Button("Try Again") { Task { await load() } }
                }
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .navigationTitle("Pull Requests")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink(value: GitRoute.newPullRequest) {
                    Label("New Pull Request", systemImage: "plus")
                }
                .accessibilityIdentifier("git.request.new")
            }
        }
        .task(id: open) { await load() }
        .refreshable { await load() }
        .accessibilityIdentifier("git.requests.list")
    }

    private func load() async {
        let asked = open
        do {
            let found = try await git.core.gitHubPullRequests(id: repositoryId, open: asked)
            guard asked == open else { return }
            requests = found
            error = nil
        } catch {
            guard asked == open, !(error is CancellationError) else { return }
            requests = nil
            self.error = FerryError.from(error)
        }
    }
}

private struct PullRequestRow: View {
    let request: GitPullRequest

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: request.title).fixedSize(horizontal: false, vertical: true)
            Text(verbatim: "#\(request.number) · \(request.author) · \(FileFormat.day(request.updatedMs))")
                .font(.footnote)
                .foregroundStyle(.secondary)
            if request.state != .open { PullRequestStateLabel(state: request.state) }
        }
        .accessibilityElement(children: .combine)
    }
}

private struct PullRequestStateLabel: View {
    let state: GitPullRequest.State

    var body: some View {
        Label {
            Text(title)
        } icon: {
            Image(systemName: symbol)
        }
        .font(.footnote.weight(.medium))
        .foregroundStyle(.secondary)
    }

    private var title: LocalizedStringResource {
        switch state {
        case .open: "Open"
        case .draft: "Draft"
        case .merged: "Merged"
        case .closed: "Closed"
        }
    }

    private var symbol: String {
        switch state {
        case .open: "arrow.triangle.pull"
        case .draft: "circle.dashed"
        case .merged: "arrow.triangle.merge"
        case .closed: "xmark.circle"
        }
    }
}

/// One pull request, to read.
struct PullRequestView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    let number: Int64
    @State private var detail: GitPullRequestDetail?
    @State private var error: FerryError?

    var body: some View {
        Group {
            if let detail {
                list(detail)
            } else if let error {
                ErrorState(title: "Could not read the pull request", error: error) { Task { await load() } }
            } else {
                LoadingState()
            }
        }
        .navigationTitle(Text(verbatim: "#\(number)"))
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
    }

    private func list(_ detail: GitPullRequestDetail) -> some View {
        let request = detail.request
        return List {
            Section {
                Text(verbatim: request.title)
                    .font(.headline)
                    .fixedSize(horizontal: false, vertical: true)
                PullRequestStateLabel(state: request.state)
                Text("\(request.author) wants \(request.head) in \(request.base)")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                if !detail.body.isEmpty { MarkdownText(source: detail.body) }
                if let address = request.webAddress {
                    Link(destination: address) {
                        Label("Open in GitHub", systemImage: "arrow.up.right.square")
                    }
                    .accessibilityIdentifier("git.request.open-in-github")
                }
            } footer: {
                if request.state == .open || request.state == .draft { Text("Review and merge it on GitHub.") }
            }
            if !detail.checks.isEmpty || detail.checksUnavailable {
                Section("Checks") {
                    ForEach(detail.checks) { CheckRow(check: $0) }
                    if detail.checksUnavailable {
                        Text("This sign-in may not read checks.").foregroundStyle(.secondary)
                    }
                }
            }
            if !detail.files.isEmpty {
                Section("Files") {
                    ForEach(detail.files) { file in
                        NavigationLink(value: GitRoute.diff(file, .pullRequest(number))) { FileChangeRow(change: file) }
                    }
                }
            }
            if !detail.comments.isEmpty {
                Section("Comments") {
                    ForEach(detail.comments) { comment in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(verbatim: "\(comment.author) · \(FileFormat.day(comment.timeMs))")
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(.secondary)
                            if let path = comment.path {
                                Text(verbatim: path).font(.footnote.monospaced()).foregroundStyle(.secondary)
                            }
                            MarkdownText(source: comment.body)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            if detail.truncated {
                Text("There is more to read on GitHub.").foregroundStyle(.secondary)
            }
        }
        .refreshable { await load() }
        .accessibilityIdentifier("git.request.detail")
    }

    private func load() async {
        do {
            detail = try await git.core.gitHubPullRequest(id: repositoryId, number: number)
            error = nil
        } catch {
            if detail == nil { self.error = FerryError.from(error) }
        }
    }
}

private struct CheckRow: View {
    let check: GitPullRequestDetail.Check

    var body: some View {
        LabeledContent {
            Text(title)
        } label: {
            Label {
                Text(verbatim: check.name)
            } icon: {
                Image(systemName: symbol)
                    .foregroundStyle(check.state == .failed ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var title: LocalizedStringResource {
        switch check.state {
        case .passed: "Passed"
        case .failed: "Failed"
        case .running: "Running"
        case .skipped: "Skipped"
        }
    }

    private var symbol: String {
        switch check.state {
        case .passed: "checkmark.circle"
        case .failed: "exclamationmark.triangle"
        case .running: "clock"
        case .skipped: "minus.circle"
        }
    }
}

/// Text somebody wrote on GitHub, with its emphasis, code and links, each
/// line on its own. Pictures and tables are read on GitHub.
private struct MarkdownText: View {
    let source: String

    var body: some View {
        Text(attributed)
            .font(.subheadline)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var attributed: AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace, failurePolicy: .returnPartiallyParsedIfPossible)
        return (try? AttributedString(markdown: source, options: options)) ?? AttributedString(source)
    }
}

/// A new pull request from the current branch, filled in by the core.
struct NewPullRequestView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    @State private var draft: GitPullRequestDraft?
    /// The form as the core filled it in.
    @State private var untouched: GitPullRequestDraft?
    @State private var bases: [String] = []
    @State private var problem: Problem?
    @State private var working = false

    private var canOpen: Bool {
        guard let draft else { return false }
        return !working && draft.head != draft.base
            && !draft.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        Form {
            if let draft {
                fields(draft)
            } else if problem == nil {
                ProgressView().frame(maxWidth: .infinity)
            }
            if let problem { ProblemRow(problem: problem).accessibilityIdentifier("git.request.problem") }
        }
        .navigationTitle("New Pull Request")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button("Open") { Task { await send() } }
                    .disabled(!canOpen)
                    .accessibilityIdentifier("git.request.create")
            }
        }
        .interactiveDismissDisabled(draft != untouched)
        .task { await prepare() }
    }

    @ViewBuilder private func fields(_ draft: GitPullRequestDraft) -> some View {
        Section {
            LabeledContent("From") { Text(verbatim: draft.head) }
            Picker("Into", selection: Binding(get: { draft.base }, set: { self.draft?.base = $0 })) {
                ForEach(bases, id: \.self) { Text(verbatim: $0).tag($0) }
            }
            .accessibilityIdentifier("git.request.base")
        } footer: {
            if draft.head == draft.base {
                Text("A pull request needs a branch of its own. Make one in Branches, commit there, and sync.")
            }
        }
        Section {
            TextField(
                "Title", text: Binding(get: { draft.title }, set: { self.draft?.title = $0 }), axis: .vertical
            )
            .accessibilityIdentifier("git.request.title")
            TextField(
                "Description", text: Binding(get: { draft.body }, set: { self.draft?.body = $0 }), axis: .vertical
            )
            .lineLimit(4...12)
            .accessibilityIdentifier("git.request.body")
            Toggle("Draft", isOn: Binding(get: { draft.isDraft }, set: { self.draft?.isDraft = $0 }))
        }
    }

    private func prepare() async {
        guard draft == nil else { return }
        do {
            let made = try await git.core.gitHubPullRequestDraft(id: repositoryId)
            let names = ((try? await git.core.gitBranches(id: repositoryId)) ?? []).map(\.name)
            bases = [made.base] + names.filter { $0 != made.base && $0 != made.head }.sorted()
            draft = made
            untouched = made
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }

    private func send() async {
        guard let draft else { return }
        working = true
        problem = nil
        defer { working = false }
        do {
            let made = try await git.core.gitHubCreatePullRequest(id: repositoryId, draft)
            git.sheet?.path = [.pullRequests, .pullRequest(made.number)]
        } catch {
            problem = Problem(FerryError.from(error))
        }
    }
}

#if DEBUG
    #Preview("Pull requests") {
        GitPreview { PullRequestsView(repositoryId: 1) }
    }

    #Preview("A pull request") {
        GitPreview { PullRequestView(repositoryId: 1, number: 12) }
    }
#endif

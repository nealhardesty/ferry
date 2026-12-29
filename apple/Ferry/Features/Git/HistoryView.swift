import FerryCore
import SwiftUI

/// The commits of the current branch, newest first, a page at a time.
@MainActor
@Observable
final class HistoryModel {
    private let core: any CoreClient
    let repositoryId: Int64
    private(set) var commits: [GitCommit] = []
    private(set) var loaded = false
    private(set) var cutOff = false
    private(set) var error: FerryError?
    private var next: String?
    private var loading = false
    private let pageSize: UInt32

    init(repositoryId: Int64, core: any CoreClient, pageSize: UInt32 = 50) {
        self.repositoryId = repositoryId
        self.core = core
        self.pageSize = pageSize
    }

    var hasMore: Bool { next != nil }

    func load() async {
        await read(after: nil)
    }

    /// The next page, when the last commits come on screen.
    func more(after commit: GitCommit) async {
        guard let next, commits.suffix(10).contains(commit) else { return }
        await read(after: next)
    }

    private func read(after: String?) async {
        guard !loading else { return }
        loading = true
        defer { loading = false }
        do {
            let page = try await core.gitHistory(id: repositoryId, after: after, limit: pageSize)
            commits = after == nil ? page.commits : commits + page.commits
            next = page.next
            cutOff = page.cutOff
            error = nil
        } catch {
            self.error = FerryError.from(error)
        }
        loaded = true
    }
}

struct HistoryView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    @State private var model: HistoryModel?
    @State private var getsOlder = false

    var body: some View {
        Group {
            if let model, model.loaded {
                if let error = model.error, model.commits.isEmpty {
                    ErrorState(title: "Could not read the history", error: error) { Task { await model.load() } }
                } else if model.commits.isEmpty {
                    ContentUnavailableView(
                        "No Commits Yet", systemImage: "clock",
                        description: Text("Commit your changes, and they are listed here."))
                } else {
                    list(model)
                }
            } else {
                LoadingState()
            }
        }
        .navigationTitle("History")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            let model = model ?? HistoryModel(repositoryId: repositoryId, core: git.core)
            self.model = model
            await model.load()
        }
    }

    private func list(_ model: HistoryModel) -> some View {
        List {
            ForEach(model.commits) { commit in
                NavigationLink(value: GitRoute.commit(commit)) {
                    CommitRow(commit: commit)
                }
                .accessibilityIdentifier("git.commit.row")
                .task { await model.more(after: commit) }
            }
            if model.hasMore {
                ProgressView().frame(maxWidth: .infinity)
            } else if model.cutOff {
                Section {
                    Button {
                        Task {
                            getsOlder = true
                            await git.attempt("Could not get the older commits", on: repositoryId) {
                                try await git.core.gitDeepen(id: repositoryId)
                            }
                            getsOlder = false
                            await model.load()
                        }
                    } label: {
                        HStack {
                            Text("Get Older Commits")
                            if getsOlder { ProgressView() }
                        }
                    }
                    .disabled(getsOlder)
                    .accessibilityIdentifier("git.history.older")
                } footer: {
                    Text("Older commits were not copied to this device.")
                }
            }
        }
        .refreshable { await model.load() }
        .accessibilityIdentifier("git.history.list")
    }
}

private struct CommitRow: View {
    let commit: GitCommit

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(verbatim: commit.summary)
                .fixedSize(horizontal: false, vertical: true)
            Text(verbatim: "\(commit.author) · \(FileFormat.day(commit.timeMs))")
                .font(.footnote)
                .foregroundStyle(.secondary)
            if !commit.pushed {
                Label("Not pushed yet", systemImage: "arrow.up.circle")
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// One commit: what it says, who made it, and the files it changed.
struct CommitView: View {
    @Environment(GitSession.self) private var git
    let repositoryId: Int64
    let commit: GitCommit
    @State private var files: [GitFileChange]?
    @State private var error: FerryError?

    var body: some View {
        List {
            Section {
                Text(verbatim: commit.summary)
                    .font(.headline)
                    .fixedSize(horizontal: false, vertical: true)
                if !commit.body.isEmpty {
                    Text(verbatim: commit.body)
                        .font(.subheadline)
                        .textSelection(.enabled)
                }
                LabeledContent("Author") { Text(verbatim: commit.author) }
                LabeledContent("Date") { Text(verbatim: FileFormat.when(commit.timeMs)) }
                Button {
                    UIPasteboard.general.string = commit.id
                    git.say(String(localized: "Copied"), for: repositoryId)
                } label: {
                    LabeledContent("Commit") {
                        HStack(spacing: 6) {
                            Text(verbatim: commit.shortId).fontDesign(.monospaced)
                            Image(systemName: "doc.on.doc")
                        }
                    }
                }
                .buttonStyle(.plain)
                .accessibilityHint(Text("Copies the whole ID"))
                if !commit.pushed { Label("Not pushed yet", systemImage: "arrow.up.circle") }
            }
            Section("Files") {
                if let files {
                    ForEach(files) { file in
                        NavigationLink(value: GitRoute.diff(file, .commit(commit.id))) {
                            FileChangeRow(change: file)
                        }
                        .accessibilityIdentifier("git.commit.file.\(file.path)")
                    }
                    if files.isEmpty { Text("No files changed").foregroundStyle(.secondary) }
                } else if let error {
                    ProblemRow(problem: Problem(error))
                } else {
                    ProgressView().frame(maxWidth: .infinity)
                }
            }
        }
        .navigationTitle("Commit")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            do {
                files = try await git.core.gitCommitFiles(id: repositoryId, commit: commit.id)
            } catch {
                self.error = FerryError.from(error)
            }
        }
        .accessibilityIdentifier("git.commit.detail")
    }
}

#if DEBUG
    #Preview("History") {
        GitPreview { HistoryView(repositoryId: 1) }
    }
#endif

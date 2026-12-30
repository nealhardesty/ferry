import FerryCore
import SwiftUI

/// Puts the `GitSession` in the environment, once, outside every sheet of
/// the app: Add Location clones and Settings signs in, and both are sheets.
struct GitHost: ViewModifier {
    @Environment(AppModel.self) private var model
    @State private var holder = Holder()

    @MainActor
    final class Holder {
        var session: GitSession?

        func session(for core: any CoreClient) -> GitSession {
            if let session { return session }
            let made = GitSession(core: core)
            session = made
            return made
        }
    }

    func body(content: Content) -> some View {
        let session = holder.session(for: model.core)
        content
            .environment(session)
            .task(id: model.coreState == .running) {
                if model.coreState == .running { await session.start() }
            }
            .onChange(of: session.repositories.map(\.autoSync)) {
                guard AppRuntime.isLive(model.core) else { return }
                // Any schedule moves the next wake; only this one is watched for.
                AppRuntime.shared.scheduleNextWake()
                AppRuntime.shared.repositoriesChanged(
                    watching: Set(session.repositories.filter { $0.autoSync.isOnChange }.map(\.locationId)))
            }
    }
}

/// The Repository sheet and the git problems, over the whole app. Applied
/// innermost, so that the sheet has every other part's environment.
struct GitPresenter: ViewModifier {
    @Environment(GitSession.self) private var git
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        @Bindable var git = git
        content
            .paneSheet(item: $git.sheet) { sheet in
                RepositorySheet(repositoryId: sheet.repositoryId)
            }
            .modifier(IdentityQuestion(active: git.sheet == nil))
            .problemAlert(Binding(get: { git.sheet == nil ? git.problem : nil }, set: { git.problem = $0 }))
            #if DEBUG
                .task(id: git.loaded) { if git.loaded { applyLaunchArguments() } }
            #endif
    }

    #if DEBUG
        /// `-FerryGit 1`, or `1:changes|history|branches|conflict|requests|
        /// request|new-request|settings|diff|commit`: opens a repository's
        /// screen at launch, for the interface tests and the screenshots.
        private func applyLaunchArguments() {
            guard let text = LaunchArguments.string("FerryGit") else { return }
            let parts = text.split(separator: ":").map(String.init)
            guard let id = parts.first.flatMap({ Int64($0) }), git.repository(id) != nil else { return }
            Task {
                await git.refresh(id)
                let route: GitRoute? =
                    switch parts.dropFirst().first {
                    case "changes": .changes
                    case "history": .history
                    case "branches": .branches
                    case "conflict": .conflict
                    case "requests": .pullRequests
                    case "request": .pullRequest(12)
                    case "new-request": .newPullRequest
                    case "settings": .settings
                    case "diff":
                        git.status(id).unstaged.first { $0.path.hasSuffix(".md") }.map { .diff($0, .unstaged) }
                    case "commit":
                        (try? await model.core.gitHistory(id: id, after: nil, limit: 2))?.commits.last.map {
                            .commit($0)
                        }
                    default: nil
                    }
                git.open(id, route)
            }
        }
    #endif
}

/// A repository's screens, in a stack of their own: the same on an iPhone
/// and beside the iPad's folders.
struct RepositorySheet: View {
    @Environment(GitSession.self) private var git
    @Environment(\.dismiss) private var dismiss
    let repositoryId: Int64

    private var path: Binding<[GitRoute]> {
        Binding(get: { git.sheet?.path ?? [] }, set: { git.sheet?.path = $0 })
    }

    var body: some View {
        @Bindable var git = git
        NavigationStack(path: path) {
            RepositoryView(repositoryId: repositoryId)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Done") { dismiss() }
                            .accessibilityIdentifier("git.done")
                    }
                }
                .navigationDestination(for: GitRoute.self) { route in
                    screen(route)
                }
        }
        .presentationSizing(.page)
        .problemAlert($git.problem)
        .modifier(IdentityQuestion(active: true))
    }

    @ViewBuilder private func screen(_ route: GitRoute) -> some View {
        switch route {
        case .changes: ChangesView(repositoryId: repositoryId)
        case .history: HistoryView(repositoryId: repositoryId)
        case .branches: BranchesView(repositoryId: repositoryId)
        case .commit(let commit): CommitView(repositoryId: repositoryId, commit: commit)
        case .diff(let change, let scope): DiffView(repositoryId: repositoryId, change: change, scope: scope)
        case .conflict: ConflictExitView(repositoryId: repositoryId)
        case .pullRequests: PullRequestsView(repositoryId: repositoryId)
        case .pullRequest(let number): PullRequestView(repositoryId: repositoryId, number: number)
        case .newPullRequest: NewPullRequestView(repositoryId: repositoryId)
        case .settings: RepositorySettingsView(repositoryId: repositoryId)
        }
    }
}

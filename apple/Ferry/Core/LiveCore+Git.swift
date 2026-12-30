import FerryCore
import Foundation

/// The git calls, forwarded to the generated `Core`, and its types turned
/// into the ones the screens use. The one place the two meet.
extension LiveCore {
    // MARK: Repositories

    func gitRepositories() async throws -> [GitRepository] {
        let core = try running()
        var found: [GitRepository] = []
        for record in try await core.repos() {
            // One that cannot be read now, its folder gone, is still listed.
            found.append(GitRepository(record, status: try? await core.repoStatus(id: record.id)))
        }
        return found
    }

    func gitRepository(id: Int64) async throws -> GitRepository {
        let core = try running()
        let record = try await core.repo(id: id)
        return GitRepository(record, status: try? await core.repoStatus(id: id))
    }

    func gitRepository(at place: ItemPlace) async throws -> GitPlace? {
        try await running().repoAt(locationId: place.locationId, path: place.path).map {
            GitPlace(repositoryId: $0.repoId, path: $0.path)
        }
    }

    func gitAdd(at place: ItemPlace) async throws -> GitRepository {
        let core = try running()
        var record = try await core.addRepo(locationId: place.locationId, path: place.path, signIn: .none)
        // On GitHub it signs in as the person already has.
        if record.githubName != nil, let account = try? await gitHubAccount() {
            record = (try? await core.setRepoSignIn(id: record.id, signIn: .account(accountId: account.id))) ?? record
        }
        return GitRepository(record, status: nil)
    }

    func gitClone(_ request: GitCloneRequest) async throws -> any GitCloneRun {
        // Listening before it begins, so that no progress is missed.
        let events = events()
        let run = try running().cloneRepo(
            request: RepoCloneRequest(
                url: request.address, signIn: try await signIn(request.credentials), name: request.name,
                locationId: request.parent?.locationId, parentPath: request.parent?.path ?? "", branch: nil,
                depth: request.shallow ? Self.shallowDepth : nil, pinnedCertificate: request.certificate))
        return LiveCloneRun(run: run, events: events)
    }

    /// How many commits "Recent History Only" gets.
    static let shallowDepth: UInt32 = 50

    func removeGitRepository(id: Int64) async throws { try await running().removeRepo(id: id) }

    private func signIn(_ credentials: GitCredentials) async throws -> RepoSignIn {
        switch credentials {
        case .none: return .none
        case .token(let user, let token): return .token(userName: user, token: token)
        case .gitHub:
            guard let account = try await gitHubAccount() else {
                throw FerryError.Auth(
                    detail: ErrorDetail(code: "github.account.missing", retryable: false, path: nil, message: nil))
            }
            return .account(accountId: account.id)
        }
    }

    // MARK: Changes

    func gitStatus(id: Int64) async throws -> GitStatus {
        let core = try running()
        var status = GitStatus()
        var offset: UInt32 = 0
        while true {
            let page = try await core.repoChanges(id: id, offset: offset, limit: 500)
            for change in page.changes {
                if let kind = change.staged {
                    status.staged.append(
                        GitFileChange(path: change.path, oldPath: change.oldPath, kind: .init(kind)))
                }
                if let kind = change.unstaged {
                    status.unstaged.append(
                        GitFileChange(path: change.path, oldPath: nil, kind: change.untracked ? .added : .init(kind)))
                } else if change.untracked, change.staged == nil {
                    status.unstaged.append(GitFileChange(path: change.path, oldPath: nil, kind: .added))
                }
            }
            offset += UInt32(page.changes.count)
            if page.changes.isEmpty || offset >= page.total { return status }
        }
    }

    // An empty list means every file to the core, and nothing to a screen.

    func gitStage(id: Int64, paths: [String]) async throws {
        guard !paths.isEmpty else { return }
        try await running().repoStage(id: id, paths: paths)
    }

    func gitUnstage(id: Int64, paths: [String]) async throws {
        guard !paths.isEmpty else { return }
        try await running().repoUnstage(id: id, paths: paths)
    }

    func gitDiscard(id: Int64, paths: [String]) async throws {
        guard !paths.isEmpty else { return }
        _ = try await running().repoDiscard(id: id, paths: paths)
    }

    func gitDiscarded(id: Int64) async throws -> [GitDiscarded] {
        try await running().repoDiscarded(id: id).map {
            GitDiscarded(id: $0.id, timeMs: $0.discardedMs, files: $0.files)
        }
    }

    func gitRestore(id: Int64, discarded: String) async throws {
        _ = try await running().repoRestoreDiscarded(id: id, discarded: discarded)
    }

    func gitCommit(id: Int64, message: String) async throws -> GitCommit {
        GitCommit(try await running().repoCommit(id: id, message: message))
    }

    // MARK: History and differences

    func gitHistory(id: Int64, after: String?, limit: UInt32) async throws -> GitHistoryPage {
        let page = try await running().repoHistory(
            id: id, request: RepoHistoryRequest(start: nil, path: nil, after: after, limit: limit))
        return GitHistoryPage(commits: page.commits.map(GitCommit.init), next: page.next, cutOff: page.cutOff)
    }

    func gitDeepen(id: Int64) async throws { _ = try await finish(id, try running().repoDeepen(id: id, commits: nil)) }

    func gitCommitFiles(id: Int64, commit: String) async throws -> [GitFileChange] {
        try await running().repoDiffFiles(id: id, scope: .commit(id: commit)).files.map { file in
            GitFileChange(
                path: file.path, oldPath: file.oldPath, kind: .init(file.kind), added: file.added.map(Int.init),
                removed: file.removed.map(Int.init))
        }
    }

    func gitDiff(id: Int64, path: String, in scope: GitDiffScope) async throws -> GitDiff {
        let core = try running()
        let wanted: RepoDiffScope
        switch scope {
        case .unstaged: wanted = .unstaged
        case .staged: wanted = .staged
        case .commit(let commit): wanted = .commit(id: commit)
        case .pullRequest(let number):
            var page: UInt32? = 1
            while let number_ = page {
                let files = try await core.repoPullRequestFiles(id: id, number: number, page: number_)
                if let file = files.files.first(where: { $0.path == path }) {
                    return GitDiff(content: file.withoutText ? .binary : .lines(file.hunks.map(GitHunk.init)))
                }
                page = files.nextPage
            }
            return GitDiff(content: .lines([]))
        }
        let diff = try await core.repoFileDiff(id: id, scope: wanted, path: path, context: 3)
        return switch diff.status {
        case .same: GitDiff(content: .lines([]))
        case .different: GitDiff(content: .lines(diff.hunks.map(GitHunk.init)))
        case .tooLarge: GitDiff(content: .tooLarge)
        case .notText: GitDiff(content: .binary)
        }
    }

    // MARK: Branches

    func gitBranches(id: Int64) async throws -> [GitBranch] {
        let core = try running()
        var branches: [GitBranch] = []
        while true {
            let page = try await core.repoBranches(id: id, offset: UInt32(branches.count), limit: 500)
            branches += page.branches.map {
                GitBranch(
                    name: $0.name, isRemote: $0.isRemote, isCurrent: $0.isCurrent, lastCommitMs: $0.committedMs)
            }
            if page.branches.isEmpty || branches.count >= page.total { return branches }
        }
    }

    func gitCreateBranch(id: Int64, name: String) async throws {
        _ = try await running().repoCreateBranch(id: id, name: name, from: nil, switchTo: true)
    }

    func gitSwitchBranch(id: Int64, name: String) async throws {
        try await running().repoSwitchBranch(id: id, name: name)
    }

    // MARK: Sync

    func gitSync(id: Int64) async throws -> GitSyncOutcome {
        do {
            let report = try await finish(id, try running().repoSync(id: id, message: nil))
            switch report.result {
            case .done, .upToDate:
                return .done(
                    committed: Int(report.committedFiles), pulled: Int(report.pulled), pushed: Int(report.pushed))
            case .conflict:
                return .conflict(
                    GitConflict(reason: report.conflictReason ?? GitCode.conflict, files: report.conflictFiles))
            }
        } catch let error as FerryError {
            if error.kind() == .cancelled { return .stopped }
            if error.kind() == .auth { return .needsSignIn }
            if error.code.hasPrefix("git.state.") { return .unusual }
            throw error
        }
    }

    func gitCancelSync(id: Int64) async { gitRuns[id]?.cancel() }

    func gitPushToNewBranch(id: Int64, name: String) async throws {
        _ = try await finish(id, try running().repoPushToNewBranch(id: id, name: name))
    }

    func gitGivenBackSeen(id: Int64, _ seen: [GitGivenBack]) async throws {
        try await running().repoGivenBackSeen(
            id: id, files: seen.map { RepoGivenBack(path: $0.path, nowAt: $0.nowAt, atMs: $0.atMs) })
    }

    /// Waits for a run, which Stop can find meanwhile.
    private func finish(_ id: Int64, _ run: RepoRun) async throws -> RepoRunReport {
        gitRuns[id] = run
        defer { if gitRuns[id]?.id() == run.id() { gitRuns[id] = nil } }
        return try await run.wait()
    }

    // MARK: Settings of one repository

    func gitUpdate(id: Int64, _ settings: GitRepositorySettings) async throws {
        let core = try running()
        let record = try await core.repo(id: id)
        let autoSync: RepoAutoSync =
            switch settings.autoSync {
            case .off: .off
            case .onChange(let seconds): .onChange(delaySecs: seconds)
            case .every(let minutes): .every(minutes: minutes)
            case .daily(let hour, let minute): .daily(hour: hour, minute: minute)
            }
        _ = try await core.updateRepo(
            id: id,
            settings: RepoSettings(
                name: record.name, autoSync: autoSync, authorName: settings.authorName,
                authorEmail: settings.authorEmail, commitMessage: settings.commitMessage))
    }

    func gitIdentity(id: Int64) async throws -> GitIdentity {
        let identity = try await running().repoIdentity(id: id)
        return GitIdentity(name: identity.name, email: identity.email)
    }

    func gitSetCredentials(id: Int64, _ credentials: GitCredentials) async throws {
        _ = try await running().setRepoSignIn(id: id, signIn: try await signIn(credentials))
    }

    // MARK: GitHub

    func gitHubSignInInfo() async throws -> GitHubSignInWays {
        let info = try running().githubSignInInfo()
        return GitHubSignInWays(
            offersCode: info.codeAvailable, codePermissions: info.scopes.map(GitHubSignInWays.Permission.init),
            tokenPermissions: info.tokenPermissions.map(GitHubSignInWays.Permission.init),
            tokenPage: URL(string: info.tokenUrl), revokePage: URL(string: info.revokeUrl))
    }

    func gitHubAccount() async throws -> GitHubAccount? {
        try await running().accounts().first { $0.kind == .gitHub && $0.hasToken }.map(GitHubAccount.init)
    }

    func gitHubBeginSignIn() async throws -> any GitHubSignInRun {
        LiveGitHubSignIn(run: try await running().githubBeginSignIn())
    }

    func gitHubSignIn(token: String) async throws -> GitHubAccount {
        GitHubAccount(try await running().githubSignInWithToken(token: token))
    }

    func gitHubSignOut() async throws {
        guard let account = try await gitHubAccount() else { return }
        try await running().removeAccount(id: account.id)
    }

    func gitHubRepositories(query: String, page: UInt32) async throws -> GitHubRepositoryPage {
        guard let account = try await gitHubAccount() else { return GitHubRepositoryPage(repositories: [], next: nil) }
        let found = try await running().githubRepositories(
            accountId: account.id, query: query.isEmpty ? nil : query, page: max(1, page))
        return GitHubRepositoryPage(
            repositories: found.repositories.map {
                GitHubRepository(
                    fullName: $0.fullName, summary: $0.description, address: $0.cloneUrl, isPrivate: $0.isPrivate,
                    isFork: $0.isFork, updatedMs: $0.pushedMs, sizeKB: $0.sizeBytes / 1024)
            }, next: found.nextPage)
    }

    func gitHubPullRequests(id: Int64, open: Bool) async throws -> [GitPullRequest] {
        try await running().repoPullRequests(id: id, filter: open ? .open : .closed, page: 1).pullRequests
            .map(GitPullRequest.init)
    }

    func gitHubPullRequest(id: Int64, number: Int64) async throws -> GitPullRequestDetail {
        let core = try running()
        async let detail = core.repoPullRequest(id: id, number: number)
        async let comments = core.repoPullRequestComments(id: id, number: number)
        async let files = core.repoPullRequestFiles(id: id, number: number, page: 1)
        return GitPullRequestDetail(try await detail, comments: try await comments, files: try await files)
    }

    func gitHubPullRequestDraft(id: Int64) async throws -> GitPullRequestDraft {
        let draft = try await running().repoPullRequestDraft(id: id)
        return GitPullRequestDraft(
            title: draft.title, body: draft.body, head: draft.head, base: draft.base, isDraft: draft.draft)
    }

    func gitHubCreatePullRequest(id: Int64, _ draft: GitPullRequestDraft) async throws -> GitPullRequest {
        GitPullRequest(
            try await running().repoOpenPullRequest(
                id: id,
                draft: PullRequestDraft(
                    title: draft.title, body: draft.body, head: draft.head, base: draft.base, draft: draft.isDraft)))
    }

    nonisolated func gitChanges() -> AsyncStream<Int64> {
        let events = events()
        return AsyncStream { continuation in
            let task = Task {
                for await event in events {
                    if case .repoChanged(let id) = event { continuation.yield(id) }
                }
                continuation.finish()
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}

// MARK: Runs

private final class LiveCloneRun: GitCloneRun {
    private let run: RepoCloneRun
    private let events: AsyncStream<Event>

    init(run: RepoCloneRun, events: AsyncStream<Event>) {
        self.run = run
        self.events = events
    }

    func progress() -> AsyncStream<GitCloneProgress> {
        let (events, id) = (events, run.id())
        return AsyncStream { continuation in
            let task = Task {
                for await event in events {
                    guard case .repoProgress(id, _, let progress) = event else { continue }
                    continuation.yield(
                        GitCloneProgress(done: progress.done, total: progress.total, bytes: progress.bytes))
                }
                continuation.finish()
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func cancel() { run.cancel() }

    func wait() async throws -> GitRepository { GitRepository(try await run.wait(), status: nil) }
}

private final class LiveGitHubSignIn: GitHubSignInRun {
    private let run: GitHubSignIn
    let code: GitHubCode

    init(run: GitHubSignIn) {
        self.run = run
        code = GitHubCode(
            code: run.userCode(), address: URL(string: run.url()),
            expiresMs: run.expiresMs())
    }

    func cancel() { run.cancel() }
    func wait() async throws -> GitHubAccount { GitHubAccount(try await run.wait()) }
}

// MARK: The core's types as the screens'

extension GitRepository {
    init(_ record: RepoRecord, status: RepoStatus?) {
        self.init(
            id: record.id, locationId: record.locationId, name: record.name, remote: record.remoteUrl ?? "",
            webAddress: record.webUrl.flatMap { URL(string: $0) }, gitHubName: record.githubName,
            branch: status?.branch ?? record.branch, defaultBranch: record.branch)
        if let status {
            hasUpstream = status.upstream != nil
            ahead = Int(status.ahead)
            behind = Int(status.behind)
            changed = Int(status.changed)
            conflicted = Int(status.conflicted)
            shallow = status.shallow
            syncing = status.running
            blocked = status.blocked
            givenBack = status.givenBack.map {
                GitGivenBack(path: $0.path, nowAt: $0.nowAt, atMs: $0.atMs)
            }
            unusual =
                switch status.situation {
                case .normal, .noCommits: nil
                case .detached: .detached
                case .merge: .merge
                case .rebase: .rebase
                case .other: .other
                }
        }
        attention = record.attention.flatMap(Attention.init(code:))
        autoSync =
            switch record.autoSync {
            case .off: .off
            case .onChange(let seconds): .onChange(seconds: seconds)
            case .every(let minutes): .every(minutes: minutes)
            case .daily(let hour, let minute): .daily(hour: hour, minute: minute)
            }
        lastSyncMs = record.lastSyncMs
        authorName = record.authorName
        authorEmail = record.authorEmail
        commitMessage = record.commitMessage
    }
}

extension GitFileChange.Kind {
    init(_ kind: RepoChangeKind) {
        self =
            switch kind {
            case .added: .added
            case .modified, .typeChanged: .modified
            case .deleted: .deleted
            case .renamed: .renamed
            case .conflicted: .conflicted
            }
    }
}

extension GitCommit {
    init(_ commit: RepoCommit) {
        self.init(
            id: commit.id, summary: commit.summary, body: commit.body, author: commit.authorName,
            email: commit.authorEmail, timeMs: commit.authoredMs, pushed: commit.pushed)
    }
}

extension GitHunk {
    init(_ hunk: RepoDiffHunk) {
        self.init(
            lines: hunk.lines.map { line in
                let kind: GitLine.Kind =
                    switch line.kind {
                    case .unchanged: .same
                    case .removed: .removed
                    case .added: .added
                    }
                return GitLine(
                    kind: kind, old: line.leftLine.map(Int.init), new: line.rightLine.map(Int.init), text: line.text)
            }, heading: hunk.heading)
    }
}

extension GitHubAccount {
    init(_ account: AccountRecord) {
        self.init(
            id: account.id, login: account.login ?? account.displayName, name: account.displayName,
            commitEmail: account.commitEmail,
            expired: account.state == .needsSignIn)
    }
}

extension GitHubSignInWays.Permission {
    init(_ scope: GitHubScope) { self.init(name: scope.name, reason: scope.reason) }
}

extension GitPullRequest {
    init(_ request: PullRequest) {
        let state: State =
            switch request.state {
            case .open: .open
            case .draft: .draft
            case .merged: .merged
            case .closed: .closed
            }
        self.init(
            number: request.number, title: request.title, author: request.author, state: state,
            updatedMs: request.updatedMs, head: request.head, base: request.base,
            webAddress: URL(string: request.webUrl))
    }
}

extension GitPullRequestDetail {
    init(_ detail: PullRequestDetail, comments: PullRequestComments, files: PullRequestFilePage) {
        self.init(
            request: GitPullRequest(detail.pullRequest), body: detail.body,
            comments: comments.comments.map {
                Comment(id: $0.id, author: $0.author, body: $0.body, timeMs: $0.createdMs, path: $0.path)
            },
            checks: detail.checks.map { check in
                let state: Check.State =
                    switch check.state {
                    case .running: .running
                    case .passed: .passed
                    case .failed: .failed
                    case .skipped: .skipped
                    }
                return Check(name: check.name, state: state, webAddress: check.webUrl.flatMap { URL(string: $0) })
            },
            files: files.files.map {
                GitFileChange(
                    path: $0.path, oldPath: $0.oldPath, kind: .init($0.kind), added: Int($0.added),
                    removed: Int($0.removed))
            }, checksUnavailable: detail.checksUnavailable,
            truncated: comments.truncated || files.nextPage != nil)
    }
}

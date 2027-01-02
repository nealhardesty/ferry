#if DEBUG
    import FerryCore
    import Foundation
    import Synchronization

    /// The git calls, answered by `PreviewGit` over the files of `PreviewWorld`.
    extension PreviewCore {
        // MARK: Repositories

        func gitRepositories() async throws -> [GitRepository] {
            try await PreviewLate.wait()
            return git.read { $0.repositories }.map(described).sorted {
                $0.name.localizedStandardCompare($1.name) == .orderedAscending
            }
        }

        func gitRepository(id: Int64) async throws -> GitRepository { described(try repository(id)) }

        func gitRepository(at place: ItemPlace) async throws -> GitPlace? {
            try await PreviewLate.wait()
            let repositories = git.read { $0.repositories.map(\.record) }
            if let direct = repositories.first(where: { $0.locationId == place.locationId }) {
                return GitPlace(repositoryId: direct.id, path: place.path)
            }
            return nil
        }

        func gitAdd(at place: ItemPlace) async throws -> GitRepository {
            let name = setup.read { state in state.locations.first { $0.id == place.locationId }?.name } ?? "repository"
            let record = git.state.withLock { state -> GitRepository in
                state.nextId += 1
                return GitRepository(
                    id: state.nextId, locationId: place.locationId, name: name,
                    remote: "https://git.example.com/\(name).git", branch: "main", defaultBranch: "main")
            }
            var added = PreviewGit.Repository(
                record: record, branches: ["main": []], remoteBranches: ["main"], index: [:])
            let files = working(added)
            git.state.withLock { state in
                added.branches["main"] = [PreviewGit.commit(&state, "First commit", pushed: true, tree: files)]
                added.index = files
                state.repositories.append(added)
            }
            git.announce(record.id)
            return record
        }

        func gitClone(_ request: GitCloneRequest) async throws -> any GitCloneRun {
            PreviewCloneRun(core: self, request: request)
        }

        func removeGitRepository(id: Int64) async throws {
            let location = try repository(id).record.locationId
            git.state.withLock { state in state.repositories.removeAll { $0.record.id == id } }
            setup.change { state in state.locations.removeAll { $0.id == location } }
            git.announce(id)
            send(.definitionsChanged(what: .locations))
        }

        // MARK: Changes

        func gitStatus(id: Int64) async throws -> GitStatus {
            let repository = try repository(id)
            return Self.status(repository, work: working(repository))
        }

        func gitStage(id: Int64, paths: [String]) async throws {
            let work = working(try repository(id))
            try git.change(id) { repository, _ in
                for path in paths { repository.index[path] = work[path] }
            }
            git.announce(id)
        }

        func gitUnstage(id: Int64, paths: [String]) async throws {
            try git.change(id) { repository, _ in
                for path in paths { repository.index[path] = repository.tree[path] }
            }
            git.announce(id)
        }

        func gitDiscard(id: Int64, paths: [String]) async throws {
            let repository = try repository(id)
            let location = repository.record.locationId
            let work = working(repository)
            world.state.withLock { state in
                for path in paths {
                    if let text = repository.tree[path] {
                        PreviewGit.write([path: text], to: location, in: &state)
                    } else {
                        state.files[location]?[path] = nil
                    }
                }
            }
            try git.change(id) { repository, state in
                for path in paths { repository.index[path] = repository.tree[path] }
                state.nextCommit += 1
                let kept = work.filter { paths.contains($0.key) && repository.tree[$0.key] != $0.value }
                if !kept.isEmpty {
                    let record = GitDiscarded(
                        id: "d\(state.nextCommit)", timeMs: PreviewData.now, files: kept.keys.sorted())
                    repository.discarded.insert((record, kept), at: 0)
                }
            }
            announceFiles(paths, in: location)
            git.announce(id)
        }

        func gitDiscarded(id: Int64) async throws -> [GitDiscarded] { try repository(id).discarded.map(\.record) }

        func gitRestore(id: Int64, discarded: String) async throws {
            let repository = try repository(id)
            guard let kept = repository.discarded.first(where: { $0.record.id == discarded }) else {
                throw PreviewSetup.error(.notFound, "git.discard.missing")
            }
            let location = repository.record.locationId
            world.state.withLock { PreviewGit.write(kept.texts, to: location, in: &$0) }
            try git.change(id) { repository, _ in repository.discarded.removeAll { $0.record.id == discarded } }
            announceFiles(kept.record.files, in: location)
            git.announce(id)
        }

        @discardableResult
        func gitCommit(id: Int64, message: String) async throws -> GitCommit {
            try await requireIdentity(id)
            let made = try git.change(id) { repository, state -> GitCommit in
                guard repository.index != repository.tree else {
                    throw PreviewSetup.error(.conflict, "git.commit.nothing")
                }
                return Self.commit(&repository, &state, message)
            }
            git.announce(id)
            return made
        }

        // MARK: History and differences

        func gitHistory(id: Int64, after: String?, limit: UInt32) async throws -> GitHistoryPage {
            let all = try repository(id).head.map(\.commit)
            let start = after.flatMap { after in all.firstIndex { $0.id == after }.map { $0 + 1 } } ?? 0
            let page = Array(all.dropFirst(start).prefix(Int(limit)))
            return GitHistoryPage(
                commits: page, next: start + page.count < all.count ? page.last?.id : nil,
                cutOff: try repository(id).record.shallow)
        }

        func gitDeepen(id: Int64) async throws {
            await git.pause()
            try git.change(id) { repository, _ in repository.record.shallow = false }
            git.announce(id)
        }

        func gitCommitFiles(id: Int64, commit: String) async throws -> [GitFileChange] {
            let (before, after) = try trees(id, commit)
            return PreviewGit.changes(from: before, to: after)
        }

        func gitDiff(id: Int64, path: String, in scope: GitDiffScope) async throws -> GitDiff {
            let repository = try repository(id)
            switch scope {
            case .unstaged:
                return PreviewGit.diff(from: repository.index[path], to: working(repository)[path])
            case .staged:
                return PreviewGit.diff(from: repository.tree[path], to: repository.index[path])
            case .commit(let commit):
                let (before, after) = try trees(id, commit)
                return PreviewGit.diff(from: before[path], to: after[path])
            case .pullRequest:
                let old = repository.tree[path] ?? ""
                return PreviewGit.diff(from: old, to: old + "\nfunc week(from date: Date) -> [Tide] { [] }\n")
            }
        }

        // MARK: Branches

        func gitBranches(id: Int64) async throws -> [GitBranch] {
            let repository = try repository(id)
            let local = repository.branches.map { name, commits in
                GitBranch(
                    name: name, isRemote: false, isCurrent: name == repository.record.branch,
                    lastCommitMs: commits.first?.commit.timeMs)
            }
            let remote = repository.remoteBranches.filter { repository.branches[$0] == nil }.map {
                GitBranch(name: $0, isRemote: true, isCurrent: false, lastCommitMs: nil)
            }
            return local.sorted { ($0.isCurrent ? 0 : 1, $0.name) < ($1.isCurrent ? 0 : 1, $1.name) }
                + remote.sorted { $0.name < $1.name }
        }

        func gitCreateBranch(id: Int64, name: String) async throws {
            try git.change(id) { repository, _ in
                guard repository.branches[name] == nil, !repository.remoteBranches.contains(name) else {
                    throw PreviewSetup.error(.conflict, "git.branch.exists")
                }
                repository.branches[name] = repository.head
                repository.record.branch = name
                repository.record.hasUpstream = false
            }
            git.announce(id)
        }

        func gitSwitchBranch(id: Int64, name: String) async throws {
            let before = try repository(id)
            guard working(before) == before.tree, before.index == before.tree else {
                throw PreviewSetup.error(.conflict, GitCode.changesInTheWay)
            }
            let after = try git.change(id) { repository, _ -> [String: String] in
                if repository.branches[name] == nil { repository.branches[name] = repository.head }
                repository.record.branch = name
                repository.record.hasUpstream = repository.remoteBranches.contains(name)
                repository.index = repository.tree
                return repository.tree
            }
            checkOut(from: before.tree, to: after, in: before.record.locationId)
            git.announce(id)
        }

        // MARK: Sync

        func gitSync(id: Int64) async throws -> GitSyncOutcome {
            let before = try repository(id)
            if before.record.unusual != nil { return .unusual }
            try git.change(id) { repository, state in
                repository.record.syncing = true
                state.stopped.remove(id)
            }
            git.announce(id)
            for _ in 0..<4 { await git.pause() }
            let work = working(before)
            if work != before.tree {
                do { try await requireIdentity(id) } catch {
                    try git.change(id) { repository, _ in repository.record.syncing = false }
                    throw error
                }
            }
            let device = setup.read { $0.settings["general.device_name"] } ?? "\"iPhone\""
            var writes: [String: String]?
            let outcome = try git.change(id) { repository, state -> GitSyncOutcome in
                repository.record.syncing = false
                if state.stopped.remove(id) != nil { return .stopped }
                if repository.refusesSignIn {
                    repository.record.attention = .signIn
                    return .needsSignIn
                }
                var committed = 0
                if work != repository.tree {
                    committed = PreviewGit.changes(from: repository.tree, to: work).count
                    repository.index = work
                    let name = device.trimmingCharacters(in: CharacterSet(charactersIn: "\""))
                    _ = Self.commit(&repository, &state, "Update from \(name): \(committed) files")
                }
                // What this copy changed since the remote last had it.
                let shared = repository.head.first { $0.commit.pushed }?.tree ?? [:]
                let mine = Set(PreviewGit.changes(from: shared, to: repository.tree).map(\.path))
                let theirs = repository.incoming.reduce(into: Set<String>()) { $0.formUnion($1.files.keys) }
                let both = mine.intersection(theirs).sorted()
                if !both.isEmpty {
                    let conflict = GitConflict(files: both)
                    repository.record.attention = .conflict(conflict)
                    return .conflict(conflict)
                }
                let pulled = repository.incoming.count
                let ours = repository.head.filter { !$0.commit.pushed }
                if pulled > 0 {
                    var tree = shared
                    var commits = repository.head.filter { $0.commit.pushed }
                    for incoming in repository.incoming {
                        tree.merge(incoming.files) { $1 }
                        commits.insert(
                            PreviewGit.commit(
                                &state, incoming.summary, author: "Alex Example", hoursAgo: 1, pushed: true, tree: tree),
                            at: 0)
                    }
                    let theirFiles = repository.incoming.reduce(into: [String: String]()) { $0.merge($1.files) { $1 } }
                    repository.head =
                        ours.map { commit in
                            var commit = commit
                            commit.tree.merge(theirFiles) { $1 }
                            return commit
                        } + commits
                    repository.index = repository.tree
                    repository.incoming = []
                    writes = theirFiles
                }
                repository.head = repository.head.map { commit in
                    var commit = commit
                    commit.commit.pushed = true
                    return commit
                }
                repository.remoteBranches.insert(repository.record.branch)
                repository.record.hasUpstream = true
                repository.record.attention = nil
                repository.record.lastSyncMs = PreviewData.now
                return .done(committed: committed, pulled: pulled, pushed: ours.count)
            }
            if let writes {
                world.state.withLock { PreviewGit.write(writes, to: before.record.locationId, in: &$0) }
                announceFiles(Array(writes.keys), in: before.record.locationId)
            }
            git.announce(id)
            return outcome
        }

        func gitCancelSync(id: Int64) async {
            git.state.withLock { _ = $0.stopped.insert(id) }
        }

        func gitGivenBackSeen(id: Int64, _ seen: [GitGivenBack]) async throws {
            try git.change(id) { repository, state in
                if state.busy.contains(id) { throw PreviewSetup.error(.conflict, GitCode.busy) }
                repository.record.givenBack.removeAll { seen.contains($0) }
            }
            git.announce(id)
        }

        func gitPushToNewBranch(id: Int64, name: String) async throws {
            await git.pause()
            try git.change(id) { repository, _ in
                guard repository.branches[name] == nil, !repository.remoteBranches.contains(name) else {
                    throw PreviewSetup.error(.conflict, "git.branch.exists")
                }
                repository.branches[name] = repository.head.map { commit in
                    var commit = commit
                    commit.commit.pushed = true
                    return commit
                }
                repository.record.branch = name
                repository.remoteBranches.insert(name)
                repository.record.hasUpstream = true
                repository.record.attention = nil
                repository.incoming = []
            }
            git.announce(id)
        }

        // MARK: Settings of one repository

        func gitUpdate(id: Int64, _ settings: GitRepositorySettings) async throws {
            try git.change(id) { repository, _ in
                repository.record.autoSync = settings.autoSync
                repository.record.authorName = settings.authorName
                repository.record.authorEmail = settings.authorEmail
                repository.record.commitMessage = settings.commitMessage
            }
            git.announce(id)
        }

        private func requireIdentity(_ id: Int64) async throws {
            let identity = try await gitIdentity(id: id)
            guard identity.name != nil, identity.email != nil else {
                throw PreviewSetup.error(.unsupported, GitCode.identityMissing)
            }
        }

        func gitIdentity(id: Int64) async throws -> GitIdentity {
            let record = try repository(id).record
            func setting(_ key: String) -> String? {
                setup.read { $0.settings[key] }.flatMap {
                    try? JSONDecoder().decode(String?.self, from: Data($0.utf8))
                }
            }
            let account = git.read { $0.account }
            return GitIdentity(
                name: record.authorName ?? setting("git.author_name") ?? account?.name,
                email: record.authorEmail ?? setting("git.author_email")
                    ?? account.map { "1234+\($0.login)@users.noreply.github.com" })
        }

        func gitSetCredentials(id: Int64, _ credentials: GitCredentials) async throws {
            try git.change(id) { repository, _ in
                if case .token(_, let token) = credentials, token == PreviewGit.refusedToken {
                    throw PreviewSetup.error(.auth, "git.auth")
                }
                repository.refusesSignIn = false
                if repository.record.attention == .signIn { repository.record.attention = nil }
            }
            git.announce(id)
        }

        // MARK: GitHub

        func gitHubSignInInfo() async throws -> GitHubSignInWays {
            GitHubSignInWays(
                offersCode: git.read { $0.offersCode },
                codePermissions: [
                    .init(name: "repo", reason: "To clone, sync and list your repositories, private ones too.")
                ],
                tokenPermissions: [
                    .init(name: "Contents: read and write", reason: "To clone and sync."),
                    .init(name: "Pull requests: read and write", reason: "To list and open pull requests."),
                ],
                tokenPage: URL(string: "https://github.com/settings/personal-access-tokens/new"),
                revokePage: URL(string: "https://github.com/settings/applications"))
        }

        func gitHubAccount() async throws -> GitHubAccount? { git.read { $0.account } }

        func gitHubBeginSignIn() async throws -> any GitHubSignInRun { PreviewGitHubSignIn(git: git) }

        func gitHubSignIn(token: String) async throws -> GitHubAccount {
            await git.pause()
            guard token != PreviewGit.refusedToken else { throw PreviewSetup.error(.auth, "github.token.refused") }
            git.state.withLock { $0.account = PreviewGit.account }
            return PreviewGit.account
        }

        func gitHubSignOut() async throws { git.state.withLock { $0.account = nil } }

        func gitHubRepositories(query: String, page: UInt32) async throws -> GitHubRepositoryPage {
            guard git.read({ $0.account }) != nil else { throw PreviewSetup.error(.auth, "github.token.refused") }
            await git.pause()
            let found = PreviewGit.gitHubRepositories.filter {
                query.isEmpty || $0.fullName.localizedCaseInsensitiveContains(query)
            }
            let start = Int(page) * 20
            return GitHubRepositoryPage(
                repositories: Array(found.dropFirst(start).prefix(20)),
                next: found.count > start + 20 ? page + 1 : nil)
        }

        func gitHubPullRequests(id: Int64, open: Bool) async throws -> [GitPullRequest] {
            await git.pause()
            return git.read { $0.requests[id] ?? [] }.map(\.request).filter {
                ($0.state == .open || $0.state == .draft) == open
            }
        }

        func gitHubPullRequest(id: Int64, number: Int64) async throws -> GitPullRequestDetail {
            await git.pause()
            guard let found = git.read({ $0.requests[id]?.first { $0.request.number == number } }) else {
                throw PreviewSetup.error(.notFound, "github.not-found")
            }
            return found
        }

        func gitHubPullRequestDraft(id: Int64) async throws -> GitPullRequestDraft {
            let repository = try repository(id)
            let last = repository.head.first?.commit
            return GitPullRequestDraft(
                title: last?.summary ?? "", body: last?.body ?? "", head: repository.record.branch,
                base: repository.record.defaultBranch, isDraft: false)
        }

        func gitHubCreatePullRequest(id: Int64, _ draft: GitPullRequestDraft) async throws -> GitPullRequest {
            await git.pause()
            let repository = try repository(id)
            return try git.state.withLock { state in
                var all = state.requests[id] ?? []
                if all.contains(where: { $0.request.head == draft.head && $0.request.state == .open }) {
                    throw PreviewSetup.error(.conflict, "github.pull-request.exists")
                }
                let number = (all.map(\.request.number).max() ?? 0) + 1
                let made = GitPullRequest(
                    number: number, title: draft.title, author: PreviewGit.login, state: draft.isDraft ? .draft : .open,
                    updatedMs: PreviewData.now, head: draft.head, base: draft.base,
                    webAddress: repository.record.webAddress?.appending(path: "pull/\(number)"))
                all.insert(
                    GitPullRequestDetail(request: made, body: draft.body, comments: [], checks: [], files: []), at: 0)
                state.requests[id] = all
                return made
            }
        }

        func gitChanges() -> AsyncStream<Int64> { git.changes() }

        // MARK: Helpers

        private func repository(_ id: Int64) throws -> PreviewGit.Repository {
            guard let found = git.read({ $0.repositories.first { $0.record.id == id } }) else {
                throw PreviewSetup.error(.notFound, "git.repo.missing")
            }
            return found
        }

        /// The record with what can only be counted now.
        private func described(_ repository: PreviewGit.Repository) -> GitRepository {
            var record = repository.record
            record.changed = Self.status(repository, work: working(repository)).count
            record.ahead = repository.head.count { !$0.commit.pushed }
            record.behind = repository.incoming.count
            return record
        }

        /// The working copy's text files, but for what .gitignore leaves out.
        private func working(_ repository: PreviewGit.Repository) -> [String: String] {
            let nodes = world.state.withLock { $0.files[repository.record.locationId] ?? [:] }
            var files: [String: String] = [:]
            for (path, node) in nodes
            where node.kind == .file && !path.hasPrefix("build/") && !path.hasPrefix(".git/") {
                files[path] =
                    node.content.flatMap { String(data: $0, encoding: .utf8) }
                    ?? PreviewGit.binaryPrefix + "\(node.version)"
            }
            return files
        }

        private static func status(_ repository: PreviewGit.Repository, work: [String: String]) -> GitStatus {
            GitStatus(
                staged: PreviewGit.changes(from: repository.tree, to: repository.index),
                unstaged: PreviewGit.changes(from: repository.index, to: work))
        }

        private static func commit(
            _ repository: inout PreviewGit.Repository, _ state: inout PreviewGit.State, _ message: String
        ) -> GitCommit {
            let parts = message.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
            let made = PreviewGit.commit(
                &state, String(parts.first ?? ""),
                body: parts.count > 1 ? parts[1].trimmingCharacters(in: .whitespacesAndNewlines) : "", pushed: false,
                tree: repository.index)
            repository.head.insert(made, at: 0)
            return made.commit
        }

        private func trees(_ id: Int64, _ commit: String) throws -> ([String: String], [String: String]) {
            let head = try repository(id).head
            guard let index = head.firstIndex(where: { $0.commit.id == commit }) else {
                throw PreviewSetup.error(.notFound, "git.branch.missing")
            }
            return (index + 1 < head.count ? head[index + 1].tree : [:], head[index].tree)
        }

        private func checkOut(from old: [String: String], to new: [String: String], in location: Int64) {
            world.state.withLock { state in
                for path in old.keys where new[path] == nil { state.files[location]?[path] = nil }
                PreviewGit.write(new.filter { old[$0.key] != $0.value }, to: location, in: &state)
            }
            announceFiles(Array(Set(old.keys).union(new.keys)), in: location)
        }

        private func announceFiles(_ paths: [String], in location: Int64) {
            for folder in Set(paths.map { FileNames.parent(of: $0) }).union([""]) {
                send(.folderChanged(locationId: location, path: folder))
            }
        }
    }

    /// A clone of the sample GitHub's repositories, or of any address.
    /// "missing" in the address is a repository that is not there;
    /// "private" is one that asks for a sign-in.
    private final class PreviewCloneRun: GitCloneRun {
        private let core: PreviewCore
        private let request: GitCloneRequest
        private let cancelled = Mutex(false)
        private let stream: AsyncStream<GitCloneProgress>
        private let continuation: AsyncStream<GitCloneProgress>.Continuation

        init(core: PreviewCore, request: GitCloneRequest) {
            self.core = core
            self.request = request
            (stream, continuation) = AsyncStream.makeStream()
        }

        func progress() -> AsyncStream<GitCloneProgress> { stream }
        func cancel() { cancelled.withLock { $0 = true } }

        func wait() async throws -> GitRepository {
            defer { continuation.finish() }
            // `large` is slow enough for a test to cancel.
            let steps: UInt64 = request.address.contains("charts") ? 400 : 6
            for step in 1...steps {
                await core.git.pause()
                if cancelled.withLock({ $0 }) { throw PreviewSetup.error(.cancelled, "git.cancelled") }
                if step == 2 { try refuse() }
                continuation.yield(GitCloneProgress(done: step * 40, total: steps * 40, bytes: step * 21_000))
            }
            let files = [
                "README.md": "# \(request.name)\n\nCloned in a preview.\n", "Sources/main.swift": "print(\"Hello\")\n",
            ]
            let web = URL(string: request.address.replacingOccurrences(of: ".git", with: ""))
            let onGitHub = web?.host() == "github.com"
            let record = core.git.state.withLock { state -> GitRepository in
                state.nextId += 1
                let record = GitRepository(
                    id: state.nextId, locationId: 1000 + state.nextId, name: request.name, remote: request.address,
                    webAddress: onGitHub ? web : nil,
                    gitHubName: onGitHub ? web?.pathComponents.dropFirst().joined(separator: "/") : nil,
                    branch: "main", defaultBranch: "main", shallow: request.shallow)
                let commit = PreviewGit.commit(&state, "First commit", hoursAgo: 30, pushed: true, tree: files)
                state.repositories.append(
                    PreviewGit.Repository(
                        record: record, branches: ["main": [commit]], remoteBranches: ["main"], index: files))
                return record
            }
            core.git.place(record, in: request.parent, files: files, setup: core.setup, world: core.world)
            core.git.announce(record.id)
            core.send(.definitionsChanged(what: .locations))
            return record
        }

        private func refuse() throws {
            if request.address.contains("missing") { throw PreviewSetup.error(.notFound, "git.remote.not-found") }
            let signedIn =
                switch request.credentials {
                case .none: false
                case .gitHub: true
                case .token(_, let token): token != PreviewGit.refusedToken && !token.isEmpty
                }
            if !signedIn, request.address.contains("private") { throw PreviewSetup.error(.auth, "git.auth") }
            if case .token(_, PreviewGit.refusedToken) = request.credentials {
                throw PreviewSetup.error(.auth, "git.auth")
            }
        }
    }

    private final class PreviewGitHubSignIn: GitHubSignInRun {
        let code = GitHubCode(
            code: "WDJB-MJHT", address: URL(string: "https://github.com/login/device"),
            expiresMs: Int64(Date().timeIntervalSince1970 * 1000) + 900_000)
        private let git: PreviewGit
        private let cancelled = Mutex(false)

        init(git: PreviewGit) { self.git = git }

        func cancel() { cancelled.withLock { $0 = true } }

        /// Approved after a while, as if somebody had typed the code.
        func wait() async throws -> GitHubAccount {
            for _ in 0..<40 {
                await git.pause()
                if cancelled.withLock({ $0 }) { throw PreviewSetup.error(.cancelled, "github.cancelled") }
            }
            git.state.withLock { $0.account = PreviewGit.account }
            return PreviewGit.account
        }
    }
#endif

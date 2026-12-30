import FerryCore
import Foundation
import Testing

@testable import Ferry

/// The git screens' models over the stand-in core's sample repositories:
/// 1 is on GitHub with changes, 2 will conflict on its first sync, 3 was
/// left half-finished by another tool on a host that is not GitHub.
@MainActor
private func makeCore() -> PreviewCore {
    let core = PreviewCore(setup: PreviewSetup(scenario: .git, delay: .zero))
    core.git.pace.withLock { $0 = .zero }
    return core
}

@MainActor
private func makeSession() async -> GitSession {
    let git = GitSession(core: makeCore())
    git.noticeTime = .seconds(60)
    await git.start()
    for repository in git.repositories { await git.refresh(repository.id) }
    return git
}

@Suite("Git: words and rules")
struct GitWordsTests {
    @Test("An address is taken with or without https, and nothing else is")
    func addresses() {
        #expect(GitAddress.normalized(" example.com/a/b.git ") == "https://example.com/a/b.git")
        #expect(GitAddress.normalized("https://example.com/a/b") == "https://example.com/a/b")
        for refused in [
            "", "https://", "https://example.com", "http://example.com/a.git", "ssh://git@example.com/a.git",
            "git@example.com:a/b.git", "https://sam:token@example.com/a.git", "two words",
        ] {
            #expect(GitAddress.normalized(refused) == nil, "\(refused)")
        }
        #expect(GitAddress.isSSH("git@example.com:a/b.git"))
        #expect(!GitAddress.isSSH("https://example.com/a@b"))
        #expect(GitAddress.folderName("https://example.com/a/notes.git") == "notes")
        #expect(GitAddress.isGitHub("https://github.com/a/b"))
        #expect(!GitAddress.isGitHub("https://github.com.example.com/a/b"))
    }

    @Test("The names git refuses for a branch are refused, and the usual ones are not")
    func branchNames() {
        for good in ["main", "feature/week-view", "fix_1", "2026.12"] {
            #expect(GitWords.refusal(branch: good, taken: []) == nil, "\(good)")
        }
        for bad in ["two words", "a..b", "-a", ".a", "a/", "a//b", "a.lock", "a~1", "a:b", "a/.b", "x@{1}", "a."] {
            #expect(GitWords.refusal(branch: bad, taken: []) != nil, "\(bad)")
        }
        #expect(GitWords.refusal(branch: "main", taken: ["main"]) != nil)
    }

    @Test("The branch a conflict's work goes to is free and a name git takes")
    func exitBranch() {
        let date = Date(timeIntervalSince1970: 1_798_500_000)
        let first = GitWords.exitBranch(device: "Sam’s iPhone (2)", date: date, taken: [])
        #expect(first.hasPrefix("sam-s-iphone-2-20"))
        #expect(GitWords.refusal(branch: first, taken: []) == nil)
        #expect(GitWords.exitBranch(device: "Sam’s iPhone (2)", date: date, taken: [first]) == first + "-2")
        #expect(GitWords.exitBranch(device: "電話", date: date, taken: []).hasPrefix("ferry-"))
    }

    @Test("Folders above a change carry its status, and a conflict outranks it")
    func marks() {
        let status = GitStatus(
            staged: [GitFileChange(path: "a/b/c.txt", oldPath: nil, kind: .modified)],
            unstaged: [
                GitFileChange(path: "a/new.txt", oldPath: nil, kind: .added),
                GitFileChange(path: "a/b/d.txt", oldPath: nil, kind: .conflicted),
                GitFileChange(path: "gone/x.txt", oldPath: nil, kind: .deleted),
            ])
        let marks = GitMark.all(in: status)
        #expect(marks["a/b/c.txt"] == .changed)
        #expect(marks["a/new.txt"] == .new)
        #expect(marks["a/b"] == .conflicted)
        #expect(marks["a"] == .conflicted)
        #expect(marks["gone"] == .changed)
        #expect(marks["gone/x.txt"] == nil, "there is no row for a deleted file")
    }

    @Test("Every code a git screen can meet has words of its own, and none of them is the code")
    func errorWords() {
        for code in [
            "git.identity.missing", GitCode.changesInTheWay, "git.remote.ssh", "git.remote.emptied", "git.remote.other",
            "git.names.same", "github.sign-in.expired",
        ] {
            let error = FerryError.Conflict(detail: ErrorDetail(code: code, retryable: false, path: nil, message: nil))
            #expect(error.gitWords != nil)
            #expect(!String(localized: error.headline).contains("git."))
        }
        let other = FerryError.Conflict(
            detail: ErrorDetail(code: "files.exists", retryable: false, path: nil, message: nil))
        #expect(other.gitWords == nil)
    }

    @Test("A notice about a repository names it, and Review opens it")
    func notice() throws {
        let record = NoticeRecord(
            id: 1, kind: .repoAttention, identifier: "repo_attention.repo:7", syncId: nil, syncName: nil, runId: nil,
            connectionId: nil, vaultId: nil, detail: GitCode.conflict, count: 1, raisedMs: 0, repoId: 7,
            repoName: "notes")
        let notice = NoticeWords.notice(for: record)
        #expect(notice.title.contains("notes"))
        #expect(notice.category.action == .review)
        #expect(
            NoticeResponse.response(action: NoticeAction.review.rawValue, userInfo: notice.userInfo)
                == .go(.repository(7)))
    }

    @Test("What the core keeps as the reason for attention becomes a state the screens know")
    func attention() {
        #expect(GitRepository.Attention(code: GitCode.rewritten) == .conflict(GitConflict(reason: GitCode.rewritten)))
        #expect(GitRepository.Attention(code: "store.auth") == .signIn)
        #expect(GitRepository.Attention(code: "git.state.rebase") == nil)
        #expect(GitRepository.Attention(code: "store.unreachable") == .failed("store.unreachable"))
    }
}

@Suite("Git: the session")
@MainActor
struct GitSessionTests {
    @Test("A folder deep in a repository finds it, and one outside does not")
    func places() async throws {
        let git = await makeSession()
        #expect(git.repositories.count == 3)
        #expect(git.known(ItemPlace(locationId: 21, path: "Sources"))?.path == "Sources")
        await git.look(at: ItemPlace(locationId: 1, path: "Photos"))
        #expect(git.known(ItemPlace(locationId: 1, path: "Photos")) == nil)
    }

    @Test("Sync commits, pushes and says what it did; again, there is nothing to do")
    func sync() async throws {
        let git = await makeSession()
        #expect(git.repository(1)?.changed == 3)
        await git.sync(1)
        #expect(git.repository(1)?.changed == 0)
        #expect(git.repository(1)?.ahead == 0)
        #expect(git.notices[1] == GitWords.ending(.done(committed: 3, pulled: 0, pushed: 1)))
        #expect(git.sheet == nil, "success is quiet")
        await git.sync(1)
        #expect(git.notices[1] == String(localized: "Up to date"))
    }

    @Test("A conflict opens the way out, and pushing to a new branch ends it")
    func conflict() async throws {
        let git = await makeSession()
        await git.sync(2)
        #expect(git.sheet?.repositoryId == 2)
        #expect(git.sheet?.path == [.conflict])
        #expect(git.repository(2)?.attention == .conflict(GitConflict(files: ["Harbors/Portree.md"])))
        #expect(git.repository(2)?.ahead == 1, "the commit is still here")
        try await git.core.gitPushToNewBranch(id: 2, name: "mine")
        await git.refresh(2)
        #expect(git.repository(2)?.needsAttention == false)
        #expect(git.repository(2)?.branch == "mine")
    }

    @Test("What another tool left unfinished is shown and not synced")
    func unusual() async {
        let git = await makeSession()
        await git.sync(3)
        #expect(git.sheet?.repositoryId == 3)
        #expect(git.repository(3)?.lastSyncMs == nil)
    }

    @Test("A sync that is stopped says so and pushes nothing")
    func stop() async throws {
        let core = makeCore()
        core.git.pace.withLock { $0 = .milliseconds(50) }
        let git = GitSession(core: core)
        git.noticeTime = .seconds(60)
        await git.start()
        async let done: Void = git.sync(1)
        try await Task.sleep(for: .milliseconds(60))
        #expect(git.isSyncing(1))
        git.stop(1)
        await done
        #expect(git.notices[1] == String(localized: "Stopped"))
        #expect(git.repository(1)?.changed == 3)
    }
}

@Suite("Git: changes and history")
@MainActor
struct GitChangesTests {
    @Test("Staging one file commits that one; with nothing staged, everything is committed")
    func commit() async throws {
        let git = await makeSession()
        let model = ChangesModel(repositoryId: 1, git: git)
        #expect(!model.commitsAll, "one sample file is staged")
        #expect(!model.canCommit, "a commit needs a message")
        model.message = "  Say it better  "
        await model.commit()
        #expect(model.message.isEmpty)
        #expect(model.status.staged.isEmpty)
        #expect(model.status.unstaged.map(\.path) == ["README.md", "Winter hours.md"])
        #expect(try await git.core.gitHistory(id: 1, after: nil, limit: 1).commits.first?.summary == "Say it better")
        #expect(model.commitsAll)
        model.message = "The rest"
        await model.commit()
        #expect(model.status.isClean)
        #expect(git.repository(1)?.ahead == 2)
    }

    @Test("Without a name and email they are asked for once, and the commit goes on")
    func identity() async throws {
        let git = await makeSession()
        try await git.core.gitHubSignOut()
        await git.refresh(1)
        let model = ChangesModel(repositoryId: 1, git: git)
        model.message = "Mine"
        await model.commit()
        #expect(git.problem == nil)
        let ask = try #require(git.identityAsk)
        #expect(model.message == "Mine")
        await git.answer(ask, name: "Sam Example", email: " ")
        let again = try #require(git.identityAsk, "a name alone is not enough")
        await git.answer(again, name: "Sam Example", email: "sam@example.invalid")
        #expect(git.identityAsk == nil)
        #expect(model.message.isEmpty)
        #expect(try await git.core.gitHistory(id: 1, after: nil, limit: 1).commits.first?.summary == "Mine")
        // Known from now on, for the Sync button too.
        await git.sync(1)
        #expect(git.identityAsk == nil && git.problem == nil)
    }

    @Test("A message is kept while the person looks elsewhere")
    func messageKept() async {
        let git = await makeSession()
        ChangesModel(repositoryId: 1, git: git).message = "Half a sen"
        #expect(ChangesModel(repositoryId: 1, git: git).message == "Half a sen")
        #expect(ChangesModel(repositoryId: 2, git: git).message.isEmpty)
    }

    @Test("A discarded file goes back to the last commit, and can be put back")
    func discard() async throws {
        let git = await makeSession()
        let model = ChangesModel(repositoryId: 1, git: git)
        let new = try #require(model.status.unstaged.first { $0.path == "Winter hours.md" })
        await model.discard([new])
        #expect(!model.status.unstaged.contains(new))
        let kept = try #require(model.discarded.first)
        #expect(kept.files == ["Winter hours.md"])
        await model.restore(kept)
        #expect(model.status.unstaged.contains { $0.path == "Winter hours.md" })
        #expect(model.discarded.isEmpty)
    }

    @Test("History is read a page at a time, with no commit twice")
    func history() async {
        let git = await makeSession()
        let model = HistoryModel(repositoryId: 1, core: git.core, pageSize: 2)
        await model.load()
        #expect(model.commits.count == 2)
        #expect(model.hasMore)
        await model.more(after: model.commits[1])
        #expect(model.commits.count == 3)
        #expect(!model.hasMore)
        #expect(Set(model.commits.map(\.id)).count == 3)
    }

    @Test("Switching is refused while files would be lost, in words")
    func switching() async {
        let git = await makeSession()
        await git.attempt("Could not switch", on: 1) { try await git.core.gitSwitchBranch(id: 1, name: "week-view") }
        #expect(git.problem?.error?.code == GitCode.changesInTheWay)
        #expect(git.repository(1)?.branch == "main")
    }
}

@Suite("Git: adding a repository and GitHub")
@MainActor
struct GitAddTests {
    @Test("One tap clones a repository of the account")
    func clone() async throws {
        let core = makeCore()
        let model = AddRepositoryModel(core: core)
        await model.list()
        #expect(model.repositories.count == 20)
        await model.more(after: try #require(model.repositories.last))
        #expect(model.repositories.count == 35)
        #expect(!model.hasTyped)
        await model.clone(try #require(model.repositories.first { $0.name == "timetable" }))
        #expect(model.cloned?.gitHubName == "sam-example/timetable")
        #expect(try await core.locations().contains { $0.name == "timetable" })
    }

    @Test("A search asks for what was typed last")
    func search() async {
        let model = AddRepositoryModel(core: makeCore())
        model.query = "NOTES"
        await model.list()
        #expect(model.repositories.map(\.name) == ["harbor-notes"])
    }

    @Test("An address with a wrong token says so, keeps what was typed, and works with the right one")
    func address() async {
        let model = AddRepositoryModel(core: makeCore())
        model.address = "git.example.com/sam/private.git"
        #expect(model.hasTyped)
        model.user = "sam"
        model.token = PreviewGit.refusedToken
        await model.cloneAddress(signedIn: false)
        #expect(model.problem?.error?.kind() == .auth)
        #expect(model.cloned == nil)
        #expect(model.address == "git.example.com/sam/private.git")
        model.token = "right"
        await model.cloneAddress(signedIn: false)
        #expect(model.cloned?.name == "private")
        #expect(model.token.isEmpty, "the token is dropped once used")
    }

    @Test("A canceled clone leaves nothing and is no error")
    func cancel() async throws {
        let core = makeCore()
        core.git.pace.withLock { $0 = .milliseconds(5) }
        let before = try await core.locations().count
        let model = AddRepositoryModel(core: core)
        await model.list()
        let large = try #require(model.repositories.first { $0.name == "charts" })
        async let done: Void = model.clone(large)
        while model.cloning?.progress == nil { try await Task.sleep(for: .milliseconds(5)) }
        #expect(model.hasTyped, "a swipe does not end a clone")
        model.cancel()
        await done
        #expect(model.problem == nil)
        #expect(model.cloned == nil)
        #expect(try await core.locations().count == before)
    }

    @Test("Signing in: a refused token says so, a good one is not kept on screen, a code can be given up")
    func signIn() async {
        let core = makeCore()
        let model = GitHubSignInModel(core: core)
        await model.load()
        #expect(model.ways?.offersCode == true)
        model.token = PreviewGit.refusedToken
        #expect(model.hasTyped)
        await model.useToken()
        #expect(model.problem != nil)
        #expect(model.account == nil)
        model.token = "right"
        await model.useToken()
        #expect(model.account?.login == PreviewGit.login)
        #expect(model.token.isEmpty)

        core.git.pace.withLock { $0 = .milliseconds(20) }
        let code = GitHubSignInModel(core: core)
        async let asked: Void = code.askForCode()
        while code.code == nil { await Task.yield() }
        #expect(code.hasTyped)
        code.cancel()
        await asked
        #expect(code.account == nil)
        #expect(code.problem == nil)
    }

    @Test("A pull request is opened from a branch once, and a second is refused in words")
    func pullRequest() async throws {
        let core = makeCore()
        try await core.gitCreateBranch(id: 1, name: "winter")
        var draft = try await core.gitHubPullRequestDraft(id: 1)
        #expect(draft.head == "winter")
        #expect(draft.base == "main")
        draft.title = "Winter hours"
        let made = try await core.gitHubCreatePullRequest(id: 1, draft)
        #expect(try await core.gitHubPullRequests(id: 1, open: true).first == made)
        await #expect(throws: FerryError.self) { try await core.gitHubCreatePullRequest(id: 1, draft) }
    }

    @Test("Removing a repository takes its location out of Ferry")
    func remove() async throws {
        let git = await makeSession()
        git.open(1)
        try await git.core.removeGitRepository(id: 1)
        await git.reload()
        #expect(git.sheet == nil)
        #expect(git.known(ItemPlace(locationId: 21, path: "")) == nil)
    }

    @Test("A working copy already on the device is added as it is")
    func addExisting() async throws {
        let git = await makeSession()
        await git.look(at: ItemPlace(locationId: 1, path: ""))
        #expect(git.known(ItemPlace(locationId: 1, path: "")) == nil)
        let added = try await git.core.gitAdd(at: ItemPlace(locationId: 1, path: ""))
        await git.reload()
        await git.look(at: ItemPlace(locationId: 1, path: ""))
        #expect(git.known(ItemPlace(locationId: 1, path: "Photos"))?.repositoryId == added.id)
        #expect(git.status(added.id).isClean)
    }
}

@Suite("Git: what another app saved meanwhile")
@MainActor
struct GitGivenBackTests {
    private func giveBack(_ which: String, _ git: GitSession) async throws -> PreviewCore {
        let core = try #require(git.core as? PreviewCore)
        _ = try core.git.change(1) { repository, _ in repository.record.givenBack = PreviewGit.givenBack(which) }
        await git.refresh(1)
        return core
    }

    @Test("One, one beside a newer file, and several are said in the words of SPEC §11.2")
    func words() {
        #expect(GitWords.givenBack([]).isEmpty)
        #expect(
            GitWords.givenBack(PreviewGit.givenBack("one")) == [
                "Another app saved “README.md” while Ferry was changing this folder. Nothing was lost."
            ])
        #expect(
            GitWords.givenBack(PreviewGit.givenBack("beside")) == [
                "Another app saved “notes.md” while Ferry was changing this folder. Nothing was lost.",
                "There was a newer file already, so that version is now “notes (kept by Ferry).md”.",
            ])
        #expect(
            GitWords.givenBack(PreviewGit.givenBack("several")) == [
                "Another app saved 3 files while Ferry was changing this folder. Nothing was lost."
            ])
        #expect(
            GitWords.givenBack(PreviewGit.givenBack("nameless")) == [
                "Ferry found a file that another app saved while Ferry was changing this folder.",
                "Its name was not kept, so it is now “File kept by Ferry”.",
            ])
        #expect(
            GitWords.givenBack(PreviewGit.givenBack("mixed")) == GitWords.givenBack(PreviewGit.givenBack("several")))
        #expect(PreviewGit.givenBack("mixed").map(\.isBeside) == [false, true, false])
    }

    @Test("OK takes away what was on screen, and not a file that came since")
    func dismissal() async throws {
        let git = await makeSession()
        let core = try await giveBack("beside", git)
        let shown = try #require(git.repository(1)?.givenBack)
        let late = GitGivenBack(path: "late.md", nowAt: "late.md", atMs: 1)
        _ = try core.git.change(1) { repository, _ in repository.record.givenBack.append(late) }
        await git.dismissGivenBack(shown, of: 1)
        #expect(git.repository(1)?.givenBack == [late])
        await git.dismissGivenBack([late], of: 1)
        #expect(git.repository(1)?.givenBack.isEmpty == true)
        #expect(git.problem == nil)
    }

    @Test("A newer notice of the same file is not taken away with the older one")
    func newerNotice() async throws {
        let git = await makeSession()
        let core = try await giveBack("nameless", git)
        let shown = try #require(git.repository(1)?.givenBack)
        let again = GitGivenBack(path: "", nowAt: "File kept by Ferry", atMs: shown[0].atMs + 1)
        _ = try core.git.change(1) { repository, _ in repository.record.givenBack = [again] }
        await git.dismissGivenBack(shown, of: 1)
        #expect(git.repository(1)?.givenBack == [again])
    }

    @Test("During a long run it stays, and nothing is reported as wrong")
    func busy() async throws {
        let git = await makeSession()
        let core = try await giveBack("one", git)
        let shown = try #require(git.repository(1)?.givenBack)
        core.git.state.withLock { _ = $0.busy.insert(1) }
        await git.dismissGivenBack(shown, of: 1)
        #expect(git.repository(1)?.givenBack == shown)
        #expect(git.problem == nil)
        core.git.state.withLock { $0.busy = [] }
        await git.dismissGivenBack(shown, of: 1)
        #expect(git.repository(1)?.givenBack.isEmpty == true)
    }
}

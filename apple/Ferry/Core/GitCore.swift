import FerryCore
import Foundation

/// What the git screens ask of the core (SPEC §11).
///
/// Its own protocol, composed into `CoreClient`. `LiveCore+Git.swift` maps
/// it onto the generated `Core`; `PreviewCore+Git.swift` answers from
/// `PreviewGit`, a few repositories in memory.
///
/// Unlike the other halves of the app this one has value types of its own,
/// below: the screens were built while the core's interface was still being
/// written. `LiveCore+Git.swift` is the one place the two meet.
protocol GitCore: Sendable {
    // MARK: Repositories

    func gitRepositories() async throws -> [GitRepository]
    func gitRepository(id: Int64) async throws -> GitRepository
    /// The repository that holds a folder, whichever location it is reached
    /// through, and the folder's path inside it.
    func gitRepository(at place: ItemPlace) async throws -> GitPlace?
    /// Adds a working copy that is already on this device. Its files are
    /// not touched.
    func gitAdd(at place: ItemPlace) async throws -> GitRepository
    /// Begins a clone. Canceled or failed, it leaves nothing behind.
    func gitClone(_ request: GitCloneRequest) async throws -> any GitCloneRun
    /// Takes the repository out of Ferry. No file is touched.
    func removeGitRepository(id: Int64) async throws

    // MARK: Changes

    func gitStatus(id: Int64) async throws -> GitStatus
    func gitStage(id: Int64, paths: [String]) async throws
    func gitUnstage(id: Int64, paths: [String]) async throws
    /// Puts files back as the last commit has them, and deletes new ones.
    /// The discarded versions are kept for a while.
    func gitDiscard(id: Int64, paths: [String]) async throws
    /// What was discarded and is still kept, newest first.
    func gitDiscarded(id: Int64) async throws -> [GitDiscarded]
    func gitRestore(id: Int64, discarded: String) async throws
    @discardableResult
    func gitCommit(id: Int64, message: String) async throws -> GitCommit

    // MARK: History and differences

    func gitHistory(id: Int64, after: String?, limit: UInt32) async throws -> GitHistoryPage
    func gitCommitFiles(id: Int64, commit: String) async throws -> [GitFileChange]
    /// Gets the older commits a shallow clone left out.
    func gitDeepen(id: Int64) async throws
    func gitDiff(id: Int64, path: String, in scope: GitDiffScope) async throws -> GitDiff

    // MARK: Branches

    func gitBranches(id: Int64) async throws -> [GitBranch]
    /// Makes a branch where the current one is, and switches to it.
    func gitCreateBranch(id: Int64, name: String) async throws
    /// Refused with `GitCode.changesInTheWay` when files would be lost.
    func gitSwitchBranch(id: Int64, name: String) async throws

    // MARK: Sync (SPEC §11.2)

    /// The Sync button: fetch, commit, bring the two together, push.
    func gitSync(id: Int64) async throws -> GitSyncOutcome
    /// Stops a sync under way at its next safe point.
    func gitCancelSync(id: Int64) async
    /// The one exit from a conflict: the work goes to a branch of its own.
    func gitPushToNewBranch(id: Int64, name: String) async throws
    /// The person has read which files another app saved meanwhile
    /// (`GitRepository.givenBack`): these, by where they are now. Refused
    /// with `GitCode.busy` during a long run, and then still to be told.
    func gitGivenBackSeen(id: Int64, _ seen: [GitGivenBack]) async throws

    // MARK: A repository's own settings

    func gitUpdate(id: Int64, _ settings: GitRepositorySettings) async throws
    /// The name and address commits here are made with.
    func gitIdentity(id: Int64) async throws -> GitIdentity
    func gitSetCredentials(id: Int64, _ credentials: GitCredentials) async throws

    // MARK: GitHub (SPEC §11.4)

    /// The ways to sign in, and what each asks GitHub for.
    func gitHubSignInInfo() async throws -> GitHubSignInWays
    func gitHubAccount() async throws -> GitHubAccount?
    func gitHubBeginSignIn() async throws -> any GitHubSignInRun
    func gitHubSignIn(token: String) async throws -> GitHubAccount
    func gitHubSignOut() async throws
    func gitHubRepositories(query: String, page: UInt32) async throws -> GitHubRepositoryPage
    func gitHubPullRequests(id: Int64, open: Bool) async throws -> [GitPullRequest]
    func gitHubPullRequest(id: Int64, number: Int64) async throws -> GitPullRequestDetail
    /// A form filled in from the current branch and its last commit.
    func gitHubPullRequestDraft(id: Int64) async throws -> GitPullRequestDraft
    func gitHubCreatePullRequest(id: Int64, _ draft: GitPullRequestDraft) async throws -> GitPullRequest

    /// A repository's ID each time something about it may have changed.
    func gitChanges() -> AsyncStream<Int64>
}

/// Codes the core gives for what the git screens treat specially.
enum GitCode {
    static let changesInTheWay = "git.switch.changes"
    static let conflict = "git.conflict"
    static let conflictMerges = "git.conflict.merges"
    static let rewritten = "git.remote.rewritten"
    static let identityMissing = "git.identity.missing"
    static let busy = "git.busy"
}

/// A file another app saved while Ferry was changing the repository's
/// folder, which Ferry kept (SPEC §11.2). Both paths are only ever shown:
/// neither is opened from here.
struct GitGivenBack: Equatable, Hashable, Sendable {
    /// Where it was; empty when an earlier version of Ferry kept the file
    /// and not its name.
    var path: String
    /// Where it is now: `path`, or a name beside a newer file.
    var nowAt: String
    var atMs: Int64

    var isNameless: Bool { path.isEmpty }
    /// Beside a newer file, under another name.
    var isBeside: Bool { !isNameless && nowAt != path }
}

/// Why both sides' commits could not be put together.
struct GitConflict: Equatable, Hashable, Sendable {
    /// `GitCode.conflict`, `.conflictMerges` or `.rewritten`.
    var reason = GitCode.conflict
    /// The files both sides changed. Known when a sync has just ended; a
    /// repository read later has only the reason.
    var files: [String] = []
}

/// When a repository syncs by itself (SPEC §11.3).
enum GitAutoSync: Equatable, Hashable, Sendable {
    case off
    case onChange(seconds: UInt32)
    case every(minutes: UInt32)
    case daily(hour: UInt8, minute: UInt8)

    /// Each sync that finds a change is a commit, so not after every key.
    static let afterChanges = GitAutoSync.onChange(seconds: 30)

    var isOnChange: Bool {
        if case .onChange = self { return true }
        return false
    }
}

/// What can be changed about one repository. `nil`: as in Settings.
struct GitRepositorySettings: Equatable, Sendable {
    var autoSync: GitAutoSync
    var authorName: String?
    var authorEmail: String?
    var commitMessage: String?
}

/// Who commits are made as; `nil` where nothing is known.
struct GitIdentity: Equatable, Sendable {
    var name: String?
    var email: String?
}

/// Versions of files that were discarded and can be put back.
struct GitDiscarded: Identifiable, Equatable, Sendable {
    var id: String
    var timeMs: Int64
    var files: [String]
}

struct GitRepository: Identifiable, Equatable, Hashable, Sendable {
    /// What a repository is in when the Sync button can do nothing for it.
    enum Unusual: String, Equatable, Hashable, Sendable {
        /// Left half-finished by another tool.
        case rebase, merge, other
        /// On a commit and not on a branch.
        case detached
    }

    /// Why a repository waits for the person.
    enum Attention: Equatable, Hashable, Sendable {
        /// Both have new commits that do not fit together.
        case conflict(GitConflict)
        case signIn
        /// Something else, by its code.
        case failed(String)

        /// From the code the core keeps with the repository. `nil` for a
        /// state left by another tool, which the repository's own state says.
        init?(code: String) {
            switch code {
            case GitCode.conflict, GitCode.conflictMerges, GitCode.rewritten:
                self = .conflict(GitConflict(reason: code))
            case "store.auth", "git.auth", "github.token.refused", "github.account.missing": self = .signIn
            case _ where code.hasPrefix("git.state."): return nil
            default: self = .failed(code)
            }
        }
    }

    var id: Int64
    var locationId: Int64
    var name: String
    var remote: String
    /// The repository's page, on GitHub only.
    var webAddress: URL?
    /// "owner/name", on GitHub only.
    var gitHubName: String?
    /// The branch, or the short ID of a commit when there is none.
    var branch: String
    var defaultBranch: String
    var hasUpstream = true
    var ahead = 0
    var behind = 0
    var changed = 0
    var conflicted = 0
    var unusual: Unusual?
    var attention: Attention?
    /// Why Sync would refuse, by its code.
    var blocked: String?
    var autoSync = GitAutoSync.off
    var shallow = false
    var syncing = false
    var lastSyncMs: Int64?
    var authorName: String?
    var authorEmail: String?
    var commitMessage: String?
    /// What another app saved meanwhile, until the person has read it.
    var givenBack: [GitGivenBack] = []

    var settings: GitRepositorySettings {
        GitRepositorySettings(
            autoSync: autoSync, authorName: authorName, authorEmail: authorEmail, commitMessage: commitMessage)
    }

    var isOnGitHub: Bool { gitHubName != nil }
    var needsAttention: Bool { attention != nil || unusual != nil || conflicted > 0 }
}

/// A folder inside a repository.
struct GitPlace: Equatable, Sendable {
    var repositoryId: Int64
    /// "" for the repository's top.
    var path: String
}

enum GitCredentials: Equatable, Sendable {
    /// Nothing: a repository anyone may read.
    case none
    case gitHub
    case token(user: String, token: String)
}

struct GitCloneRequest: Equatable, Sendable {
    var address: String
    var name: String
    /// Where the new folder is made. `nil`: `Repositories` in Ferry's own folder.
    var parent: ItemPlace?
    /// Only the latest commits.
    var shallow: Bool
    var credentials: GitCredentials
    /// The server's own certificate, once the person has accepted it.
    var certificate: String?
}

struct GitCloneProgress: Equatable, Sendable {
    var done: UInt64
    var total: UInt64
    var bytes: UInt64

    var fraction: Double? { total > 0 ? min(1, Double(done) / Double(total)) : nil }
}

protocol GitCloneRun: Sendable {
    func progress() -> AsyncStream<GitCloneProgress>
    func cancel()
    func wait() async throws -> GitRepository
}

struct GitFileChange: Identifiable, Equatable, Hashable, Sendable {
    enum Kind: String, Equatable, Hashable, Sendable {
        case added, modified, deleted, renamed, conflicted
    }

    var path: String
    var oldPath: String?
    var kind: Kind
    var added: Int?
    var removed: Int?

    var id: String { path }
}

struct GitStatus: Equatable, Sendable {
    var staged: [GitFileChange] = []
    var unstaged: [GitFileChange] = []

    var isClean: Bool { staged.isEmpty && unstaged.isEmpty }
    /// How many files, one changed in both halves counted once.
    var count: Int { Set(staged.map(\.path)).union(unstaged.map(\.path)).count }
}

struct GitCommit: Identifiable, Equatable, Hashable, Sendable {
    var id: String
    var summary: String
    var body: String
    var author: String
    var email: String
    var timeMs: Int64
    var pushed: Bool

    var shortId: String { String(id.prefix(7)) }
}

struct GitHistoryPage: Equatable, Sendable {
    var commits: [GitCommit]
    /// Pass as `after` for the next page.
    var next: String?
    /// The oldest commit here is where a shallow clone was cut off.
    var cutOff = false
}

enum GitDiffScope: Equatable, Hashable, Sendable {
    case unstaged
    case staged
    case commit(String)
    case pullRequest(Int64)
}

struct GitDiff: Equatable, Sendable {
    enum Content: Equatable, Sendable {
        case lines([GitHunk])
        /// Not text: a picture, an archive.
        case binary
        case tooLarge
    }

    var content: Content
}

struct GitHunk: Equatable, Sendable {
    var lines: [GitLine]
    /// The function or heading the hunk is in, when git knows.
    var heading: String?
}

struct GitLine: Equatable, Sendable {
    enum Kind: Equatable, Sendable { case same, added, removed }

    var kind: Kind
    var old: Int?
    var new: Int?
    var text: String
}

struct GitBranch: Identifiable, Equatable, Hashable, Sendable {
    var name: String
    var isRemote: Bool
    var isCurrent: Bool
    var lastCommitMs: Int64?

    var id: String { (isRemote ? "remote:" : "local:") + name }
}

enum GitSyncOutcome: Equatable, Sendable {
    /// What was done; all zero when there was nothing to do.
    case done(committed: Int, pulled: Int, pushed: Int)
    /// Nothing was pushed and nothing was lost.
    case conflict(GitConflict)
    case needsSignIn
    case unusual
    case stopped
}

struct GitHubAccount: Equatable, Sendable {
    var id: Int64
    var login: String
    var name: String?
    /// The no-reply address commits are made with when Settings has none.
    var commitEmail: String?
    /// GitHub no longer accepts the sign-in.
    var expired = false
}

/// The ways to sign in to GitHub (SPEC §11.4).
struct GitHubSignInWays: Equatable, Sendable {
    /// Something GitHub is asked for, and why.
    struct Permission: Identifiable, Equatable, Sendable {
        var name: String
        var reason: String
        var id: String { name }
    }

    /// Whether this build can sign in with a code: it needs a client ID.
    var offersCode: Bool
    var codePermissions: [Permission]
    var tokenPermissions: [Permission]
    /// GitHub's page for making a token.
    var tokenPage: URL?
    /// GitHub's page for taking the permission back.
    var revokePage: URL?
}

struct GitHubCode: Equatable, Sendable {
    var code: String
    var address: URL?
    var expiresMs: Int64
}

protocol GitHubSignInRun: Sendable {
    var code: GitHubCode { get }
    func cancel()
    /// Ends when the code was approved, refused or too old.
    func wait() async throws -> GitHubAccount
}

struct GitHubRepository: Identifiable, Equatable, Hashable, Sendable {
    var fullName: String
    var summary: String?
    var address: String
    var isPrivate: Bool
    var isFork: Bool
    var updatedMs: Int64?
    /// In KB, as GitHub counts it.
    var sizeKB: UInt64?

    var id: String { fullName }
    var name: String { fullName.split(separator: "/").last.map(String.init) ?? fullName }
}

struct GitHubRepositoryPage: Equatable, Sendable {
    var repositories: [GitHubRepository]
    var next: UInt32?
}

struct GitPullRequest: Identifiable, Equatable, Hashable, Sendable {
    enum State: Equatable, Hashable, Sendable { case open, draft, merged, closed }

    var number: Int64
    var title: String
    var author: String
    var state: State
    var updatedMs: Int64
    var head: String
    var base: String
    var webAddress: URL?

    var id: Int64 { number }
}

struct GitPullRequestDetail: Equatable, Sendable {
    struct Comment: Identifiable, Equatable, Sendable {
        var id: Int64
        var author: String
        var body: String
        var timeMs: Int64
        /// The file a review comment is about.
        var path: String?
    }

    struct Check: Identifiable, Equatable, Sendable {
        enum State: Equatable, Sendable { case passed, failed, running, skipped }

        var name: String
        var state: State
        var webAddress: URL?

        var id: String { name }
    }

    var request: GitPullRequest
    var body: String
    var comments: [Comment]
    var checks: [Check]
    var files: [GitFileChange]
    /// The token may not read checks.
    var checksUnavailable = false
    /// There are more comments or files than these.
    var truncated = false
}

struct GitPullRequestDraft: Equatable, Sendable {
    var title: String
    var body: String
    var head: String
    var base: String
    var isDraft: Bool
}

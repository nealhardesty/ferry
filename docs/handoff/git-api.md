# git-api: what the apps call about git and GitHub

Owner: `git-core`. Reader: `git-app`, and whoever does the Android screens. The Rust documentation in
`core/crates/ferry-ffi/src/git/` is the full text; this is the map. **Later changes only add.**
Every call does its work.

## In one minute

- A repository is a row (`RepoRecord`) over a location (`location_id`). Browse, the editor and an
  ordinary sync use the location as they use any other.
- Everything that talks to a server and changes the repository returns a `RepoRun` at once: `cancel()`,
  and `wait()` for a `RepoRunReport`. A clone returns a `RepoCloneRun` whose `wait()` gives the
  `RepoRecord`. The rest are ordinary async calls and touch the device only, but for GitHub.
- **A conflict is a result, not an error**: `report.result == Conflict`, with `conflict_reason` (a code
  with words) and `conflict_files`. Offer `repo_push_to_new_branch`, and after it
  `repo_open_pull_request` when `can_open_pull_request`. Nothing was pushed and nothing was lost.
- What stops a run is an error with a code. Kinds to treat specially: `Auth` (offer to sign in),
  `Unreachable` (waiting, not failed), `Cancelled` (say nothing). `store.tls.untrusted`: show the
  certificate (`fetch_certificate`) and offer to trust it: `pinned_certificate` of the clone request,
  or `set_repo_certificate`.
- Every code has words: `error_words(code)`.
- `RepoRecord.attention` is the code of why a repository waits for a person; `None` when it does not.

## Signing in with a code is offered by default

Ferry's GitHub OAuth app exists and its public client ID is compiled in, so
`github_sign_in_info().code_available` is **true** in an ordinary build. Built with
`FERRY_GITHUB_CLIENT_ID=` (set to nothing) it is false and `github_begin_sign_in` answers
`github.client.missing`: hide that way in and leave the token. Preview both.

**Show `github_sign_in_info().scopes[].reason` before sending anyone to GitHub.** The one scope is
`repo`, and it is broad: read and write access to *all* the user's repositories, private ones too.
GitHub offers nothing narrower for this kind of sign-in. The reason text says that and names the way
round it, a fine-grained token (`token_permissions`, `token_url`). `revoke_url` is where the permission
is taken back.

The flow: `github_begin_sign_in()` gives a `GitHubSignIn`; show `user_code()`, open `url()`, call
`wait()`. It returns the `AccountRecord`, already saved. `cancel()` stops waiting.

## Calls

All on `Core`.

| Call | Answers | What it does |
|---|---|---|
| `repos()` | `Vec<RepoRecord>` | Every repository, by name. A short list: not paged. |
| `repo(id: i64)` | `RepoRecord` | One repository. |
| `repo_at(location_id: i64, path: String)` | `Option<RepoPlace>` | The repository that holds a folder, whichever location it is reached through, and the folder's path inside it. `None`: it is in none. |
| `find_repos(location_id: i64, path: String)` | `Vec<FoundRepo>` | Looks for working copies in a folder of a device location, four folders deep at most, for the user to choose from. |
| `add_repo(location_id: i64, path: String, sign_in: RepoSignIn)` | `RepoRecord` | Opens a working copy that is already there. Its files are not touched. |
| `clone_repo(request: RepoCloneRequest)` (not async) | `Arc<RepoCloneRun>` | Begins a clone. Canceled or failed, it leaves nothing behind. Progress is `Event::RepoProgress` with the run's `id()`. |
| `remove_repo(id: i64)` | `()` | Takes a repository out of Ferry. **No file is touched.** Its own token is deleted. |
| `update_repo(id: i64, settings: RepoSettings)` | `RepoRecord` | Changes a repository's name, auto-sync, identity and message template. |
| `set_repo_sign_in(id: i64, sign_in: RepoSignIn)` | `RepoRecord` | Changes how a repository signs in. |
| `set_repo_certificate(id: i64, fingerprint: Option<String>)` | `RepoRecord` | Trusts exactly this server certificate (64 hex digits), or with `None` the usual authorities again (SPEC §8.7). |
| `set_repo_remote(id: i64, url: String)` | `RepoRecord` | Changes the remote's address, or gives a repository its first one. |
| `repo_identity(id: i64)` | `RepoIdentity` | Who commits in this repository are made as, and where that comes from. |
| `repo_status(id: i64)` | `RepoStatus` | Where a repository stands. Reads the device, never the network. Finishes a switch that was cut off first, unless another git is at work in the repository or has begun something (SPEC §11.2). |
| `repo_given_back_seen(id: i64, files: Vec<RepoGivenBack>)` | nothing | The person has read about files that were given back (`RepoStatus.given_back`, each a `RepoGivenBack { path, now_at, at_ms }`; an empty `path`: its name is not known). Give back those that were shown; one that came since is still told, also one of the same path. `git.busy` while a run is under way: keep showing it. The words are in SPEC §11.2. |
| `repo_changes(id: i64, offset: u32, limit: u32)` | `RepoChangePage` | The files that differ from the last commit, by path. |
| `repo_marks(location_id: i64, path: String)` | `Option<RepoFolderMarks>` | What Browse shows for a folder: the branch and the items' git marks. `None`: the folder is in no repository. |
| `repo_stage(id: i64, paths: Vec<String>)` | `()` | Stages files, or everything below folders. An empty list: all. |
| `repo_unstage(id: i64, paths: Vec<String>)` | `()` | Unstages files, or everything below folders. An empty list: all. The files themselves are not touched. |
| `repo_discard_preview(id: i64, paths: Vec<String>)` | `RepoDiscardPreview` | What `repo_discard` would lose. Say it, then ask. |
| `repo_discard(id: i64, paths: Vec<String>)` | `Option<RepoDiscarded>` | Puts files back as the last commit has them, and removes new ones. What is discarded is kept in the repository first, for the number of days Settings gives a trash, and `repo_restore_discarded` brings it back. `None`: nothing needed keeping. An empty list is refused with `git.discard.nothing`. |
| `repo_discarded(id: i64)` | `Vec<RepoDiscarded>` | What was discarded and is still kept, newest first. |
| `repo_restore_discarded(id: i64, discarded: String)` | `Vec<String>` | Puts discarded versions back, and returns the files written. Where a file has changed since, its present version is kept as discarded first, so nothing is lost either way. |
| `repo_commit(id: i64, message: String)` | `RepoCommit` | Commits what is staged. Refused with `git.commit.nothing` when nothing is, and with `git.identity.missing` when no author is known. |
| `repo_history(id: i64, request: RepoHistoryRequest)` | `RepoHistoryPage` | A page of history, newest first. |
| `repo_diff_files(id: i64, scope: RepoDiffScope)` | `RepoDiffFiles` | The files that differ between two versions, with counts of lines. |
| `repo_file_diff(id: i64, scope: RepoDiffScope, path: String, context: u32)` | `RepoFileDiff` | The difference in one file, with `context` unchanged lines around each change. |
| `repo_branches(id: i64, offset: u32, limit: u32)` | `RepoBranchPage` | The branches: the current one, local ones, then those only the remote has, as last fetched. |
| `repo_create_branch(id: i64, name: String, from: Option<String>, switch_to: bool)` | `()` | Makes a branch where `from` is (a branch or a commit; `None`: where the current one is), and switches to it when asked. |
| `repo_switch_branch(id: i64, name: String)` | `()` | Switches to a branch, taking uncommitted changes along. Refused with `git.switch.changes`, and nothing touched, when a changed or unknown file is in the way; the error names the first. |
| `repo_sync(id: i64, message: Option<String>)` (not async) | `Arc<RepoRun>` | The Sync button (SPEC §11.2): fetch, commit what changed, bring the two sides together, push. Never a force push. `message` replaces the template for this once. |
| `repo_fetch(id: i64)` (not async) | `Arc<RepoRun>` | Asks the remote what is new. Changes no branch and no file. |
| `repo_pull(id: i64, mode: RepoPullMode)` (not async) | `Arc<RepoRun>` | Fetches and brings the branch up to date. Refused with `git.pull.changes` while a changed file is in the way. |
| `repo_push(id: i64)` (not async) | `Arc<RepoRun>` | Sends the branch's commits; the first time, the branch is made on the remote and followed from then on. Refused with `git.push.behind` when the remote has commits the branch does not. |
| `repo_deepen(id: i64, commits: Option<u32>)` (not async) | `Arc<RepoRun>` | Gets this many older commits of a shallow clone; `None`: all. |
| `repo_push_to_new_branch(id: i64, name: Option<String>)` (not async) | `Arc<RepoRun>` | The exit from a conflict (SPEC §11.2): the work goes to a new branch, which is pushed and checked out, and the branch it was on follows the remote again. `None`: a name is made from the device and the date. Then offer `repo_open_pull_request` when the report says it can. |
| `github_sign_in_info()` (not async) | `GitHubSignInInfo` | The ways to sign in, and what each asks for and why. |
| `github_begin_sign_in()` | `Arc<GitHubSignIn>` | Asks GitHub for a code. Show it with its address, then `wait`. `Unsupported`, code `github.client.missing`, in a build without a client ID. |
| `github_sign_in_with_token(token: String)` | `AccountRecord` | Signs in with a pasted token, after asking GitHub whose it is. The same person signing in again replaces the token they had. |
| `github_repositories(account_id: i64, query: Option<String>, page: u32)` | `GitHubRepositoryPage` | The account's repositories, last pushed first; with `query`, those whose name holds it. Pages count from 1. |
| `repo_pull_requests(id: i64, filter: PullRequestFilter, page: u32)` | `PullRequestPage` | A repository's pull requests, last changed first. Pages count from 1. `Unsupported`, code `github.not-github`, for a remote elsewhere. |
| `repo_pull_request(id: i64, number: i64)` | `PullRequestDetail` | One pull request with its description and checks. |
| `repo_pull_request_comments(id: i64, number: i64)` | `PullRequestComments` | Its comments, oldest first. |
| `repo_pull_request_files(id: i64, number: i64, page: u32)` | `PullRequestFilePage` | The files it changes. Pages count from 1. |
| `repo_pull_request_draft(id: i64)` | `PullRequestDraft` | A filled-in form for a pull request from the current branch: the last commit's message, into the remote's default branch. |
| `repo_open_pull_request(id: i64, draft: PullRequestDraft)` | `PullRequest` | Opens a pull request. |

An empty list of paths means *all* for stage and unstage, and is refused for discard.

## Events

| Event | When | What to do |
|---|---|---|
| `RepoProgress { job, repo_id, progress }` | A clone or a run got further; ten a second at most. `job` is the handle's `id()` | Draw it |
| `RepoChanged { repo_id }` | Files, commits, the branch or the last result may have changed, whoever did it | Read `repo_status` again, and `repo` |
| `DefinitionsChanged { what: Repositories }` | One was added, changed or removed | Read `repos` again |
| `NoticesWaiting` | As before. A notice of the new kind `RepoAttention` carries `repo_id`, `repo_name` and the code in `detail` | Take the notices; the button is Review |

New cases of existing enums, which an exhaustive `switch` or `when` must handle: `Event.repoProgress`,
`Event.repoChanged`, `Definition.repositories`, `NoticeKind.repoAttention`.

New fields: `AccountRecord.commit_email`, `NoticeRecord.repo_id` and `repo_name`. All have defaults.

## Discarding

`repo_discard_preview` says what would be lost, for the question. What is discarded is kept in the
repository for `kept_days` and comes back with `repo_restore_discarded`: the question can say so.

## Browse

`repo_marks(location_id, path)` gives the branch for the title bar and a mark for each item that has
one, whichever location the folder was reached through. `None`: draw nothing.

## Codes

| Code | Words |
|---|---|
| `git.auth` | The server did not accept the sign-in. Sign in again, or check the token. |
| `git.busy` | Another program is using this repository. Try again shortly. |
| `git.names.same` | Two names in this repository differ only in upper and lower case, and this device can keep only one of them. Change it on a computer. |
| `git.remote.other` | This branch belongs to another server than the one Ferry syncs with. Switch to another branch. |
| `git.remote.missing` | This repository has no server to sync with. |
| `git.remote.ssh` | The server's address is for SSH. Ferry works with addresses that begin with https://. |
| `git.remote.invalid` | That is not an address Ferry can use. It must begin with https://. |
| `git.remote.not-found` | There is no such repository, or this sign-in may not see it. |
| `git.remote.refused` | The server refused the request. |
| `git.remote.rewritten` | The history on the server was replaced. Your commits are safe here and were not pushed. |
| `git.remote.odd-answer` | The server's answer was not what a git server sends. |
| `git.redirect` | The server sent Ferry to a different server. Use that server's address instead. |
| `git.clone.exists` | Something with that name is already there. |
| `git.repo.exists` | Ferry already has this repository. |
| `git.repo.missing` | The repository's folder is not there. |
| `git.open.not-a-repository` | This folder is not a git repository. |
| `git.open.unsupported` | This repository uses a feature of git that Ferry does not support. |
| `git.state.merge` | A merge was left unfinished by another app. Finish it there first. |
| `git.state.rebase` | A rebase was left unfinished by another app. Finish it there first. |
| `git.state.other` | Another app left something unfinished in this repository. Finish it there first. |
| `git.state.detached` | The repository is on a commit and not on a branch. Switch to a branch first. |
| `git.state.conflicts` | Files in this repository are still in conflict. Settle them first. |
| `git.conflict` | You and someone else changed the same files. Nothing was pushed, and your commits are safe. |
| `git.conflict.merges` | Your commits hold a merge, which cannot be moved on top of the server's. Nothing was pushed. |
| `git.switch.changes` | A changed file is in the way. Commit or discard it first. |
| `git.pull.changes` | A changed file is in the way. Commit or discard it first. |
| `git.pull.diverged` | Both you and the server have new commits. |
| `git.push.behind` | The server has commits you do not have yet. Sync first. |
| `git.push.rejected` | The server did not accept the push. The branch may be protected. |
| `git.push.workflow` | GitHub does not let this sign-in change workflow files. Use a token that allows it. |
| `git.upstream.gone` | This branch is no longer on the server. Push it to put it back, or switch to another. |
| `git.remote.emptied` | The server no longer has any branch of this repository. Nothing was sent back, in case the history was removed on purpose. |
| `git.branch.exists` | There is already a branch with that name. |
| `git.branch.invalid` | That name cannot be used for a branch. |
| `git.branch.missing` | There is no such branch or commit. |
| `git.clone.name` | That name cannot be used for a folder. |
| `git.place` | A repository has to be in a folder on this device. |
| `git.commit.too-large` | A file is over 100 MB, and GitHub accepts nothing larger. Ignore it or move it out of the repository, then sync again. |
| `git.commit.nothing` | There is nothing to commit. |
| `git.commit.message` | A commit needs a message. |
| `git.commit.lfs` | A changed file is kept in large-file storage, which Ferry does not support. |
| `git.commit.unreadable` | A changed file could not be read, so nothing was committed. |
| `git.identity.missing` | Git needs a name and an email address for your commits. Add them in Settings. |
| `git.discard.nothing` | Choose the files to discard. |
| `git.discard.missing` | That discarded version is no longer kept. |
| `git.auto-sync.invalid` | That schedule cannot be used. |
| `git.corrupt` | The repository is damaged. |
| `git.internal` | Git could not do that. |
| `github.client.missing` | This build of Ferry cannot sign in with a code. Use a token. |
| `github.sign-in.unavailable` | GitHub did not offer a sign-in code. Use a token instead. |
| `github.sign-in.denied` | GitHub was told not to allow the sign-in. |
| `github.sign-in.expired` | The code is too old. Start again to get a new one. |
| `github.token.refused` | GitHub did not accept the sign-in. Sign in again. |
| `github.account.missing` | Sign in to GitHub first. |
| `github.not-github` | This repository is not on GitHub. |
| `github.not-found` | GitHub has no such thing, or this sign-in may not see it. |
| `github.permission` | This sign-in does not allow that on GitHub. |
| `github.rate-limited` | GitHub is limiting requests. Try again later. |
| `github.pull-request.refused` | GitHub did not accept the pull request. |
| `github.pull-request.exists` | There is already a pull request for this branch. |
| `github.pull-request.nothing` | The branch has nothing new to put in a pull request. |
| `github.unavailable` | GitHub is not answering properly. Try again later. |

## Not finished yet

Nothing in this file: every call does its work. What was tested and how is
in `git-core.md`. Signing in with a code has never been tried against
GitHub itself; the owner has to do that.

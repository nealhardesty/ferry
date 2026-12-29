# Handoff: git-app

Git and GitHub in the iPhone and iPad app (ROADMAP phase 5, SPEC §11). Started 2026-12-28.

## The screens

| Screen | Reached by | Holds |
|---|---|---|
| Add a repository | Add Location › Git Repository | Your GitHub repositories (search; one tap clones), or an address with user name and token. Options: where it goes (`Repositories` in Ferry's own folder), recent history only. Progress with Cancel, then the repository opens in Browse |
| A folder in a repository | Browse | A bar under the path: the branch and how things stand (opens Repository), and the one Sync button. Status icons for changed, new and conflicted files where sync's are |
| Repository | The bar; a sheet with its own stack, the same on iPhone and iPad | Sync, what needs attention, Changes, History, Branches, Pull Requests (GitHub only), its settings |
| Changes | Repository | Message and Commit at the top; staged and not staged; a tap on a file shows its changes; Discard asks once. With nothing staged the button is Commit All |
| A file's changes | Changes, a commit, a pull request | Wrapped lines with numbers and + or − signs, never color alone |
| History, a commit | Repository | Paged; commits not pushed yet are marked |
| Branches | Repository | Switch by a tap; New Branch makes one and switches to it |
| Both changed | A sync that conflicts | The files, and one button: push to a new branch, then the pull request form already filled in (GitHub), or the push alone |
| Pull requests | Repository | Open and closed; one with description, comments, checks, files; New; Open in GitHub |
| Git and GitHub | Settings | The account (code or token), author name and email, commit message |

Success is said in the bar for a few seconds. The only confirmations are Discard and Remove.

## Where it is

- `Core/GitCore.swift` is the app's own idea of git: values and one protocol, part of `CoreClient`. `LiveCore+Git.swift` is the only file that knows the core's types; `PreviewCore+Git.swift` and `PreviewGit.swift` are the stand-in, which keeps real file trees and commits.
- `Features/Git/`: `GitSession` (what is known of every repository, and the runs), `GitHost` (puts it in the environment, outside every sheet), one file a screen.
- `FerryError+GitWords.swift` has words for the core's git and GitHub codes. A code it does not know gets the core's own sentence.
- Browse: `RepositoryBar` in the folder's header; the marks come from `GitSession.mark`, in the slot of the sync marks.
- Automatic sync is the core's. The app watches the folders of repositories that sync after changes (`FolderWatchers`), and asks for the next wake when a schedule changes.
- `Resources/Acknowledgements-libgit2.txt` is libgit2's `COPYING`, unchanged. A unit test fails when the version of libgit2 moves on without it.

## Running and testing it

- Stand-in: `-FerryPreviewCore YES -FerryPreviewScenario git -FerryWelcome skip`, and `-FerryGit 1:changes` (or `history`, `branches`, `conflict`, `requests`, `request`, `new-request`, `settings`, `diff`, `commit`) to open a screen. Repositories 1 (GitHub), 2 (conflicts on Sync), 3 (an unfinished rebase). The token `wrong` is refused. `-FerryGitHubCode NO` is a build with no client ID.
- `FerryTests/GitTests` and `FerryUITests/GitFlowTests` need nothing. `FerryTests/GitLiveTests` and `GitFlowTests.testARealServerFromCloneToSync` need `make git-stores-up`, and skip without it.

## What was surprising

- A static library cannot name the system libraries it needs. libgit2 wants zlib and iconv, so `scripts/bindings/apple.sh` writes them into the generated package.
- iOS offers to save a password the moment a password field leaves the screen with text in it, whatever became of the sign-in. So the address form keeps the same field while it clones, and every form empties the token before it closes.

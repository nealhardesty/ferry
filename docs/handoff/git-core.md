# git-core: git and GitHub in the core

ROADMAP phase 5, the core's half. What it does: SPEC §11. How: ARCHITECTURE
§7.9. Every call the apps make: `git-api.md`.

## What exists

- `core/crates/ferry-git`: working copies, the Sync button, GitHub.
- `core/crates/ferry-ffi/src/git`: the calls, runs and auto-sync (`run.rs`),
  sign-ins and tokens (`state.rs`, `github_calls.rs`).
- `ferry repo`, `ferry github`, `ferry pr`.
- Migration 9: the columns repositories and accounts were missing.
- The Gitea container: `scripts/git`, `mk/git.mk`.

## How to test it

| Command | Needs |
|---|---|
| `make core-test` | `git` |
| `make git-stores-up test-git git-stores-down` | Docker |
| `make test-git-scenarios SCENARIOS=20` | `git`, minutes |
| `make test-git-live` | The internet |

## Not proven

- **Signing in to GitHub with a code** has only met the stand-in
  (`tests/support/github.rs`). So have repositories and pull requests.
- The core's tests here have not run on a phone, or on shared storage on
  Android, where file modes, links and locks behave differently.
- Linux has not built it; CI will be the first.
- Very large repositories: no measurement was made.
- A real power cut. Objects, references and prepared files are flushed; the
  files of a fresh clone are not.

## Known limits

- A server that had branches and has none is left alone (`git.remote.emptied`).
  Only an explicit push (`repo_push`, `ferry repo push`) sends the history
  again.
- A process killed at the wrong moment leaves files in `.git/ferry` (`making`,
  `ready`, `moved-out`, `again-N`). The next change sees to them all, and gives
  back what no commit has.
- 0.8.0 and 0.8.1 could leave an edit in `new`, `out` or `back-N`, with a note
  or without one. Only they made a folder `new`, so all of it that no branch
  and no commit has is given back, always beside the file and never over it. A
  short or empty one may be half-written or somebody's: nobody can tell. The
  other two did not keep the name (`File kept by Ferry`).
- `move.json` that is there and cannot be read, or is damaged, stops every
  change with an error (`git.corrupt` for a damaged one) and nothing is
  replaced: the folder may be half of one commit and half of another, and a
  Sync would commit that. The way out is a new clone, as the app advises. For
  a damaged one (not for one that cannot be read) the edits in `moved-out` are
  copied beside their places first; `waited.json` says which were, so that it
  happens once. If somebody deletes `move.json` by hand after that, the
  originals are given back too: a file too many.
- A move that changes a `.gitattributes`, cut off and finished later, takes a
  text whose every line ends as on Windows, and that is the committed one
  otherwise, for its own.
- exFAT has no rename that refuses to replace a file, so a save in the moment
  between the look and the rename is lost: 4 or 5 of 600 in a test that saved
  at every moment of a switch.
- Every path of the working copy is reached through `spot.rs`, folder by
  folder and through no link, also when a file is staged. `git_status` is
  libgit2's own and follows none. A submodule is staged with
  `git_index_add_bypath`, which goes by the whole path.
- `stamp_at` says "nothing there" only when that is certain. A folder that is
  shut is an error; git's own status calls its files deleted.
- `stage` gives the entries that `git_index_add_bypath` gives. That differs
  from git in one case: a file that the index has as a link keeps its line
  endings, whatever `core.autocrlf` says.
- `Repo::open` follows a link once if the repository folder itself is one, as
  a folder picked on iOS may be. No link is followed after that.
- Memory: restoring a discarded file loads it whole, and nothing limits the
  list of branches a server sends. A file of hundreds of megabytes, or a
  hostile server, could end the app on a phone. Not measured.
- Two names that differ only in case: on a device that ignores case, Sync
  refuses the repository (`git.names.same`).
- A program that keeps a file open while Ferry replaces it, and writes after
  the last look, writes into a file that is gone. The look and the deletion are
  apart (median of 2,000, and the longest, on a busy computer): a Mac 29 µs and
  0.75 ms, Android's app storage 3.5 µs and 0.14 ms, its shared storage 1.7 ms
  and 381 ms. `measure_the_window_after_the_last_look` measures it. A write
  before that look undoes the move.
- Giving a late edit back on a file system without an exchange is a look and a
  rename over the version Ferry put there: a third save between those two would
  be lost. It takes a file held open, a write during the move and another save.

## Missing

- SSH, submodules, LFS upload, stash and a conflict editor (SPEC §11.1).
- Android shows no licence list yet. It has to before an APK that links
  libgit2 is given out. The iPhone app has libgit2's text by hand
  (`Acknowledgements-libgit2.txt`), because `make ios-notices` cannot see it.

## What surprised me

SPEC §27, the rows of 2026-12-29. And: the scratchpad is shared between
agents. Keep scripts in a folder of your own, and read one before running it.

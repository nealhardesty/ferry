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
- A process killed at the wrong moment leaves files in `.git/ferry` (`new`,
  `out`, `back-N`). `new` goes with the next change; the others stay until they
  are written over. They cost space, nothing else.
- Memory: restoring a discarded file loads it whole, and nothing limits the
  list of branches a server sends. A file of hundreds of megabytes, or a
  hostile server, could end the app on a phone. Not measured.
- Two names that differ only in case: on a device that ignores case, Sync
  refuses the repository (`git.names.same`).
- A program that keeps a file open while Ferry replaces it, and writes later,
  writes into the old file.

## Missing

- SSH, submodules, LFS upload, stash and a conflict editor (SPEC §11.1).
- Android shows no licence list yet. It has to before an APK that links
  libgit2 is given out. The iPhone app has libgit2's text by hand
  (`Acknowledgements-libgit2.txt`), because `make ios-notices` cannot see it.

## What surprised me

SPEC §27, the rows of 2026-12-29. And: the scratchpad is shared between
agents. Keep scripts in a folder of your own, and read one before running it.

# AGENTS.md — Overworld Atlas


**Core Directive**: Go Above and Beyond.  You have creative freedom here; use it.  

**Top Level Files**: 
Read these for more information as necessary:
- `README.md` - User facing introduction to the project.  How to get started, etc...
- `Makefile` - All repetitive processes should be automated with `make`
- `SPEC.md` - Everything *about* the project — architecture, protocol, formats,
environment, accounts, commands, and every hard-won fact — is in **`SPEC.md`**. Read it before
changing anything. 

- `ROADMAP.md` - is the source of truth for what does not exist yet; read it before proposing new work.


Note, this is a private project for now.  Releasing directly to `master` is fine when requested.

## Working alongside other agents

Several agents often work in this one checkout at the same time. To stay out of each other's way:

- **Own your paths.** Your brief names the directories you own. Do not edit files outside them.
  If you need a change elsewhere, write it in your handoff file and say so in your report.
- **Shared files have seams.** Add a subcommand as `cmd/atlas/cmd_<name>.go` (registers in
  `init`, see `internal/cli`). Add make targets in `mk/<area>.mk`. Never edit `Makefile` or
  `cmd/atlas/main.go`.
- **Commit only your paths, often:** `git add <your paths> && git commit -m "…" -- <your paths>`.
  Never `git add -A`, never `git commit -a`, never stash, reset, rebase or check out another
  state: the tree is shared. Retry if `index.lock` is held. `go.mod`/`go.sum` may be committed
  by whoever changed them. Do not push; the supervisor pushes.
- **A shared file (`SPEC.md`, `ROADMAP.md`, anything others also edit) is committed by hunk,
  through a private index.** `git commit -- <path>` commits the whole working-tree file, other
  agents' unfinished text included. A commit with no pathspec commits whatever *anyone* has staged
  in the shared index (wave 16 lost two commits' worth of authorship that way). So never leave
  anything staged in the shared index, and commit shared files like this, in one command:
  ```
  I=<your scratch>/index; P=$(git rev-parse HEAD); rm -f "$I"; GIT_INDEX_FILE="$I" git read-tree $P &&
  GIT_INDEX_FILE="$I" git apply --cached my.patch &&   # your hunks only (or GIT_INDEX_FILE="$I" git add <your own files>)
  GIT_INDEX_FILE="$I" git diff --cached --stat $P &&   # read it: only your paths and lines
  C=$(git commit-tree $(GIT_INDEX_FILE="$I" git write-tree) -p $P -m "…") &&
  git update-ref -m "commit: …" HEAD $C $P && git restore --staged -- <the paths you committed>
  ```
  `update-ref … $C $P` refuses if anyone committed since you read `P`: start again from the top.
  (`GIT_INDEX_FILE=… git commit` also works but re-reads every tracked file on this disk, minutes
  during which someone else commits.) The last step only makes the shared index match HEAD for
  those paths again. If the stat shows anything that is not yours, stop. A file only you touch can
  still be committed with `git commit -m "…" -- <your paths>`.
- **Another package failing to build is probably someone mid-edit.** Build and test your own
  packages (`go test ./internal/yours/...`); do not "fix" a neighbour.
- **Facts go in `SPEC.md`**, in the section your work belongs to, tagged as SPEC explains, and
  hard-won ones in §18 with the date. Edit only the sections your brief names. Finished roadmap
  items are marked in `ROADMAP.md` by the supervisor.
- **Leave a handoff** at `docs/handoff/<your-name>.md`: what exists, how to run and test it,
  what is unfinished, what surprised you. Keep it short and true.
- **Never commit anything from a game client or derived from it** (SPEC §16). Tests that need a
  client skip loudly when it is absent (`make rtest`); fixtures in git are synthetic.
- **Report honestly.** A test that was skipped, a number that was not measured, a feature that
  works for one era only: say so plainly.

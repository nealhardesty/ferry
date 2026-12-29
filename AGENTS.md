# AGENTS.md — Ferry


**Core Directive**: Go Above and Beyond.  You have creative freedom here; use it.

**Top Level Files**:
Read these for more information as necessary:
- `README.md` - User facing introduction to the project.  How to get started, etc...
- `Makefile` - All repetitive processes should be automated with `make`.  `make` alone lists
  every target; `make check` is what CI runs.
- `SPEC.md` - What Ferry *does*: behaviour, the exact rule for each case, screens, settings,
  decisions, and every hard-won fact. Read it before changing anything.
- `ARCHITECTURE.md` - How Ferry is *built* and why: crates, the storage interface, the data model,
  the boundary between core and apps, toolchain, testing, release.
- `ROADMAP.md` - is the source of truth for what does not exist yet; read it before proposing new
  work.
- `CONTRIBUTING.md` - Commit messages, the definition of done, how to add a target or a crate.

Ferry is a sync-first file manager for iPhone, iPad and Android: one Rust core (`core/`) under a
SwiftUI app (`apple/`) and a Compose app (`android/`). The core and the iPhone and iPad app are
built; the Android app has begun. ROADMAP §1 says exactly what exists.

Two machines share the work: `apple/`, `core/` and releases on a Mac, `android/` on a Windows PC.
`docs/handoff/two-machines.md` says who owns what and how to ask for a change on the other side.
They share nothing but GitHub: each works on its own branch and merges `master` often.

Note, the repository is public (SPEC decision D-11), so nothing secret ever goes in it.  Releasing
directly to `master` is fine when requested.

## Rules that outrank convenience

- **The engine's nine promises (SPEC §7) are the contract.** Nothing is lost; a first run never
  deletes; guards hold. A change that breaks one is wrong whatever else it achieves.
- **Nothing secret in the repository** (SPEC §25): no credentials, client IDs, signing keys or
  team IDs. `make secrets-check` runs in `make lint`.
- **The platforms stay in step** (the owner's rule, 2026-12-29). A feature is for iPhone, iPad and
  Android, in the same words, and on wide screens as well as narrow ones. They act the same wherever
  that is possible; they need not look the same, and each follows its own system's look. It is not done while one of
  them lacks it, unless SPEC §20.5 says the platform cannot. The commit that
  builds it on one platform adds a row for the other to `docs/handoff/parity.md`, never a silence. Read that page before
  choosing work: what a platform owes usually comes before new features.
- **Nothing derived from another app.** Ferry is written from published specifications. In
  particular, Cryptomator's own libraries (AGPL) are never linked or copied from (SPEC §10.2).
- **Every dependency passes `make core-deny`.** No GPL or AGPL. A new licence is a decision, made
  in `deny.toml` with the reason beside it.
- **Section numbers in the three documents are stable.** Code cites them (`SPEC §6.9`). Add
  sections at the end of their group; never renumber. `make docs-lint` checks every citation.
- **Written for the tools macOS ships:** GNU Make 3.81 and bash 3.2 (SPEC §27).

## Working alongside other agents

Several agents often work in this one checkout at the same time. To stay out of each other's way:

- **Own your paths.** Your brief names the directories you own. Do not edit files outside them.
  If you need a change elsewhere, write it in your handoff file and say so in your report.
- **Shared files have seams.**
  - Make targets go in `mk/<area>.mk`; a new area is a new file. Never edit `Makefile`.
  - A command-line subcommand is its own file, `core/crates/ferry-cli/src/cmd/<name>.rs`,
    registered in the table in `main.rs`.
  - A script is its own file in `scripts/`, and is not finished until a make target calls it.
  - A crate may depend only on the crates ARCHITECTURE §4 allows. `core/tests/tests/architecture.rs`
    enforces the table; changing it is a design change, not a fix.
  - A viewer is one unit and one line in the viewer registry (SPEC §22.1).
- **Commit only your paths, often:** `git add <your paths> && git commit -m "…" -- <your paths>`.
  Never `git add -A`, never `git commit -a`, never stash, reset, rebase or check out another
  state: the tree is shared. Retry if `index.lock` is held. `core/Cargo.toml`/`core/Cargo.lock`
  may be committed by whoever changed them. Do not push; the supervisor pushes.
- **Commit messages follow Conventional Commits** (`feat(engine): follow renames by file ID`).
  The changelog and release notes are generated from them. CONTRIBUTING.md has the form.
- **A shared file (`SPEC.md`, `ARCHITECTURE.md`, `ROADMAP.md`, anything others also edit) is
  committed by hunk, through a private index.** `git commit -- <path>` commits the whole
  working-tree file, other agents' unfinished text included. A commit with no pathspec commits
  whatever *anyone* has staged in the shared index. So never leave anything staged in the shared
  index, and commit shared files like this, in one command:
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
  crates (`cargo test --manifest-path core/Cargo.toml -p ferry-yours`); do not "fix" a neighbour.
- **Facts go in the documents**, in the section your work belongs to: what Ferry does in
  `SPEC.md`, how it is built in `ARCHITECTURE.md`. A claim not yet proven by running code carries
  a `⚠ V-nn` mark and a row in ROADMAP §3. Hard-won facts, the kind learned by running something
  and being surprised, go in SPEC §27 with the date. Edit only the sections your brief names.
  Finished roadmap items are marked in `ROADMAP.md` by the supervisor.
- **Leave a handoff** at `docs/handoff/<your-name>.md`: what exists, how to run and test it,
  what is unfinished, what surprised you. Keep it short and true.
- **Never commit generated files, secrets, or anything from a user's real data** (SPEC §25).
  Tests that need something absent (a container, a sign-in, a device) skip loudly, naming what is
  missing; fixtures in git are synthetic or made for the purpose.
- **Report honestly.** A test that was skipped, a number that was not measured, a feature that
  works on one platform only, a target that was written but never run: say so plainly. A make
  target that cannot work yet fails and names its phase; it never pretends to pass.

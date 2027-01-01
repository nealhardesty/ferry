# Working on Ferry

How to work in this repository. [SPEC.md](SPEC.md) says what to build, [ARCHITECTURE.md](ARCHITECTURE.md) how it is arranged, and [ROADMAP.md](ROADMAP.md) in what order. Agents: read [AGENTS.md](AGENTS.md) as well.

## Start here

```sh
make doctor     # what this machine has and what it is missing
make setup      # installs what can be installed without asking
make check      # lint, then test: exactly what CI runs
make hooks      # optional: checks commit messages before they are made
```

Every task is a make target, and `make` alone lists them. If you find yourself typing a command twice, it wants a target.

## Before you write code

1. **Find the rule.** The behaviour you are about to build is specified in SPEC.md, usually to the level of a table row. If it is not, that is a gap in the specification: fix the document first, in the same change.
2. **Check the phase.** ROADMAP §2 says which phase the work belongs to. A phase does not start until the previous gate is met, and work that is not needed for the current gate goes to the backlog.
3. **Check the promises.** If you are near the sync engine, reread the nine promises in SPEC §7. They are tested after every generated run, and they are the contract.

## Definition of done

A change is finished when:

- [ ] `make check` passes.
- [ ] New behaviour has tests. Engine behaviour has a property, not only examples.
- [ ] The documents are true again: SPEC.md for behaviour, ARCHITECTURE.md for structure. Code that cites a rule cites its section (`// SPEC §6.6`), and `make docs-lint` keeps the citation honest.
- [ ] Anything learned by running code and being surprised is in SPEC §27, with the date.
- [ ] An open question that the change settles is ticked in ROADMAP §3, and its `⚠ V-nn` marks are removed.
- [ ] What a person sees or can do has changed in one app: the other has it too, or has a row in `docs/handoff/parity.md`.
- [ ] A new script or build step has a make target, with a description.
- [ ] Nothing secret and nothing generated is committed. `make secrets-check` is part of `make lint`.
- [ ] What could not be tested is said plainly in the commit or pull request.

## Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org). The changelog, the GitHub Release notes and TestFlight's What to Test note are all generated from them, so a commit message is read by users.

```
type(scope): summary in the imperative, no full stop

Why the change was needed, if the summary does not say. What was not
tested. Which SPEC section it implements.
```

| Type | For | In the changelog as |
|---|---|---|
| `feat` | A new feature | Added |
| `fix` | A bug fix | Fixed |
| `perf`, `refactor` | Faster, or rearranged, with the same behaviour | Changed |
| `docs` | Documents only | Documentation |
| `build`, `ci` | The Makefile, scripts, toolchain, workflows | Build and release |
| `test`, `style`, `chore` | Tests only; formatting; housekeeping | Not listed |

Scopes: `engine`, `store`, `vault`, `ops`, `git`, `serve`, `db`, `ffi`, `cli`, `ios`, `android`, `build`, `docs`.

A change that removes or alters something in the public surface (SPEC §24.3) carries `!` after the scope and a `BREAKING CHANGE:` footer. After 1.0, that is a major version.

## Adding things

| To add | Do this |
|---|---|
| A make target | Put it in `mk/<area>.mk` with a `## description`. Never edit `Makefile`. If it cannot work yet, call `$(call pending,<phase>,<what>)`. No commas in the text: GNU Make splits on them |
| A script | One file in `scripts/`, sourcing `scripts/lib.sh`, written for bash 3.2, called by a target |
| A dependency | Add it to `[workspace.dependencies]` in `core/Cargo.toml`, inherit it in the crate, run `make core-deny core-audit`. A licence that is not already allowed needs a line in `deny.toml` with the reason |
| A crate | Add it under `core/crates/`, add its row to ARCHITECTURE §4 **and** to `core/tests/tests/architecture.rs`. This is a design change |
| A command-line subcommand | `core/crates/ferry-cli/src/cmd/<name>.rs`, named in `cmd/mod.rs` and registered in the table in `main.rs`. Commands and flags are public surface: add the command to SPEC §24.6 |
| A storage backend | Implement the interface in `ferry-store`, declare its abilities honestly, and pass the conformance suite the simulated store defines (ARCHITECTURE §7.7) |
| A viewer | One unit and one line in the platform's viewer registry (SPEC §22.1) |
| A Help page | A Markdown file `handbook-<id>.md` in `apple/Ferry/Features/Handbook/Pages/` (the code still says handbook; a person reads **Help**): a `# Title`, one sentence in italics, then the page. A new page also needs its case in `HandbookTopic` and the count in `SetupHandbookTests`. Android has its own pages in `android/app/src/main/assets/help/`; `make android-help-changes` names those to look at again. Describe only what is built; mark the rest "Not available yet" (SPEC §22.5). Use the words in README, "Words Ferry uses" |
| Text a person reads | One plain word per thing: the glossary is README, "Words Ferry uses". `make words-check` (part of `make docs-lint`) fails on a retired word; the list is `scripts/words/retired.tsv`. In the app the English text is the catalogue's key: change it in Swift, then `make ios-strings` |
| A setting | Add it to SPEC §18 with its default, store it in the core's database, include it in the configuration export |
| A tool version | Change `scripts/toolchain.env` (or `rust-toolchain.toml`), then ARCHITECTURE §11.1 |

## Section numbers are stable

Code, make targets and tests cite the documents by section number. Add sections at the end of their group. Do not renumber: `make docs-lint` will tell you what broke, but the better outcome is that nothing does.

## What never goes in the repository

Credentials of any real service, Google client IDs, signing keys and certificates, the Apple team ID, generated files, and anything from a person's real data. SPEC §25 has the list and the three things that look like secrets and are not. The repository is public from the first commit.

## Releasing

```sh
make bump-minor     # or bump-patch, bump-major, bump-pre PRE=beta.1
make release        # checks everything, tags, pushes the tag
```

CI builds, signs and publishes from the tag. Nothing is released from a laptop. `DRY_RUN=1 make release` runs every check and stops before tagging. ARCHITECTURE §12 has the pipeline.

A TestFlight test build is not a release, and has its own targets (ARCHITECTURE §12.2):

```sh
make ios-release-check   # the release build, unsigned, checked for what TestFlight requires (SPEC §19.8)
make ios-validate        # asks App Store Connect whether it would accept the package; uploads nothing
make ios-release         # ios-archive, ios-export, ios-upload
make ios-status          # the builds App Store Connect holds, newest first, and how far Apple has processed each
```

The last three need an App Store Connect API key. `scripts/ios/release.sh` lists, at its top, what it reads and from where (the environment, or a file outside the repository), and each target stops with the name of what it lacks. The key, its IDs and the team ID never go in the repository. A build number is the commit count and may never repeat, so commit before archiving. Apple processes an upload before testers can install it, and `make ios-status` shows how far it has got.

# Handoff: supervisor, 2026-12-28

The state of the work on branch `simpler-setup` when every agent was stopped at the owner's
request. Written by the supervising session. Read this first, then the handoff it points to for
the part you are picking up.

## Where things stand

| | |
|---|---|
| Branch | `simpler-setup`, pushed. Draft pull request #10 into `master` |
| Version | 0.6.0 |
| On TestFlight | **0.6.0 (320)**, VALID, built from `ff7729c`. Before it: 0.5.0 (306), 0.5.0 (277), 0.4.0 (256) |
| Agents | None running. All were stopped on 2026-12-28 |
| CI | **No green iOS run on this branch.** Core (Linux, macOS) and the repository checks pass. See "CI" |
| Working tree | Clean after the commit that carries this file |

`master` is at the merge of phase 3 (pull request #9), which is TestFlight 0.4.0 (256).

## What the owner should do before syncing on any build after 0.6.0 (320)

The build after 0.6.0 (320) no longer knows the names Ferry used to leave on a store. On every
folder that is a side of a sync, by hand:

1. Empty each sync's trash in the app.
2. Delete `.ferry-id` and `.ferry-trash`.
3. Rename `.ferryignore` to `.syncignore`.

Otherwise they are synced as ordinary files, `.ferry-id` shows as a conflict, and ignore patterns
stop applying. Detail in `core-nomarker.md`.

## What is in 0.6.0 (320)

Built from a tree saved mid-work at the owner's order. It compiled, passed `make
ios-release-check` and Apple's validation. Its tests had not been run when it was uploaded.

| Change | Proof since |
|---|---|
| iPad sidebar as two plain columns: every row replaces what the window shows; a crash after Recents › a sync › Syncs is gone | `SidebarMatrixTests`, 38 steps, 3 times in each orientation on iPad Pro 11-inch (M5) (`d60096a`) |
| Sidebar order: Locations, Favorites, Recents, Syncs | Seen in a picture; the older sidebar tests pass on iPad |
| A real progress ring on a running sync (it was the Stop symbol's fixed circle) | Unit tests written, **not run to the end**; not checked against a large real sync |
| Test Connection directly under the sign-in fields (SMB, WebDAV, S3) | Compiles; its test edited and **not run** |
| The acknowledgement switch on the vault screen removed | Compiles; vault flow tests edited and **not run** |
| Core: an SMB connection is to all shares or to one (`core-allshares.md`) | Core tests and real Samba. **The app's form does not offer the choice yet**, so connections still name one share |

Everything from the round before (0.5.0): one sidebar, Settings in the tab bar, New Sync in three
taps, one-tap sync, the status strip, a first run without approval unless risky (D-19), "Hidden
from Other Apps" and Show in Files, removal from rows, connection state from real use, plain
words everywhere, one error alert with a next step, row actions. See `ios-simpler.md` and
`plain-words.md`.

## Committed after 0.6.0 (320), in no build yet

| Commit | What | Proof |
|---|---|---|
| `88e869b`, `b612880` | **No marker file; no "ferry" in any name on a store.** A sync's folders are known by the folder's own ID, kept in the database (schema 7). `.sync-trash`, `.syncignore`, `.<name>.~tmp-<id>` | 300 scenario seeds; real Samba; `make core-test`. `core-nomarker.md` |
| `d60096a` | The sidebar walk test, SPEC §16.1 | As above |
| the commit carrying this file | **Work in progress, not run**: the app side of the renames (sample data, `OwnFiles.swift`, two Help pages, tests), `make test-smb` also running `identity_smb.rs`, two names added to the words check, a change in `QuickSync.swift` | Nothing. The agent was stopped while its iPhone run was going |
| `mk/testflight.mk` | `make testflight [BUMP=patch\|minor\|major]`: version, release check, signed archive, validate, upload, status | Written, listed by `make`; **never run end to end** |

**The tree may not build as it stands.** The app must agree with schema 7 and the new names; the
work-in-progress commit is the attempt at that and was never compiled to the end. First step for
whoever continues: `make ios-build`, then the unit tests.

## Not started (asked for by the owner, in this order)

1. **A picked folder named for its app**, not "Documents": find what the system gives for a really
   picked folder (`localizedName`, the provider's name, the app's icon), show the app's name and
   icon, "‹folder› in ‹App›" for a subfolder, ask once when it cannot be worked out. The last
   attempt (`PickedFolderName`) was tested on made-up values only and does not work on a device.
2. **The all-shares form**: picker "Shares": All Shares (default) / One Share; shares drawn as
   shares at a location's top; the four new codes worded. Exact calls in `core-allshares.md`.
   Also the fixture lines for a locked share in `scripts/stores/`.
3. **Names that say what a place is.** A location that is only Ferry's own folder says "Ferry":
   "Ferry on My iPad", "Ferry in iCloud Drive", captioned "Only Ferry's folder". A bare name
   ("iCloud Drive", "On My iPad") means the whole place, added by one tap, "Use All of …", which
   opens the folder picker at that place's top. Whether the system lets the top of On My iPad be
   chosen is not known.
4. **Welcome's "Your files" screen**: the two "All of …" rows, one tap each, never required; a
   dismissible card for an install already past Welcome.
5. From the audit, still open: A15 (decline a run that waits for approval; needs a core change),
   and everything marked *left* in `plain-words.md`.
6. Nine interface tests failed on iPad in five classes never run there before (gate at
   `c7bc6ed`); not looked into, and not re-run since the sidebar was rebuilt.

On the roadmap, not started (`ROADMAP.md` §4): Exclude from Sync in one tap; skipping folders when
a sync is made; vault passwords from a password manager (waits for a domain); Mac, Windows and
Linux apps with a vault mounted as a drive (far).

## Decisions the owner made in this round

- A first run applies without asking unless it is risky (D-19).
- Plain words only; pictures may be themed. Glossary: README "Words Ferry uses". `make
  words-check` fails on a retired word.
- The UI must not get in the way: an offered action is done; one confirmation; quiet success.
- No backward compatibility is needed while the owner is the only user. This never loosens the
  engine's promises (SPEC §7).
- An SMB connection is to all shares (default) or one; both are first-class.
- No file of Ferry's that identifies it on a store: the marker is gone without trace in the code,
  and every other name is generic.
- The warning on the vault screen is enough; no acknowledgement switch.

## CI

- The iOS job has not finished green on this branch. Its history: a real fault found and fixed
  (the list of what is syncing vanished when the last run ended, `0cb1347`); two tests broken by
  a picker change (`c7bc6ed`); one "Failed to terminate" of the app by the test runner (8 of 8
  clean when repeated locally); several runs cancelled, by a later push or by GitHub not
  providing a runner.
- A push cancels the run before it, and the iOS job takes about 150 minutes: push once, then wait.
- Local gate at `c7bc6ed` (before the sidebar rebuild): iPhone 18 Pro 534 passed, 0 failed, 15
  skipped; iPhone 18 Pro Max interface suite 63 passed, 0 failed, 9 skipped; iPad 20 passed, 9
  failed, 3 skipped.

## Not proven anywhere

Anything on a device. Any real service: a NAS, Google Drive, iCloud Drive, S3. Whether a NAS keeps
folder IDs across a restart (V-41) and iCloud across eviction (V-42). Hidden shares, a share
removed mid-session, a server that will not list shares (V-38 to V-40). The Google wizard against
a real account (V-36). Show in Files on a device (V-37). The GitHub release workflow signing the
extensions (V-30): builds for testers are made on this Mac with `IOS_SIGNING=account`.

## How to continue

- `make ios-build`, then `make ios-test ONLY=FerryTests`, to learn whether the tree is sound.
- `make stores-up` needs Docker; the containers were left running.
- The simulator cannot open files on the external disk (V-26): do not `make clean`; see
  `ios-simpler.md`.
- A release while tests run in the same checkout: `IOS_BUILD_DIR=<another folder>`, or the build
  database is locked.
- To ship: commit, `make testflight` (or the five `ios-*` steps), then `git push`.
- Handoffs by part: `core-firstrun.md`, `core-connstate.md`, `core-allshares.md`,
  `core-nomarker.md`, `ios-simpler.md`, `plain-words.md`, `ui-audit.md`.

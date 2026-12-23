# Handoff: core-fix

Six faults the iOS integration pass found in the core, fixed where they start. Everything is
**additive** at the boundary: no call renamed or removed, no signature changed, no case added to an
exported enum. One record gained a field with a default (`BrowseItem.is_ferry_internal`), and two
calls gained a refusal (`location.hidden`), one family of calls another (`files.ferry-own`).

Branch `phase-1`. Owner of `core/` and this file. Written 2026-12-23.

## 1. What was wrong, and what is there now

### 1. A vault just unlocked stopped answering

*Cause.* A connection lets four requests through at a time (`layer::Limit`), and an open listing
holds its place until it is read to the end. `VaultStore::list` kept the encrypted folder's listing
open while, for each name in it, it asked the same connection for more (the folder's ID file, a
long name's file). Four listings at once held all four places and each waited for a fifth: nothing
finished, no timeout ran (the timeout layer is inside the limit), and everything asked of that
place afterwards queued behind them for good.

*Fix, in two places.*

- `ferry-vault`: `list` reads the encrypted listing to its end, drops it, and only then looks into
  the entries (`store/mod.rs`).
- `ferry-store`: the limit can no longer deadlock on itself, whoever is above it
  (`layer/limit.rs`, ARCHITECTURE §6.4). A request made while another request of the same
  connection is being driven rides on that request's place (a write whose body reads the same
  connection: every copy within one connection, in `ferry-ops` and the engine). And when requests
  wait and nothing on the connection has moved for `layer::STALL` (2 s), one is let through over
  the limit. `ConcurrencyLimit::let_through()` counts how often; it is 0 in every test of the vault.

*What was looked at for the same shape.* `ferry-vault`: every `Store` call, by a test that runs
each over a connection limited to **one** request and fails if any needs a second
(`the_vault_never_holds_one_request_open_while_asking_for_another`); only `list` did.
`ferry-ops`: `source_body` opens the source's read inside the destination's write, and `verify`
holds two reads: both now covered by the limit's rules. `ferry-engine`: `apply` copies the same
way. `ferry-ffi`: its locks are `std` mutexes held for a few lines and never across an await
(`registry`, `Listings`, `Bus`, the approvals); `Bus::emit` holds its lock only for a broadcast
send, and listeners are called from a task of their own.

*Also found by these tests.*

- **Asking for a vault's status reset its idle clock** (`VaultStore::config` went through
  `session()`), so a screen that shows a vault kept it from locking for idleness. Fixed.
- **Not fixed, a decision is needed:** a write into a vault cut short on a device folder (the
  vault locks, the app is stopped) leaves an encrypted file shorter than a header, and SPEC §10.4
  then fails every listing of that folder as `Corrupt` until the file is gone; with the skipping
  option the file is invisible and cannot be deleted from Ferry. SPEC §27, 2026-12-23, has it. The
  stress test accepts that answer and says so.

### 2. `browse(cache_then_refresh)` after a queued copy showed the old folder

*Cause.* Two listings of a folder can be in flight: one asked before the job wrote, one after.
Whichever was read first could be *kept* last, and was then served as fresh. Also, a job that
failed or was cancelled part-way said nothing about the folders it had written into.

*Fix.* A listing is kept only if nothing was dropped for its location while it was being read
(`ferry-ops` `browse.rs`, and the vault's in-memory `Listings` in `ferry-ffi` `files.rs`). The
queue announces the folders of a job that ends early (`queue/mod.rs`). `Ops::folder_changed` now
drops the store-side cache through a new hook, `Stores::folder_changed`, which `ferry-ffi` uses to
drop the vault's in-memory listing, so every cache goes before the event is sent.

### 3. A sync's run said `folder_changed` for nothing

*Fix.* The engine gathers the folders an applied plan wrote into and says them in
`ferry_engine::Event::FoldersChanged` (new variant of the engine's own, non-exhaustive, enum):
every 2 seconds while applying and once at the end, each folder once, at most 256 an event, past
which it says "everything" for that side. The first run's identity marker and the trash folder
count as writes at the top of the side. `ferry-ffi` (`folders.rs`, `syncs.rs`) turns each into
dropped listings and the existing `Event::FolderChanged`, **for every place the folder is known
by**: the side's own location, and when that is a hidden sync folder (SPEC §6.21) the parent
location and the path there. "Everything" crosses as dropped listings and `Event::Missed`. They
are sent before `SyncRunFinished`. `restore_trash`, `exclude` with copies removed, `remove_sync`
and the file calls that act at once (`write_small`, `create_folder`, `rename`, `upload`, `copy`,
`delete`) now announce their folders the same way.

### 4. A hidden location could be renamed or removed through the API

`rename_location` and `remove_location` answer `Conflict`, code `location.hidden`. What owns such
a location still removes it: `remove_sync`, `remove_sync_target`, `remove_vault`, the sweep.

### 5. `.ferry-id` and `.ferry-trash` showed in Browse

The rule is SPEC §17.5. The core marks the rows (`BrowseItem.is_ferry_internal`); it does not leave
them out. Every file call that would change one answers `Conflict`, code `files.ferry-own`:
`queue_copy`, `queue_move`, `queue_delete`, `queue_import`, `delete`, `rename`, `write_small`,
`create_folder`, `upload`, `copy`, `save_small`, `new_file`, `begin_save`. Only while a sync uses
the folder; afterwards they are hidden files like any others. `.ferryignore` is the user's.

Not covered: `queue_duplicate`, `queue_compress` and `queue_extract` take such a path without a
check (none of them changes the original), and `ferry-serve` writes through a store directly.

### 6. The planner cloned every path as a key

`SideMap` keys are `Arc<str>`, shared between the map and the ordered key lists instead of being
copied into each (`ferry-engine` `plan/mod.rs`). No test was changed. Numbers in §3.

## 2. What the app can do now

- **Remove the `Turns` gate** in `LiveCore.browse` (one vault listing at a time). `VaultLiveTests`'
  "Several screens on a vault…" is the test to keep.
- **Remove `StaleFolders`** (asking with `refresh` after `folderChanged`): `cache_then_refresh`
  straight after the event is true.
- **Remove listing every folder again after a run.** Listen for `folderChanged` with the exact
  (location, folder) a screen shows; a screen on `NAS › Photos/2024` gets it under the NAS's ID.
  On `missed`, list again as before.
- **Adopt `BrowseItem.isFerryInternal`:** leave such rows out of a folder's list whatever the
  hidden-files switch says (SPEC §17.5).
- **Give `files.ferry-own` and `location.hidden` words** if they can ever reach a person; with the
  rows hidden they should not.

## 3. How to run it

```
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib stress     # item 1
FERRY_STRESS_ROUNDS=2000 cargo test … -p ferry-ffi --lib stress          # longer
cargo test … -p ferry-ffi --lib folders::                                # items 3, 4, 5
cargo test … -p ferry-store --lib layer::tests                           # the limit
cargo test … -p ferry-vault --lib never_holds
cargo test … -p ferry-ops --test browse --test queue                     # item 2
cargo test … -p ferry-engine --test engine folders                       # item 3
make core-bench                                                          # item 6
```

## 4. What was run, and what it said

On an M4 Pro under load from another agent's builds, 2026-12-23. `CARGO_TARGET_DIR` was a folder
of this agent's own under `core/target/`.

| | |
|---|---|
| `make core-lint`, `make cli-lint` | pass |
| `make core-test` | **1201 passed, 0 failed, 50 ignored** (the ignored are the store, Drive and benchmark tests that need a server or `--ignored`) |
| `make core-deny` | bans ok, licenses ok, sources ok |
| `make secrets-check` | pass |
| `make docs-lint` | **fails, not from here**: `apple/Ferry/Features/Browse/BrowseServices.swift:413` cites SPEC §23.2, which is not a section |
| `make test-scenarios` | 3,000 histories from seed 2690 pass (`SEED=2690 COUNT=3000`). **Seeds 2689 and 1798045758 fail, and did before this work**: see §5 |
| `make core-bench` | all three measures inside their targets; numbers below |
| `make bindings-swift` | wrote the bindings; `isFerryInternal` is in `FerryCore.swift` |
| `cargo build -p ferry-ffi --target aarch64-apple-ios` | builds (target folder on the external disk, not the scratchpad: the internal disk has no room) |
| `make test-stores` | S3 9, SMB 23, WebDAV 8: all pass |

**Each fix has a test that fails without it.** Run against the commit before this work:
`several_listings_of_a_vault_just_unlocked_are_all_answered` hangs in round 0 of 300;
`the_vault_never_holds_one_request_open_while_asking_for_another` fails with the vault's fix taken
out; `a_folder_listed_from_the_cache_shows_what_a_job_just_did` fails with `["Inbox"] after the
copy`; `a_job_that_ends_early_still_says_which_folders_it_changed` fails. The tests of items 3, 4
and 5 (`folders::tests`, the two `folders` tests of the engine) use what did not exist.
`a_vault_locked_for_idleness_under_open_screens_answers_when_unlocked` failed until status reads
stopped counting as use.

Two existing tests changed what they expect, on purpose:
`the_full_stack_conforms_even_one_request_at_a_time` (the limit's stall rule lets the suite's look
during a write through, so `write_is_atomic_where_declared` is no longer skipped) and
`events_tell_the_story_of_a_run_in_order` (the story now has `FoldersChanged` in it).

### The planner, 100,000 files a side (`make core-bench`)

| | before | after |
|---|---|---|
| Most the engine had allocated, first run | 139.6 MB | **131.1 MB** |
| Most the engine had allocated, preview or unchanged run | 120.6 MB | **112.1 MB** |
| Planner alone, best of 5 | 0.145 s | 0.126 s |
| Process peak, planner alone | 111 MB | 104 MB |

8.5 MB less, which is the second copy of 200,000 paths. The times were taken on a busy machine
and say only that nothing got slower.

## 5. Found and not fixed

None of these comes from this work; each was reproduced on the commit before it.

1. **`make test-scenarios` fails on P4** ("the same end state after an interruption"), at seed
   **2689** (`make test-scenarios ONLY=2689`: round 3, a crash after 57 calls, `docs/s.txt` ends
   with different content on side 1) and at seed **1798045758** (round 2, a crash after 12 calls:
   the interrupted run leaves a conflict copy where the uninterrupted one leaves the file). From
   seed 1, 2,688 histories pass before the first.
2. **`ferry-ops`' property test `an_interrupted_move_resumes_to_the_same_end` has a failing
   input**: source `{a, b/a/a, b/d.txt, c}`, destination `{a/a/a, c}`, policy Replace, the
   destination failing from its 17th call. The move is cut between putting the new `c` in place
   and deleting the source; the resumed job ends `Failed` on `a` (a folder is in the way, as
   expected) and leaves `c` at the source and `.c.ferry-old-job1` at the destination. Nothing is
   lost. proptest's seed line: `cc 9d4795edcdc1ad5fa7f91f166c53794c1d6f7d604756fc935905da2231f01f81`
   (put it in `core/crates/ferry-ops/tests/model.proptest-regressions` to replay). It was met
   in one of three runs of the whole suite.
3. **A short encrypted file makes its vault folder unlistable** (§1, item 1, and SPEC §27).
4. `a_job_survives_a_restart_as_interrupted_and_resumes` (`ferry-ops`) failed once under load: it
   sleeps 100 ms and expects one to four 40 ms writes to have happened.

## 6. What surprised

- Two workspaces that share a `CARGO_TARGET_DIR` share their crates' artefacts: building a copy of
  the tree (`git archive HEAD`) into the same target folder made the real tree link the copy's
  `ferry-db`. Give a second tree its own target folder.
- A private target folder on the internal disk filled it (1.9 GB of 2 GB free) and stopped
  everything; it lives on the external disk now.
- ROADMAP §3's **V-22** ("does a vault answer every one of several listings…") is answered: yes,
  after this, 300 rounds in 9 s. The row is the supervisor's to close.

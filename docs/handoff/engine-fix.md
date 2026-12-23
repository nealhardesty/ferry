# Handoff: engine-fix

Written 2026-12-23. Five faults in the core, each fixed at its cause and held by a test that fails
without the fix. Covers `ferry-engine`, `ferry-ops`, `ferry-vault`, and the edges of `ferry-store`
and `ferry-ffi` they touch. The rules are in SPEC §6.20 (22), §9.7, §10.4, §17.5 and the field
notes of this date in §27.

## What was wrong, and what holds it now

| | Cause | Regression? | Held by |
|---|---|---|---|
| Scenario seed 1798045758 (P4) | A run killed while a folder made way for a file left the trashed file's snapshot row; the next plan counted the row as something in the folder and made a conflict copy of the user's file. `folder_is_clean` in `plan/mod.rs` | No: fails the same at 8740d98, where the histories first ran | `histories_that_once_failed_still_hold`; `spec_6_20_a_folder_making_way_for_a_file_survives_a_kill_at_every_call`; `spec_6_20_an_emptied_folder_makes_way_though_its_files_rows_remain` |
| Scenario seed 2689 (P4) | Not the engine. Three targets, one ignoring case: which of `Docs` and `docs` that target carries depends on the order the pairs met the hub (SPEC §6.20, 22). The histories compared end states they should not have | No: same at 8740d98 | The same replay; `spec_6_20_which_of_two_colliding_names_a_target_holds_depends_on_the_order` plays both orders and shows each is the specified outcome |
| `an_interrupted_move_resumes_to_the_same_end`, the saved input | A replace whose last step was lost left its `.ferry-old-` file; the resumed replace found its own hidden name taken and gave up. `move_into_place` in `transfer.rs` | Not established: the queue's resume has had this since it was written, as far as the history shows; no commit was bisected | `tests/model.proptest-regressions` (read: proved by breaking the fix); `a_resumed_replace_is_not_stopped_by_the_backup_its_first_run_left` |
| The same test, a second input found at 4,000 cases | A resumed move took the file it was to *replace* for its own copy (same size, same second) and deleted the source: the content was nowhere. `Carrier::is_the_copy` in `queue/copy.rs` now compares content before a move deletes on that guess | As above | Second line of the regressions file; `a_resumed_move_checks_the_content_before_it_trusts_size_and_time` |
| Hidden names left after a job | A failed removal of a hidden file was forgotten; nothing looked for a resumed job's earlier litter | | `a_resumed_job_sweeps_what_its_earlier_run_left_under_hidden_names`; `a_job_that_runs_once_lists_nothing_to_sweep`; `every_step` in `tests/faults.rs` now asserts no `.ferry-` name after any job ends; the model test no longer filters them out; `a_jobs_orphaned_temporary_file_is_removed_by_a_listing_after_a_day` |
| A vault folder unlistable after a cut-short write | The vault wrote encrypted bytes straight under the real encrypted name. On a store without whole writes a cut left a file shorter than a header, and so did a *caller's* temporary file, which inside a vault is one more encrypted file. `name.c9s` had the same fault | No: the vault has written this way since it could write | `store/tests.rs`: `a_write_cut_short_leaves_the_folder_as_it_was`, `a_listing_made_while_a_file_is_being_written_is_whole`, `a_write_that_is_dropped_removes_what_it_had_written`, `a_replacement_that_fails_at_any_rename_keeps_the_old_file`, `a_listing_settles_what_a_killed_write_left`, `a_vault_over_a_store_without_whole_writes_conforms`; `ferry-ffi`'s stress test now accepts no `Corrupt` |
| A too-short file invisible and undeletable | The listing rule. Now SPEC §10.4 "A file that is not whole": listed as damaged (`Entry.damaged`, kind `Other`), deletable, never read, reported by a sync and never taken for a deletion | | `a_file_too_short_to_be_one_is_listed_as_damaged_and_can_be_deleted` (vault and `ferry-ffi`); `spec_6_3_a_damaged_file_is_reported_and_never_mistaken_for_a_deletion` |
| `a_job_survives_a_restart_as_interrupted_and_resumes` | It slept 100 ms and hoped two files had moved | | It now waits for the second file to arrive, on a single-threaded runtime: the same every time |
| Own-files rule on duplicate, compress, extract | Not checked | | `nothing_is_duplicated_zipped_or_extracted_into_ferrys_own_files` |

## How to run it

```sh
make test-scenarios ONLY=1798045758      # one history, at every cut
make test-scenarios ONLY=2689
make test-scenarios SEED=1 COUNT=5000    # the long run; any SEED
cargo test --manifest-path core/Cargo.toml -p ferry-engine --test engine spec_6_20
cargo test --manifest-path core/Cargo.toml -p ferry-ops
PROPTEST_CASES=6000 cargo test --manifest-path core/Cargo.toml -p ferry-ops --test model
cargo test --manifest-path core/Cargo.toml -p ferry-vault
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib -- stress folders
```

Replaying one cut of one history, which is how the two seeds were read:

```sh
FERRY_SCENARIO_SEED=1798045758 FERRY_SCENARIO_CUT=crash:12:after FERRY_SCENARIO_ITEMS=1 \
  cargo test --manifest-path core/Cargo.toml -p ferry-engine --test scenarios -- --nocapture
```

`FERRY_SCENARIO_CUT` is `crash:<call>:after`, `crash:<call>:before` or `outage:<side>:<calls>`.
`FERRY_SCENARIO_ITEMS` prints each side's files at the start of every round.

A history that fails goes into `ONCE_FAILED` in `core/crates/ferry-engine/tests/scenarios.rs`, with
the cut that broke it. `cargo test` replays each at that cut; `make test-scenarios` at every cut.

## What exists now that did not

- **`ferry-vault/src/store/staging.rs`**: a vault's file is under its name only when whole. Names,
  the `Scratch` guard that cleans up when a write's future is dropped, the exchange for a
  replacement, and what a listing does with what a killed process left. Used for content and for
  `name.c9s`, `dir.c9r` and `symlink.c9r`. Only where the store underneath lacks `AtomicWrites` and
  has `Rename`; a store with neither still shows partial files, as before.
- **`Entry.damaged`** (`ferry-store`), `Item.damaged` (`ferry-ops`), `FileEntry.damaged` and
  `BrowseItem.is_damaged` (`ferry-ffi`, both with a default, so the Swift initialisers still
  compile without them), and the sync issue code `damaged` with its words in `codes.rs`.
- **`Litter`, `sweep_folder`, `settle_hidden`** in `ferry-ops/src/transfer.rs`, and
  `names::is_job_temp`.
- **`merge()` in `engine/mod.rs`** carries the issue count of the extra pass (it was dropped).

## What was run, 2026-12-23

| Check | Result |
|---|---|
| `make core-lint`, `cli-lint`, `core-deny`, `docs-lint`, `secrets-check` | Pass |
| `make core-test`, three times | Pass each time; nothing flaked. Ignored: the three benchmarks, the Google test, the official-tool test, and the store tests that `make test-stores` runs |
| `make vault-test` | Pass, 131 + 9 against the official fixtures; the two official-tool tests ignored (no tool here) |
| `make test-scenarios`, 21,000 seeds from six starts (1 ×5,000; 20000 ×3,000; 31337000 ×3,000; 987654321 ×4,000; 1798045000 ×2,000; 4000000000123 ×4,000) | No failure. 47,426 P4 checks; 203 of them left out what lies below a name collision between several targets. Run on the engine fix, before `damaged` was added to the planner (a branch no generated history reaches) |
| The same again afterwards: `ONLY=2689`, `ONLY=1798045758`, `SEED=55000 COUNT=2000` | No failure |
| `PROPTEST_CASES=6000` on `ferry-ops`'s model tests | Pass (the default is 96) |
| `cargo build -p ferry-ffi --target aarch64-apple-ios` | Builds |
| `make bindings-swift` | Generates; `damaged` and `isDamaged` arrive with defaults. See the last surprise below |
| `make test-stores` (S3, SMB, WebDAV in containers) | S3 9, WebDAV 8, SMB 23 pass. **SMB failed once in three runs**: `an_smb_2_server_passes_the_conformance_suite`, at `dropping_a_write_cancels_it`, `STATUS_SHARING_VIOLATION` on create, with the machine busy building for another agent. Not touched by this work and not looked into |

## Not done, and why

- **The apps do not show `is_damaged` yet.** The row arrives as kind `Other` with the flag; the
  Swift side has to draw it (a damaged badge, Delete offered, Open not). Until it does the row
  shows as an item with no size, and Delete works.
- **`ferry-serve` needed no change for §17.5**: it has no route that writes. SPEC §17.5 now says
  its write routes take the rule when phase 6 builds them.
- **The own-files check looks at the destination folder and the names landing at its top**, as
  copy's does. An archive or a copied folder carrying `.ferry-id` deeper down, extracted or copied
  into a folder *above* a side, is not caught by either. Closing it means a check inside the job,
  per file, which `ferry-ops` cannot make today because it does not know what a side is.
- **A vault unlocked with "skip unreadable entries" is the same store a sync of it uses.** That
  was so before; a sync through it would not see an entry whose name does not decrypt, and could
  take it for removed. Not touched: it is the owner's switch (see below).
- **`make vault-official`** (the official command-line tool reads what Ferry wrote) was not run:
  the tool is not on this machine. The claim that the official apps ignore the two scratch names
  rests on the format's rule that only `.c9r` and `.c9s` names are entries, and carries ⚠ V-10.

## For the owner to decide

1. **Name collisions among several targets: should the name already there win?** Today the first
   in sort order wins (SPEC §6.5), so a `Docs` arriving later can block a `docs` that a
   case-insensitive target has carried for months, and which one wins depends on timing (§6.20,
   22). "The incumbent wins" would make it stable. It is a rule change, so it was not made.
2. **SPEC §17.5's last bullet says a leftover `*.ferry-tmp-*` "is listed and can be deleted".**
   `ferry-ops` hides both hidden names from every listing and search (SPEC §9.7 says so too). The
   two disagree; with this work the leftovers are removed without anyone listing them, so the
   simplest end is to strike the sentence in §17.5.
3. **Should a sync be refused on a vault that was unlocked with "skip unreadable entries"?** See
   above.
4. **A damaged file in a sync is reported and left.** The other reading, "treat it as a conflict
   and put the good copy back over it", would repair a vault from its other side without being
   asked. Left as report-only.

## What surprised me

- Both scenario seeds fail at the commit that first made `make test-scenarios` real. Neither was
  a regression; the nightly simply had not drawn them.
- proptest reads an integration test's regressions from `tests/<name>.proptest-regressions`. A
  file anywhere else is ignored without a word.
- Fixing the saved proptest input and then raising the case count found a second, worse fault in
  the same test within minutes: a move that deleted its source on a size-and-time match.
- A caller's "safe write" does nothing for a vault on a device folder: the temporary file is an
  encrypted file like any other, and it is the one that gets cut short.
- `make bindings-swift` reads `core/target/debug/libferry_ffi.a` whatever `CARGO_TARGET_DIR`
  says. With a private build directory it built there and then generated Swift from the stale
  library in the shared one, silently an interface behind. `scripts/bindings/apple.sh` is not
  mine to change; run it without `CARGO_TARGET_DIR`.

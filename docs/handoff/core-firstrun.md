# Handoff: a first run that asks only when it is risky (`core-firstrun`)

Decision D-19 (SPEC §4.3), at the owner's request: setting up a sync no longer ends in an approval. SPEC §6.9, §6.10 and §6.20 rules 25 to 29 are the rule; this is what changed in the core and what the app must change.

## The rule, exactly

The planner decides, on the finished plan of one pair (`ferry-engine/src/plan/mod.rs`, `guards`). For a pair whose run is a first run:

| Guard, code | Raised when | Numbers |
|---|---|---|
| `Guard::FirstRunConflicts`, `first_run_conflicts` | `summary.conflicts > 0` (or, which no first-run plan does, `removes_on_hub + removes_on_target + renames > 0`) | `conflicts` |
| `Guard::UnrelatedFolders`, `unrelated_folders` | otherwise, when `summary.records == 0 && summary.copy_to_hub > 0 && summary.copy_to_target > 0` | `to_hub`, `to_target` |
| `Guard::FirstRun`, `first_run` | the sync's `review_first_run` is on, whatever the plan | none |

With none of these, and no other guard, **the first run applies without asking**. Every other guard is as it was and applies to a first run too: `no_space`, `identity`, `needs_preview`, (`too_many_deletes` and `empty_side` cannot trip on a first run).

- A conflict is any `Action::Conflict`: a path that differs on the two sides (under every conflict rule, the ones that overwrite included), a file in a mirror target the hub lacks, a file against a folder that holds something.
- "Unrelated" is only possible in a two-way sync. An add-only sync copies one way; a mirror raises a conflict for each file it does not know.
- Who started the run makes no difference: manual, on open, scheduled, Shortcuts, `run_due` all go through the planner.
- **Reset** and **a missing or wrong marker** ask as before: reset flags the sync (`needs_preview`), a marker raises `identity`.
- Including an excluded path again is not a first run of the pair and is untouched.
- P8 is untouched and still checked on every generated run: no first run deletes, asked or not.

### `needs_preview` is no longer set on a new sync

`Db::create_sync` writes `needs_preview = 0`. The flag now means only: the sync was reset, or its mode, hub or targets changed **after it had run** (while at least one pair has a trusted snapshot). Changing a sync that has never run flags nothing (SPEC §6.20, 26), so a wizard that makes a sync and then edits it does not bring the question back. `reset_sync` always flags.

Migration 6 (`0006_first_run_review.sql`) adds `sync.review_first_run` (default 0) and lowers `needs_preview` on syncs with no trusted snapshot on any pair and no run that ended done: the syncs an earlier build made and that were never run to their end.

### System transfers

`Engine::handoffs` returns nothing for a pair whose run would be a first run, asked or not (SPEC §6.20, 29). Before D-19 the first-run guard had that effect; now it is said outright.

## API changes (UniFFI: all additive)

| Where | Change |
|---|---|
| `SyncDraft.review_first_run: bool` | New, default `false` (`#[uniffi(default = false)]`, so the Swift initialiser gains a defaulted argument). In `SyncRecord.settings` too. Saved by `add_sync` and `update_sync` |
| `SyncGuard.code` | Two new values: `first_run_conflicts`, `unrelated_folders`. `first_run` now means "the sync reviews its first run" |
| `SyncGuard.conflicts: Option<u64>` | New, default `None`. Set for `first_run_conflicts` |
| `SyncGuard.to_hub`, `to_target: Option<u64>` | New, default `None`. Set for `unrelated_folders` |
| `SyncGuard.message` | A sentence for each new guard |
| `error_words(code)` / `error_codes()` | Now know every guard's code: `first_run_conflicts`, `unrelated_folders`, `first_run`, `needs_preview`, `too_many_deletes`, `empty_side`, `identity`, `no_space`. A list with commas (`first_run_conflicts,no_space`, as a stopped run's `detail` and `needs_approval`'s detail carry it) gets the words of its first code |
| `SyncRecord.needs_preview` | Same field; `false` for a new sync |
| `RunOutcome.needs_approval`, `pending_approval`, `pending_approval_detail`, `approve_run`, `start_sync_approved`, `preview_sync` | Unchanged. `sync-approvals.json` from an older build still loads |

Rust: `SyncSpec.review_first_run`, `PairInput.review_first_run`, `Guard::{FirstRunConflicts, UnrelatedFolders}`, schema 6.

Command line: `ferry sync add --review-first-run`; `ferry sync set --review-first-run | --no-review-first-run`; `ferry sync show` prints a `first run` line for a sync that has not run or that reviews its first run; `ferry sync run` on a new sync exits 0 when it went ahead and 21 with the guard named when it stopped.

## What the app must change

1. **After `add_sync`, call `start_sync` and show progress.** Do not route a new sync to the plan preview. Go to the preview only when the outcome says `needs_approval`.
2. **Say why it is asking**, from `pair.guards[].code`: `first_run_conflicts` ("N files differ between the two folders", `conflicts`), `unrelated_folders` ("these two folders have nothing in common; merge them?", `to_hub`, `to_target`), `first_run` (the sync's own setting). `SyncGuard.message` and `error_words` are the fallback words.
3. **Add the switch** "Review the first run before it applies" to a sync's advanced settings, bound to `SyncDraft.review_first_run`, off by default.
4. **Keep Preview** on the sync's screen: it is the on-demand look, and works before the first run.
5. Do not treat `SyncTarget.first_run == true` or a sync with no run as "needs approval". Only `needs_approval` / `pending_approval` say that.
6. Any copy that says "the first run always shows its plan" (handbook, New Sync) is now wrong.

## How to run and test it

```
cargo test --manifest-path core/Cargo.toml -p ferry-engine      # plan_tables: spec_6_9_a_first_run_*; engine: spec_6_10_*
cargo test --manifest-path core/Cargo.toml -p ferry-db          # migration 6, changing_a_sync_that_has_never_run_asks_for_no_preview
make test-scenarios COUNT=300
```

The generated histories (`tests/scenarios.rs`) run every round unapproved first. New there: `check_first_unasked` checks, against the stores, that a first run which went ahead raised no conflict and moved, replaced or trashed nothing that was on the target (or the hub, when every pair's run was a first run); every fifth seed (`seed % 5 == 4`) sets `review_first_run`, and there no first run may go ahead. The summary line counts both.

## Checked, at commit 3dcd645

| Target | Result |
|---|---|
| `make core-lint` | passed |
| `make core-test` | 1,369 passed, 0 failed, 51 ignored (benchmarks, and tests that need a server, a sign-in or the official Cryptomator tool) |
| `make core-doc` | passed |
| `make docs-lint` | passed on a clean export of the commit. In the shared checkout it failed on two marks, V-36 and V-37, in another agent's uncommitted SPEC text |
| `make test-scenarios COUNT=300` | passed, seeds from 1798394317: 11,427 runs; 196 first runs went ahead unasked and were checked to have only added, 1,706 stopped to ask. With every store call cut (12 seeds, 19,185 runs): 669 and 4,105 |

## Decisions made here, and why

- **Any conflict asks, resolved or not.** A standing rule (hub wins, newest wins) settles a first-run conflict by replacing a file. That is the one way a first run changes a file that exists, so it is the line.
- **Unrelated folders ask, in a two-way sync only.** Asking in add-only too would stop the commonest safe set-up there is (phone photos into a folder that already holds other photos), and add-only changes nothing that exists. A mirror needs no rule of its own: every file it does not know is a conflict.
- **No thresholds.** "No file in common" is exact; one shared file is enough to say the folders belong together. A percentage would be a number nobody could explain on the screen.
- **`needs_preview` stays the mechanism for Reset and changed syncs**, and is no longer set at creation. This keeps "asks exactly as today" for Reset and a changed folder without the planner having to know why a pair has no snapshot.
- **A sync that has never run is not flagged by edits.** Otherwise a set-up flow that creates and then adjusts a sync would ask again, for nothing.
- **System transfers stay out of first runs.** The old guard did this by accident. Handing a first run's files to iOS would work (a first run ignores the rows), but nothing has tested it, and the snapshot and markers are only made by a run.

## Unfinished

- **Adding a target to a sync that has run still shows the plan** (`needs_preview`, SPEC §6.18), though the new pair's run is a first run like any other. By D-19's reasoning it could go ahead when safe; §6.18 was not in this brief. A changed mode should keep asking.
- **Not mine to edit, and now out of date or worth a look:** SPEC §21.4's example detail `first_run,needs_preview` (a new sync's stopped run now says `first_run_conflicts`, `unrelated_folders` or `first_run`); `docs/handoff/api.md` line 52 ("21: a first run stops to ask"); the handbook page on how a sync works, and any New Sync copy, in `apple/`.
- **The configuration export** (SPEC §13) is not built; when it is, `review_first_run` belongs in it.
- **No global default** for the setting in SPEC §18: it is per sync only.
- Nothing here has run on a device or against a real remote store. The rule is in the planner, which is pure, so there is little a device could add; the wrongly-empty first listing of SPEC §6.9 is simulated (`spec_6_10_a_first_run_from_a_wrongly_empty_listing_overwrites_nothing`), not observed.

## What surprised me

- Three things leaned on "every first run trips a guard" without saying so: system transfers, the `needs_preview` flag at creation, and eighteen tests that used a new sync as their source of a stopped run (SPEC §27, 2026-12-27).
- An outage does not keep a first run "first": the pass ends, failed items have no row, and the snapshot is trusted (SPEC §6.20, 21). Only a kill or a cancel leaves the pair a first run.
- `cargo test -p ferry-cli` took 15 minutes while an iOS build ran beside it; alone it takes about two.

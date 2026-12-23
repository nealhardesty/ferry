# Handoff: the sync engine (`ferry-engine`)

## What exists

`core/crates/ferry-engine`: the planner, the applier, and the life of a run (SPEC §6, §7).

| Module | What it is |
|---|---|
| `plan` | The planner: a pure function `plan_pair(&PairInput) -> Plan`. Two listings, a snapshot and settings in; actions, conflicts, guards and issues out. No store, database or clock |
| `filter`, `names`, `trigger` | Filter patterns (§6.14), conflict and trash names, and the pure "what is due" (`due`, `unmet`) |
| `engine/prepare.rs` | Conditions, opening stores, clearing what an interrupted run left, scanning, identity markers, exclusions, the plan |
| `engine/apply.rs` | Applying a plan: temporary names, verification, the journal, bounded parallelism, retries, cancellation |
| `engine/mod.rs` | `Engine`: runs, previews, approval, several targets, events |
| `engine/ops.rs` | Creating, resetting and deleting syncs, trash, conflicts, exclusions, the merged listing |

### The API, for `ferry-ffi` and the command line

```rust
Engine::new(db: Db, stores: Arc<dyn Stores>, config: EngineConfig) -> Engine   // Stores: open(&Location) -> Arc<dyn Store>
engine.recover() -> Result<Vec<Run>>                 // once at start: closes runs a dead process left open
engine.subscribe() -> broadcast::Receiver<Event>     // RunStarted, PairScanning, PairPlanned, ItemStarted,
                                                     // ItemProgress, ItemFinished, ConflictRaised, PairFinished, RunFinished
engine.due(happening, utc_offset_minutes) -> Result<Vec<(SyncId, RunTrigger)>> // which syncs should run now
engine.preview(sync, &Environment) -> Result<Vec<PairPreview>>                 // plans; changes nothing
engine.run(sync, RunOptions) -> Result<RunReport>    // RunOptions::manual() / ::new(trigger)
                                                     //   .with_environment(..) .with_cancel(..) .with_approval(..) .approve_everything()
engine.start(sync, RunOptions) -> RunHandle          // the same, spawned: handle.cancel(), handle.join().await
engine.approve(&stopped_report, RunOptions) -> Result<RunReport>               // a new run with the stopped one's guards waived
engine.check_folders(hub, targets) -> Result<Vec<Overlap>>                     // §6.12
engine.create_sync(&SyncSpec, &[LocationId]) -> Result<CreatedSync>
engine.reset_sync(sync) / delete_sync(sync, empty_trash).await / empty_trash(sync).await
engine.resolve_conflict(conflict, ConflictChoice::{KeepHub, KeepTarget, KeepBoth}).await
engine.exclude(sync, Option<pair>, path, folder, remove_copies).await -> ExcludeReport // include(exclusion)
engine.merged_listing(pair, &folder).await -> (Vec<MergedEntry>, bool)         // Presence::{Here, Kept, Excluded, NotYetSynced}
```

Every call that touches a store is `async` and can be cancelled. A `RunReport` holds the run's row and a `PairReport` for each target (result, guards, counts, the plan's summary). A run stopped by a guard has changed nothing; show `report.pairs[..].guards`, then call `approve`. With several targets, one pair can be held (`PairReport.result == StoppedByGuard`) while the run as a whole finished: `approve` accepts that report too.

## How to run and test it

```
cargo test --manifest-path core/Cargo.toml -p ferry-engine      # about 20 s
make test-scenarios                  # 2,000 generated histories, a release build
make test-scenarios SEED=<n>         # the same, starting at seed n (what nightly does)
make test-scenarios ONLY=<n>         # one history, every run printed, cut at every store call
make test-scenarios SECONDS=600      # as many as fit
make core-bench                      # SPEC §23 at 100,000 files; FILES=<n> for another size
```

The tests are described in ARCHITECTURE §13.1. `tests/common/mod.rs` builds a world (database in memory, simulated stores, a clock that the test owns); `Gate` in it kills the engine at a chosen store call.

## What surprised me

All found by the generated histories, none by a test I thought to write:

- A move on a store that cannot rename is a copy and a delete. Killed between the two it left a duplicate, which the next run took for a second conflict. The journal now names the destination and the next run finishes the move.
- A file written straight under its real name (no atomic writes, no rename), killed mid-write, left a short file that the next run took for the user's edit and kept as a conflict copy. The journal now names it, and it is set aside in trash.
- First-run matching by size and time can be wrong, and an exclusion's "remove the copies" deletes without trash. It now checks bytes against the hub's hash.
- A day's trash folder can already hold a *file* where a later trashed path needs a *folder*.
- A plan made again after an earlier target changed the hub was applied without asking its guard again. (P9.)
- An add-only sync that kept the target's version recorded the two as in sync; made two-way later, they would never have converged. (P2.)

## What is not done

- **Resuming a large download part-way** (§6.13). An interrupted transfer starts again from the beginning. Needs append or ranged writes in `ferry-store`.
- **Drive's own trash** (§6.8). Every store uses `.ferry-trash`. Needs an ability flag.
- **Skipping Google Docs** (§6.3). Needs a flag on `Entry`.
- **CRC32C** comparison; **placeholders from the listing cache** (§6.16) beyond `merged_listing`.
- **Case-only renames** are not carried across (§6.20, 3).
- `resolve_conflict` with `KeepHub`/`KeepTarget` for a conflict between a file and a folder.
- A file that reached trash in a run killed before the trash row was written has no row, so it never expires. Nothing is lost; it is never cleaned up. Emptying a sync's trash removes it.
- The bench's memory number is the whole test process, with two in-memory stores and an in-memory database; the engine's share of it has not been separated, and nothing has been measured on a device.
- Not run against a real remote store. `S3`, `WebDAV`, `SMB` and `Drive` exist now; a `test-stores` pass of whole runs over them is the obvious next test. Vault folder IDs are cached for 15 s by the vault store, so the engine's verify-after-write (a `stat` of what it just wrote) may see stale data there: untested.

## Requests to other crates

`ferry-store`:
1. An ability for "has its own trash", and a call to move to it.
2. A flag on `Entry` for files that cannot be downloaded as they are (Google Docs).
3. Appending or ranged writes, for resumable transfers.
4. `WriteOptions` carrying the source's modified time, so S3's `write_with_source_time` can be reached through the trait. The engine calls `set_modified` after a write where the store has `SetModified`.

`ferry-db`:
1. `run_item.temp_name` now holds a full path, and three kinds of thing: a temporary file; the destination of a move made by copy and delete; the real name of a direct write on a store with neither atomic writes nor rename. The column's documentation should say so.
2. `run_item.from_path` of a rename is the path the item was at.
3. A snapshot row with an empty target state (`SideState::default()`) and kind file means "the target holds its own version here" (§6.20, 7). A named flag would be clearer than the convention.

# Handoff: db

Written 2026-12-22, phase 1. Covers `core/crates/ferry-db` and ARCHITECTURE §8.

## What exists

`ferry-db` is complete for schema 1: the whole data model of ARCHITECTURE §8 in one migration, and a typed query for every table. It depends on no workspace crate. Start with the crate documentation (`make core-doc`, then `ferry_db`); it has a worked example and says how the handle is shared between threads.

| File | Holds |
|---|---|
| `src/migrations/0001_initial.sql` | Every table and index, with the conventions at the top |
| `src/db.rs`, `src/migrate.rs` | Opening, pragmas, the writer and the reader pool, migrations and their copies, integrity check, statistics |
| `src/runs.rs` | Runs and the journal. **`Db::complete_item` is the one transaction that matters** (SPEC §6.6) |
| `src/snapshot.rs` | Snapshot rows: bulk load, subtree, children, put, forget, move |
| `src/syncs.rs`, `src/exclusions.rs` | Syncs, pairs, reset, identity markers; exclusions and the Issues list |
| `src/conflicts.rs`, `src/trash.rs` | The inbox; trash records and expiry |
| `src/accounts.rs`, `src/locations.rs` | Accounts, connections, locations, vaults |
| `src/browse.rs` | Favourites, recents, folder views, listing cache, thumbnails, change cursors |
| `src/transfers.rs`, `src/repos.rs`, `src/shares.rs` | The manual queue, git working copies, web shares and the request log |
| `src/settings.rs` | Typed settings with the defaults of SPEC §18 (`ferry_db::keys`), and `meta` |
| `src/retention.rs` | `Db::prune` and its policy |
| `tests/bench.rs` | The 100,000-file measurement |

## How to run it

```sh
cargo test --manifest-path core/Cargo.toml -p ferry-db
cargo test --manifest-path core/Cargo.toml -p ferry-db --release --test bench -- --nocapture
cargo clippy --manifest-path core/Cargo.toml -p ferry-db --all-targets --locked -- -D warnings
make core-deny docs-lint
```

## What was run

On macOS, Apple M4 Pro, internal disk, 2026-12-22:

- 94 unit tests, 1 documentation test and the measurement: all pass. Nothing is skipped.
- Clippy with warnings as errors, `cargo fmt`, `make core-deny`, `make docs-lint`, `cargo doc` with warnings as errors: clean.
- `make core-audit` **fails**, and not because of this crate: `basic-toml` 0.1.10 (reached through UniFFI) is flagged unmaintained, RUSTSEC-2026-0374. That is for whoever owns the bindings.
- The crash test is real: the test binary runs itself as a child, which calls `abort()` between marking the item done and writing its snapshot row. The parent reopens the file and finds neither.

Measured, two pairs of 100,000 files each in one database:

| | Release | Debug |
|---|---|---|
| Record 100,000 rows, one transaction | 146 ms | 463 ms |
| Load a pair's snapshot | 36 ms | 150 ms |
| Look up one path | 2.3 µs | 7.0 µs |
| Journal a plan of 100,000 actions | 130 ms | 428 ms |
| Complete one item with its snapshot row | 20 µs | 35 µs |
| The same from four threads (begin and complete) | 47 µs | 82 µs |
| Finish the run, counts computed | 43 ms | 113 ms |
| Rewrite every row, one transaction | 170 ms | 513 ms |
| Rename a folder of 10,000 files | 31 ms | 85 ms |
| Delete the sync and its journal | 125 ms | 405 ms |
| Full integrity check | 131 ms | 363 ms |
| File size | 48 MB | |

**Not measured:** anything on a phone, on Linux, or on a slow disk. Memory was not measured; a loaded 100,000-row snapshot is a `Vec` of rows with four short strings each, estimated at 25 to 35 MB, not observed.

## What is unfinished or unverified

- **No phone has opened this database.** SQLite is compiled by the `cc` crate from the bundled source; that the iOS and Android cross-builds work is unproven until `make xcframework` builds this crate.
- **File protection on iOS** (SPEC §19.5) is the app's to set on the folder; this crate creates the file with default permissions.
- **Nothing stops a second process opening the file.** The rule is in the documents only.
- **`snapshot_children` reads a folder's whole subtree** and keeps the direct children. Fine for a folder; for the root of a 100,000-file pair it reads every row (about 30 ms). If Browse needs it faster, add a `parent` column in migration 2.
- **No query by stable ID.** The engine loads a pair's snapshot whole and builds its own map for rename detection; an index on the store IDs would cost every write.
- **No make target runs the measurement.** `core-bench` in `mk/core.mk` is still pending and is not mine to edit. Suggested: `core-bench-db` calling the second command above.
- **The trigger, condition, ability and connection-setting columns are opaque JSON.** Their shape is the engine's and the storage layer's to define. The defaults in `SyncSpec::new` and `keys::SYNC_TRIGGERS` (`["manual", "on_open"]`) and `keys::SYNC_CONDITIONS` (`{"wifi_only": true}`) are placeholders for the engine to replace with its own form.

## Decisions made here

All are written into ARCHITECTURE §8. The ones another agent will trip over:

1. **`complete_item` is the only way to mark an item done**, and it takes the snapshot change. Use `apply_snapshot_changes` only for changes that moved no bytes (first-run matching, newly filtered paths).
2. **A first run is `sync_pair.snapshot_since IS NULL`**, not "no rows". The engine calls `establish_snapshot` when a first run finishes for a pair.
3. **Identity markers:** one marker per location; each pair records the two values its snapshot was taken against.
4. **No clock in the crate.** Every time is an argument, in Unix milliseconds.
5. **A table was added: `sync_issue`**, for the Issues list of SPEC §6.5, which needs to remember a skipped file across runs.
6. **Device name is a setting**, not a `meta` row. `meta` holds the device ID and creation time; the schema number is `user_version`.
7. **`add_exclusion` drops the excluded rows from the snapshot.** Read `snapshot_subtree` first if the copies are to be removed.
8. **`update_sync` and `set_pair_target` discard snapshots themselves** when a folder changes (SPEC §6.18).
9. **Deleting is restricted upward and cascades downward:** a location in use by a sync or vault cannot be deleted; deleting a sync removes all it owns.
10. **Retention beyond the documents:** run history lines are kept for 1,000 runs per sync and finished transfers for 7 days. Neither number was specified.
11. **`synchronous = NORMAL`.** Safe against the app being killed; power loss can drop the last commits, each whole.
12. **Enumerations have no `CHECK` constraint**; the Rust types refuse unknown values instead.

## What surprised me

Candidates for SPEC §27; I did not edit it.

- **rusqlite is at 0.44 and its API has moved.** `ToSql::to_sql` now takes an `Assign` and returns `Result<()>`; `ToSqlOutput` is gone. `u64` and `usize` are only readable and writable with the `fallible_uint` feature. `ffi::Error::extended_code` is a `NonZero<i32>`. It bundles SQLite 3.55.0 and is MIT; SQLite is public domain. `make core-deny` passes with no change to `deny.toml`.
- **ARCHITECTURE §14 names "SQLite" and no crate.** The crate is `rusqlite` 0.44 with `bundled`, plus `serde`, `serde_json` and `thiserror` 2. §14 is not mine to edit.
- **Deleting a row that `ON DELETE RESTRICT` protects fails with extended code 1811** (constraint-trigger), not 787 (foreign-key). Both are mapped to `Error::InUse`.
- **`EXPLAIN QUERY PLAN` says `SCAN … USING INDEX` for a partial index**, which reads only the rows wanted. A test that greps plans for `SCAN` must allow it.
- **Someone else's `cargo fmt --all` reformats every crate**, including files mid-edit. Harmless, but re-read a file before a text replacement.
- **`core/Cargo.lock` at HEAD already listed `rusqlite`** before `core/Cargo.toml` at HEAD did, because another agent committed the whole lock file. For a few minutes HEAD did not build with `--locked`.

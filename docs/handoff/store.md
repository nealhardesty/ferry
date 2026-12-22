# Handoff: store

`core/crates/ferry-store`: the storage interface (ARCHITECTURE §6), the simulated store (§7.7),
the four layers (§6.4), the device-folder backend (§7.1), the probe and the conformance suite.

## What exists

| Path under `core/crates/ferry-store/src/` | What |
|---|---|
| `store.rs` | The `Store` trait (13 async methods and `abilities`), `WriteOptions`, `Precondition`, `ChangePage`, `Usage`, `ProbeReport`, and `StoreExt` (`read_all`, `write_bytes`, `list_all`, `try_stat`, …) |
| `path.rs`, `entry.rs`, `ability.rs`, `error.rs`, `body.rs`, `cancel.rs` | `RelPath`, `Entry`, `Timestamp`, `Abilities` and `NameRules`, `Error` with `ErrorKind` and `Reason`, `Body` and the stream types, `CancelToken` |
| `probe.rs` | One probe for every backend, through the interface alone |
| `walk.rs` | `walk_by_listing` (a walk for stores that can only list) and `remove_tree` (tests and scratch only) |
| `layer/` | `Names`, `Limit`, `Retry`, `Timeout`, and `stack(store, &LayerConfig)` |
| `backend/sim/` | `SimStore`: switchable abilities, faults, deterministic clock, log, snapshots |
| `backend/device/` | `DeviceStore` and the `FolderAccess` seam for iOS access windows |
| `testing/conformance.rs` | The suite: `conformance::run(&store).await.assert_passed()` |

`backend/drive/` is not mine; another agent is building it.

## How to run it

```
cargo test   --manifest-path core/Cargo.toml -p ferry-store
cargo clippy --manifest-path core/Cargo.toml -p ferry-store --all-targets -- -D warnings
```

A new backend is finished when this passes, after its own setup:

```rust
let store = MyStore::connect(…).await?;
let store = store.with_abilities(store.probe().await?.abilities); // if it probes
ferry_store::testing::conformance::run(&store).await.assert_passed();
```

Then wrap it for use: `ferry_store::layer::stack(Arc::new(store), &LayerConfig::default())`.

`the_probe_tests_the_volume_and_says_what_it_found` prints the probe's findings for the machine it
runs on (`-- --nocapture`).

## What is not done

- **The file coordinator** for the final move into a folder owned by another file provider
  (ARCHITECTURE §7.1). `FolderAccess` covers the access window only.
- **Android's storage access framework.** `DeviceStore` works on plain paths. A folder picked
  through the system picker on Android is a content URI and needs its own backend or a seam like
  the one planned for iCloud (ARCHITECTURE §6.5).
- **The device backend has only run on macOS**, on APFS. Linux, Android, iOS, FAT and exFAT
  volumes are untested. The non-Unix build has no stable IDs and no usage, and was not compiled.
- **The exclusive-rename fallback** (look, then rename) for file systems without the exclusive
  form was not exercised: APFS has it. The fallback has a gap between the look and the rename.
- **Timeout on `copy`** has no progress signal (ARCHITECTURE §6.4).
- **A probe that is killed** leaves its `.ferry-probe-<id>` folder at the root. The engine's
  filter should ignore that prefix, or a later probe should sweep old ones. Neither is built.
- **Whether a rename is one step** cannot be probed; the flag is taken from the declaration.
- **No change feed on device folders.** File-system events are for the app to deliver as a hint.

## What surprised me

All in SPEC §27 with today's date. The ones that will bite someone else:

- `tokio::fs::File::write_all` returns before the bytes are on disk. Flush before reporting a
  failure or the last chunk is lost.
- A value borrowed across an `.await` in an `async-trait` method must be `Sync`.
- The property test that drives the simulated store and a real folder with the same calls found a
  real difference on its first run (renaming a path to itself under another spelling). Keep that
  test: it is the evidence that engine tests on the simulated store mean anything.
- Two agents edited `core/crates/ferry-store/Cargo.toml` and `core/Cargo.toml` at once and the
  workspace did not parse for a while. I built from a copy to keep going.

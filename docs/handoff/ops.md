# Handoff: ferry-ops

The manual half of the core: everything Browse and the Transfers sheet call that is not sync.
Written 2026-12-22. Owner of `core/crates/ferry-ops/**`.

## What exists

One crate, depending only on `ferry-store` and `ferry-db`. One object, `Ops`.

| Area | Files | What it does |
|---|---|---|
| Queue | `src/queue/` | Copy, move, delete, verify, compress, extract, duplicate as persistent jobs (`transfer` table). Two at once; pause, resume, cancel; ask / replace / keep both / skip; restart leaves running jobs *interrupted* |
| Safe writes | `src/transfer.rs` | Temp name then rename; backup-swap replace; check after write; 1 MB pieces; hashes computed while streaming |
| Browse | `src/browse.rs` | List (sorted, paged, hidden switch, stale-while-revalidate cache with events), streamed listing, overlay for sync targets, folder view settings, recents, favourites |
| Immediate | `src/immediate.rs` | Rename, new folder, new file, checksum |
| Open and save | `src/open.rs` | Working copies in app storage, saved back against the version opened; small reads and writes as bytes |
| Archives | `src/archive.rs` | Browse a zip in place by ranged reads, extract all or a selection, compress as a stream. `zip` crate + `flate2` (pure Rust) |
| Search | `src/search.rs` | By name, streaming, cached folders first, stale hits retracted |
| Thumbnails | `src/thumbs.rs` | Scheduler, disk cache with eviction, memory-only for vaults. The pictures come from a `ThumbnailProvider` |
| Shape | `src/ops.rs`, `env.rs`, `event.rs`, `error.rs`, `types.rs`, `names.rs` | `Ops`, `Config`, `Stores`, the event stream, `OpsError`, `Item` |

The crate documentation (`cargo doc -p ferry-ops --open`) has a table with the call behind every
Browse and Operations item of ARCHITECTURE §9.2, and a runnable example. SPEC §9.7 states the rules.

## How to run it

```
cargo test  --manifest-path core/Cargo.toml -p ferry-ops
cargo clippy --manifest-path core/Cargo.toml -p ferry-ops --all-targets -- -D warnings
cargo test --release --manifest-path core/Cargo.toml -p ferry-ops --test timing -- --nocapture   # the numbers
cargo test --manifest-path core/Cargo.toml -p ferry-ops --test faults -- --nocapture             # run counts
```

The suite takes about 25 seconds; `archives` is most of it (one test writes 66,000 entries).
Two tests need `/usr/bin/zip` and `/usr/bin/unzip` and skip loudly without them.

## What ferry-ffi must do

- Build `Ops::new(db, stores, Config::new(data_dir))` and call `start()` once, inside the tokio
  runtime. Call `shutdown().await` before suspension.
- Implement `Stores`: `store(location)` opens (and should cache) the store of a location, with its
  layers; `local_path(location, path)` returns a real path for device locations so files open in
  place. `StoreMap` is a ready-made one for tests and the command line.
- Install a `ThumbnailProvider` (system thumbnail service for device files, Drive's thumbnail link
  for Drive). Without one, `thumbnail` answers `None`.
- For a sync target's folder, ask the engine for the overlay and pass it to `ListRequest::overlay`.
- Call `set_files_at_once(4 | 2)` when the network changes, `forget_memory_thumbnails(location)`
  when a vault locks.
- Forward `subscribe()` to the apps. On `OpsEvent::Lagged`, re-read what is on screen.
- Refresh a folder's listing when the Transfers sheet shows a job failed or cancelled: listing is
  where a file stranded by a cut-off replace gets its name back.

## Unfinished, unverified

- **Never run against a network store.** Everything is proven on the simulated store (with
  injected failures) and on real files in a temporary folder. S3, WebDAV, SMB and Drive have not
  been under this crate. Likely soft spots: the "already copied" rule on stores that cannot set a
  modified time (S3) compares the destination's clock with this device's, with five minutes of
  slack; zip browsing on a slow store makes one ranged read per 256 KB block touched.
- **The job report is in memory only** (last 50 jobs). After a restart a failed job still shows
  its first error and its counts, not the list of failed items or a verify's differences.
- **Resume re-plans**: it walks the selection again. No per-file journal. A 100,000-file job
  resumed pays the walk and one `stat` per file already copied.
- **A file larger than memory is fine; a selection larger than memory is not measured.** The plan
  holds one `Entry` per item in memory. Not measured beyond 66,000 files.
- **Temporary files left by a crash** (`.name.ferry-tmp-…`) are hidden, and a resumed job writes
  over its own, but nothing sweeps the orphans of a job that is never resumed. Backups
  (`.ferry-old-`) are put right at the next listing.
- **Zip only.** No tar, 7z, rar; no passwords (encrypted entries are refused and reported).
  Compress cannot resume: it starts the archive again.
- **Delete is the store's delete.** "On Drive, the store's trash is used" (SPEC §9.1) is the Drive
  backend's business; nothing here distinguishes it.
- **`TransferKind::Download` and `Upload`** exist in the database and are not used by this queue;
  they look like they belong to the system-transfer path (ARCHITECTURE §9.4).
- **Search walks the whole subtree** every time. No index.
- **No device was involved.** Timing is from a Mac.

## Asked of other crates

- **ferry-db**: somewhere to keep a job's per-item failures and a verify's differences (a
  `transfer_item` table, or a JSON column on `transfer`), so the report survives a restart.
- **ferry-db**: `thumb` records last use to the hour; fine, but then eviction order inside an hour
  is arbitrary. Documented in SPEC §27; no change asked unless it matters on a device.
- **ferry-store**: a `Reason::TooLarge` would let `unsupported.too_large` be a real reason; today
  the code is made in `ferry-ops` (`OpsError::with_detail`).
- **ferry-store (Drive)**: a way to get a file's thumbnail link, for the provider `ferry-ffi` writes.
- **ROADMAP §3**: two claims here deserve a `V-nn` row that I did not add, the file not being
  mine: the S3 "already copied" rule against a real bucket, and browsing a zip in place on SMB or
  S3 at a usable speed.

## What surprised me

- Failing a call *after* it took effect (`When::After` in the simulated store) found three real
  faults that failing it *before* never did. The every-call fault test is the most valuable file
  in `tests/`.
- A folder meeting a file deep in a tree needed the same rule as at the top, and the property
  test found the difference in two cases.
- `cargo` picked `zip` 9.10 for the requirement `9.2`; it brings `typed-path`, `nix` and
  `zeroize` even with default features off. `make core-deny` passes.
- The shared tree was unbuildable for a while (other crates mid-edit); a scratch workspace made
  from `git archive HEAD` with this crate symlinked in was the way through.

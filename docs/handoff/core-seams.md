# Handoff: core-seams

The core calls the iOS app was missing (docs/handoff/phase2-gaps.md §5), added 2026-12-24.
Everything here is additive at the UniFFI boundary: new calls, new records, new fields with
defaults, one new foreign trait. No existing call, record field, enum case or trait method
changed. Regenerate the Swift bindings (`make ios-bindings` or whatever `apple.sh` is under)
before using any of it.

Owned paths: `core/crates/**`, `core/tests/**`, this file. SPEC and ARCHITECTURE sections
edited: SPEC §6.14, §8.2, §9.6, §10.4, §17.5, §24.6, §27; ARCHITECTURE §6.1, §6.3, §7.2, §9.3,
§9.7.

## 1. The UniFFI surface, exactly

### 1.1 Thumbnails from the store

```
Core.store_has_thumbnails(location_id: i64) async throws -> bool
Core.store_thumbnail(location_id: i64, path: String, large: bool) async throws -> StoreThumbnail?
record StoreThumbnail { bytes: [u8], extension: String }      // "jpg" | "png" | "gif" | "webp"
```

- `Core.thumbnail(...)` is unchanged in signature and now asks the store first on a Remote
  location whose store draws pictures (Google Drive). When Drive has one, the app's
  `ThumbnailMaker` is **not called**; the answer is cached like any other thumbnail. When Drive
  has none, it goes on to the bounded fetch and the maker as before. **The app need not call
  `store_thumbnail` at all**; it exists for a caller that wants the bytes uncached.
- `store_thumbnail`: `large` = 1,024 px, else 256. At most 1 MiB. `None` means "no store
  picture; make one another way". Dropping the Swift task abandons the request.
- Inside a vault: `store_has_thumbnails` is always `false` and `store_thumbnail` always `None`,
  whatever the vault is kept on; both throw `Locked` (`vault.locked`) when the vault is locked.
  While the app is locked both throw `Locked`, code `core.app-locked`. `NotFound` for a
  location or a file that is not there.
- Below the boundary: `Store::thumbnail(path, pixels) -> Option<Thumbnail>` (default `None`),
  `Abilities.thumbnails` (a field, like `partial_listings`; not an `Ability` flag, not stored
  with the location, **not** in `StoreAbility`). `SimStore::set_thumbnail` for tests.

### 1.2 Search hits are rows

No new call. `SearchHit.item` now carries `mark`, `is_favourite`, `is_ferry_internal` and
`is_damaged` exactly as `browse` gives the same file in its folder. Hits that are Ferry's own
are **marked, not filtered** (SPEC §17.5 says the core marks and the app leaves out). The app
should drop `isFerryInternal` hits with the test it uses for a list.

```
BrowsePage.hidden_ferry_own: u32 = 0     // how many of hidden_count are Ferry's own
```

"N hidden" for a person is `hidden_count - hidden_ferry_own`. The app's second cached listing
to correct the count can go.

### 1.3 A vault unlocked to skip unreadable entries

```
Core.location_skips_unreadable(location_id: i64) async throws -> bool
SyncOverview.skipping_unreadable: bool = false
ConflictRecord.skipping_unreadable: bool = false     // only ever true for an open conflict
```

Refused while a side of the sync is in such a vault, **before anything is read or changed**,
kind `Locked`, code **`sync.locked.skipping_unreadable`** (`error_words` has a sentence):

| Call | Refused |
|---|---|
| `resolve_conflict(id, choice)` | every choice |
| `empty_sync_trash(sync)` | always |
| `remove_sync(sync, empty_trash: true)` | yes; with `false` the sync is removed |
| `exclude(sync, pair, path, is_folder, remove_copies: true)` | yes; with `false` it is allowed |

Not refused: `include`, `restore_trash`, `exclude` keeping copies. A locked vault is not
"skipping": the flags are false and the calls fail as `Locked` the way they always did
(`vault.locked`). Ask again on `VaultUnlocked` / `VaultLocked`.

### 1.4 Damaged rows

No new call. `BrowseItem.is_damaged` is the per-item answer. Refused with kind `Corrupt`, code
**`store.corrupt.damaged`** (path set; `error_words` gives the `damaged` sentence):

| Call | How it shows |
|---|---|
| `queue_copy`, `queue_move`, `queue_duplicate`, `queue_compress` | the job runs; that item is in `TransferReport.failures`; other items are done |
| `download`, `copy` (one file), `open_file` | the handle's `wait()` throws |
| `copy` of a folder holding one | `FileReport.skipped` has it with reason `damaged` |
| opening it as an archive | throws |

`queue_delete` and `delete` work. Rename is not refused (SPEC §10.4 allows it). The queue calls
are synchronous and cannot look at the store, so there is no refusal at queue time: grey the
actions out from `is_damaged`.

### 1.5 iCloud Drive

```
Core.set_cloud_drive(service: CloudDrive)                              // sync, no throw
Core.is_cloud_location(location_id: i64) throws -> bool                // sync
Core.cloud_status(location_id: i64, path: String) async throws -> CloudItem?
Core.cloud_download(location_id: i64, path: String) async throws       // Download Now; does not wait
Core.cloud_evict(location_id: i64, path: String) async throws          // Remove Download
Core.cloud_changed(paths: [String]) -> u32                             // sync; absolute paths; folders told

BrowseItem.cloud: CloudState? = nil      // filled by browse only, for a cloud location

protocol CloudDrive (foreign trait, Send + Sync):
  covers(path: String) -> bool                                         // sync; answer from memory
  items(folder: String) async throws -> [CloudItem]
  item(path: String) async throws -> CloudItem?
  begin_access(access: CloudAccess, path: String, other_path: String?) async throws -> u64
  end_access(token: u64)                                               // sync; never throws
  start_download(path: String) async throws
  evict(path: String) async throws
  keep_version(path: String, version_id: String, save_as: String) async throws

enum CloudAccess  { Read, Write, Delete, Move }
enum CloudContent { Downloaded, NotDownloaded, Downloading }
record CloudItem  { name, is_folder, size: u64?, modified_ms: i64?, content: CloudContent,
                    uploaded: bool, uploading: bool, percent: u8?,
                    conflicts: [CloudVersion] = [], error: String? = nil }
record CloudVersion { id: String, modified_ms: i64?, device: String? }
record CloudState { content: CloudContent, uploaded: bool, uploading: bool, percent: u8?, error: String? }
```

Error codes: `cloud.not-uploaded` (`Conflict`, retryable; `cloud_evict` while iCloud lacks this
version), `cloud.not-a-cloud-folder` (`Unsupported`; the three `cloud_` calls on a location the
service does not cover), `store.not_found` (`cloud_evict` of nothing). Both `cloud.` codes are
in `error_codes()`.

What the Swift implementation must do (all paths absolute, as the location's folder was given):

- **`covers`**: true for a folder inside an ubiquity container. Called when a location is
  opened and for every `browse`/`is_cloud_location`; keep it a prefix test in memory.
- **`set_cloud_drive` once, after `Core.start`, before the first folder is shown and before
  `run_due`.** Until then an iCloud folder is read as a plain device folder, in which a file
  that is not downloaded looks deleted: do not let a sync run first. Calling it rebuilds every
  device store, so late is safe for what comes after.
- **`items`/`item`**: real names only. For a file that is not downloaded report the size and
  modified time of its content (the metadata query's, or the URL's resource values), never the
  stand-in's. If iCloud does not yet know an item, leave it out: the core fails that listing as
  `Unreachable` (retryable) while a stand-in is on disk, and never guesses.
- **`begin_access`**: a coordinated read/write held open until `end_access(token)`. For `Read`
  return only when the content is on the device (a coordinated read downloads). `Move` gets both
  paths. `end_access` is called exactly once per returned token, from any thread, possibly long
  after (when the read's last byte has gone, or its stream was dropped).
- **`keep_version`**: copy the `NSFileVersion` to `save_as` (which does not exist), keep its
  modified time, mark it resolved. The core calls it during a listing for each version
  `items` reported under `conflicts`, with a name from the engine's conflict-copy namer
  (`a (conflict, Laptop, 2025-06-15 15.06).txt`). If it throws, the version stays held and is
  tried at the next listing.
- **Watcher** → `cloud_changed([absolute paths])`. The core forgets the listing of each item's
  folder in every location that shows it and emits `FolderChanged`.
- A device location on a covered folder: `open_file` no longer returns the file in place; it
  fetches a working copy through the store (which downloads). `local_path`-style shortcuts in
  the app must not read such a file directly either.

### 1.6 Command-line tool

`--skip-unreadable` moved from `ferry vault unlock` (where it could do nothing) to `ferry ls`,
`ferry cat` and `ferry get`.

## 2. What exists below the boundary

| Piece | Where |
|---|---|
| `Store::thumbnail`, `Thumbnail`, `Abilities.thumbnails` | `ferry-store/src/store.rs`, `ability.rs`, every layer, `backend/drive`, `backend/sim` |
| `ferry_store::own`: one definition of `.ferry-tmp-`, `.ferry-old-`, `.ferry-id`, `.ferry-trash` | `ferry-store/src/own.rs`; used by `ferry-ops/src/names.rs`, `ferry-engine/src/filter.rs` |
| `Reason::Damaged` (`damaged`) | `ferry-store/src/error.rs`; raised in `ferry-ops/src/queue/mod.rs` `uncarriable`, `open.rs`, `archive.rs`, `ferry-ffi/src/files.rs` |
| `prepare::refuse_skipping` | `ferry-engine/src/engine/prepare.rs`; called from `ops.rs` |
| `CloudStore`, `CloudFiles`, `CloudItem`… | `ferry-store/src/backend/device/cloud.rs` |
| `FakeCloud` | `ferry-store/src/testing/cloud.rs` |
| `CloudDrive`, the `cloud_` calls | `ferry-ffi/src/cloud.rs` |

## 3. How to run and test

```
make core-lint core-test core-doc docs-lint
cargo test --manifest-path core/Cargo.toml -p ferry-store --test cloud      # the cloud store
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib cloud::       # through the boundary
cargo test --manifest-path core/Cargo.toml -p ferry-engine --test engine spec_8_2 spec_10_4 spec_17_5
```

The run that closed this work, 2026-12-24, all four by me with a private target directory:
`make core-test` 1,270 passed, 0 failed, 50 ignored (the ignored ones need a server, a sign-in
or are benchmarks, and say so); `make core-lint` clean, every backend combination included;
`make core-doc` clean; `make docs-lint` sound over 55 files. `make core-deny` was not run: no
dependency was added. The iOS target was not built and the Swift bindings were not regenerated.

## 4. Not finished, not proven

- **Nothing here has met iCloud.** Every iCloud rule is proven against `FakeCloud`, which does
  what the documentation says iCloud does with `.name.icloud` stand-ins. Open under ⚠ V-24:
  whether current iOS leaves stand-ins at all or keeps dataless files under their own names
  (the store handles both; only the first is exercised); what replacing, renaming or deleting
  a stand-in file by path really does to the cloud item; whether a coordinated read blocks until
  the download is complete; how `NSFileVersion` conflicts behave. **Ask: ROADMAP §3's V-24 row
  should name these** (ROADMAP is the supervisor's).
- **The Swift `CloudDrive` is not written** (not my path).
- **iCloud conflicts are not in the Conflicts inbox**: they come out as conflict copies beside
  the file. SPEC §8.2 says so now.
- **A sync's temporary files are written inside the iCloud folder**, so iCloud may start
  uploading one. Correct, wasteful. Staging outside and a coordinated move in is not built.
- **"Release the local copy after upload"** (SPEC §8.2, per-sync choice) is not built.
- **`LocationKind::ICloud` still cannot be added or opened** (`store.backend.not-built`). An
  iCloud folder is a `Device` location that the service covers.
- **`BrowseItem.cloud` is not filled for the inside of a vault** kept in iCloud (the rows there
  are the vault's, not files iCloud knows by those names). The vault's reads do go through
  coordination.
- **`BrowseItem.cloud` costs one `items` call per page of `browse`** on a cloud location.
- **Drive thumbnails are proven against the fake Drive only.** That `thumbnailLink` ends in
  `=s<N>` and accepts another size is from Drive's documentation, unverified (V-03's row; a
  link without that ending is fetched as given). **Ask: a V row for it, or a line in V-03.**
- **No refusal at queue time for a damaged row**: the queue calls are synchronous. The item
  fails inside the job.
- **A vault unlocked to skip: `restore_trash` is not refused.** It renames one file back and
  deletes nothing, so it was left; say if it should be.
- `PlatformStore` (the old one-method proof) is untouched and unused.

## 5. What surprised me

In SPEC §27, dated 2026-12-24: the engine and the queue disagreed about `.ferry-old-`; a
damaged file "copied" successfully through `Core::copy`; the CLI flag that could do nothing;
two things learned building the iCloud stand-in. One more that is not a field note:

- Browsing **inside** a folder that Don't Sync This removed from a target is `NotFound`: the
  placeholder row is in the parent's listing only, with `source` pointing at the hub's folder,
  and the app must open the source, not the row's own path. The core test now says so
  (`a_mirror_that_would_delete_too_much_stops_and_an_excluded_folder_shows_as_a_placeholder`).

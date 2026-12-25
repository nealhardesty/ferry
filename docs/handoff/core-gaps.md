# Handoff: core-gaps

The gaps the iOS screens reported in the core's boundary, closed. Everything here is **additive**:
no call was renamed or removed, no signature changed, no case was added to an exported enum. New
record fields have defaults, so Swift code that builds those records still compiles.

Branch `phase-1`. Owner of `core/`, `mk/core.mk` and this file.

## 1. New calls, for the app

Every call is a method of `Core` unless it says otherwise. Signatures are the Rust ones; in Swift
the names are camel-cased and `Result<T, FerryError>` is `throws`.

### Saving a large file (gap 1)

```
async fn begin_save(location_id: i64, path: String, opened: Option<FileVersion>,
                    mode: SaveMode, size: Option<u64>) -> Result<Arc<SaveStream>, FerryError>

SaveStream:  fn changed() -> bool
             fn written() -> u64
             fn piece_limit() -> u64                       // 8 MiB
             async fn write(bytes: Vec<u8>) -> Result<(), FerryError>
             async fn commit() -> Result<SaveResult, FerryError>
             fn abort()
```

*Use:* the editor's Save for any text over `SMALL_LIMIT`, and for **every** file inside a vault.
Pass `opened` = the `FileVersion` that `read_small`/`open_file` gave (or `nil` for a new file) and
the same `SaveMode` as `save_small`. Check `changed()` first: with `IfUnchanged` and a changed
file, show the three offers without sending anything. Otherwise slice the text into pieces of at
most `piece_limit()`, `write` each (it waits when two are queued: that is the back-pressure), then
`commit`. The `SaveResult` is `save_small`'s. `abort()`, or dropping the object, gives the save up
and the old file stays. A second `write` after `commit`/`abort` is `Conflict`, code `save.ended`.

*Why a stream and not `save_from_path`:* a path means the decrypted file exists on disk for as
long as the upload takes, protected area or not; a stream means it never exists. The pieces go
into the store's own write (for a vault, into the encrypting writer), with `write_safely`'s
temporary name and precondition, so the file there is the old one until the new one is whole.

### Queued import (gap 2)

```
fn queue_import(local_paths: Vec<String>, dest_location_id: i64, dest_folder: String,
                clash: ClashPolicy) -> Result<TransferRecord, FerryError>
```

*Use:* for files picked, dropped or shared into the app. Copy them into the app's own storage
first (a picker's access ends with the call that granted it), pass the full paths, and delete the
copies when the job is `Done`. It is a queue job like `queue_copy`: same events, pause, resume,
cancel, `answer_clash`. `kind` is `Upload`, `source_location_id` is `nil`, `source_paths` are the
paths given. Folders come with everything below them. Into a vault the paths are kept in memory
only, so that job does not survive the app closing.

### Sync marks and favourites on Browse rows (gaps 3 and 8)

No new call for marks: **every `BrowseItem` from `browse` already carries `mark`**, and now it is
filled for hubs as well as targets, from the database alone (no store call). `Synced`,
`WaitingToUpload`, in a mirror's target `WaitingToDownload`, `Skipped` for filtered files;
`Conflict`, `NotOnThisDevice`, `KeptNotSyncing` as before. The table is in SPEC §17.2 and
`ferry-ffi/src/marks.rs`.

```
BrowseItem.is_favourite: bool                    // new field, default false
async fn is_favourite(location_id: i64, path: String) -> Result<bool, FerryError>
```

*Use:* the row menu reads `is_favourite` to say Add or Remove. `is_favourite(…)` is for an item
that did not come from a listing (a search hit, the file a viewer has open).

### Runs the app did not start (gap 4)

```
SyncRun:  fn sync_id() -> i64            // new
          fn run_id() -> Option<i64>     // new: None until the engine has opened the run
          fn trigger() -> RunTrigger     // new
          fn is_cancelled() -> bool      // new
          fn is_finished() -> bool       // new
          fn id(), fn cancel(), async fn wait()   // as before
fn running_syncs() -> Vec<Arc<SyncRun>>
```

*Use:* `run_due`'s handles now say which sync each is. `running_syncs()` returns a handle for
every run in progress, whoever started it; call `cancel()` on it. A handle leaves the list when
its run ends.

### Why a run is waiting for approval (gap 5)

```
async fn pending_approval_detail(sync_id: i64) -> Result<Option<PendingApproval>, FerryError>

PendingApproval { run: RunRecord, pairs: Vec<PairOutcome>, guards: Vec<PendingGuard> }
PendingGuard    { pair_id: i64, location_id: Option<i64>, guard: SyncGuard }
SyncGuard       { code, side, removes, files, percent, needed, available, message }   // as before
```

*Use:* the Approve sheet. It reads what the stopped run recorded and starts nothing, so it works
after a restart and for a run nobody watched. `guards` is every guard flat; `pairs` is per target.
Approve with `approve_run(run.id)` as before. `pending_approval` is unchanged.

### Next run (gap 6)

```
SyncOverview.next_run_ms: Option<i64>             // new field, default None
async fn next_sync_run(sync_id: i64) -> Result<Option<i64>, FerryError>
```

*Use:* "Next run at 02:00". `nil` means nobody can know (no schedule, or switched off): show
nothing. A time not after now means the run is owed: show "due", not a time in the past.

### A run, target by target (gap 7)

```
async fn sync_run_pairs(run_id: i64) -> Result<Vec<PairOutcome>, FerryError>
```

*Use:* the history detail of a sync with several targets: one row per target with its own result,
detail, guards, plan numbers and counts. Empty for runs made before schema 2.

### Thumbnails of remote files (gap 9)

```
ThumbnailRequest.source_bytes: Option<Vec<u8>>    // new field, default None
ThumbnailRequest.local_path                        // now also set for remote pictures
```

*Use:* in `ThumbnailMaker.make`: if `local_path` is set, draw from that file as today (it may now
be a temporary copy the core fetched; do not keep or return that path, answer with `bytes` or a
file of your own). If `source_bytes` is set (a file inside a vault), decode those bytes in memory
and answer with `bytes`. If both are `nil` the core fetched nothing: answer `nil`.

What the core fetches: for the 256-pixel size of a JPEG larger than 128 KB, the first 128 KB, from
which it takes the EXIF preview (with the picture's orientation written into it); any picture
(jpg, jpeg, png, gif, webp, heic, heif, bmp, tif, tiff) of at most 4 MB, whole; nothing else. Not
built: HEIC's embedded preview, RAW, video, and the "up to 20 MB on Wi-Fi" rule of SPEC §9.6.

### A folder as a sync's side (gap 10)

```
async fn add_sync_folder(location_id: i64, path: String, create_folder: bool)
        -> Result<LocationRecord, FerryError>
async fn sync_folders(location_id: i64) -> Result<Vec<LocationRecord>, FerryError>

LocationRecord.hidden: bool                        // new fields, defaults false / None / None
LocationRecord.parent_location_id: Option<i64>
LocationRecord.parent_path: Option<String>
```

*Use:* when the user picks a subfolder for a side, call `add_sync_folder(place, path, isTarget)`
and put the returned `id` in the `SyncDraft` (or `add_sync_target`). Do **not** call
`add_location` for it. The parent can be any location, the inside of a vault included.

**The app must do two things**, because `locations()` returns hidden ones too:

1. Filter `hidden` out of every list of places (Browse, pickers, Places).
2. Show a side whose location is hidden as its parent's name and `parent_path`.

Unused ones are removed by the core (when a sync or target is removed, after an hour; all of them
at start). `location_use` and `remove_location` on the parent count syncs that use its folders;
`remove_vault` likewise.

### Error codes (gaps 11 and 12)

```
const TLS_UNTRUSTED = "store.tls.untrusted"
fn error_words(code: String) -> Option<String>      // free function
fn error_codes() -> Vec<ErrorCode>                  // free function
ErrorCode { code: String, family: String, words: String }
RunItemRecord.error_message: Option<String>         // new field, default None
```

*Use:* an untrusted certificate is `ErrorDetail.code == "store.tls.untrusted"` from every backend
that speaks TLS (S3, WebDAV, Drive; they share one client) and every call (`test_connection*`,
`add_connection`, browsing). Stop matching message text.
For a failed item show `error_message` (or your own string for `error_code` when you have one);
`error_words(code)` gives words for any code, a transfer's `error_code` included. The decision and
the table are ARCHITECTURE §5.1.1 and `ferry-ffi/src/codes.rs`.

## 2. What exists below the boundary

- `ferry-db`: schema 2 (`0002_sub_locations_and_run_pairs.sql`): `location.hidden`,
  `parent_location_id`, `parent_path`; table `run_pair`. Tested from a schema-1 file.
- `ferry-store`: `layer::Subtree` (a folder of a store as a store), `Reason::UntrustedCertificate`.
- `ferry-ops`: `Ops::begin_save` / `SaveStream`, `Ops::import`, `DEVICE_FILES`.
- `ferry-engine`: `PairOutcome`, `Engine::pair_outcomes`, `Engine::next_run`,
  `trigger::next_scheduled`; bench `engine_memory_on_disk`.
- `ferry-cli`: `ferry save`, `ferry import`, `ferry errors`; `sync add|set` take
  `LOCATION:FOLDER`; `sync show` prints guards and the next run; `sync history --run N --targets`;
  `location list --all`.
- `mk/core.mk`: `core-lint` now ends with `core-lint-features` (Clippy on the store and the API
  with no backend and with each alone; `BACKEND_FEATURES="s3 drive"` for some).

## 3. How to run it

```
make core-lint            # fmt check, clippy on the workspace, then the feature matrix
make core-test
make core-bench           # the third measure is engine memory on disk
cargo test --manifest-path core/Cargo.toml -p ferry-ffi
cargo test --manifest-path core/Cargo.toml -p ferry-cli --test cli
```

What ran on 2026-12-23, on a Mac, and how it ended:

| Check | Result |
|---|---|
| `make core-test` | 1,183 passed, 0 failed, 50 ignored (the ignored are the store tests that need containers, the benches, and doc examples) |
| of which `ferry-ffi` | 152 unit + 2 |
| of which `ferry-cli` | 25 unit + 24 end to end (6 new) + 1 that skips without the official Cryptomator tool |
| of which `ferry-ops` | 13 unit + 119 in 11 files (`save` 8, `import` 7) |
| of which `ferry-engine` | 35 unit + 41 + 2 + 76 + 2 |
| of which `ferry-db` | 98 + 1 |
| `make test-stores` (containers up) | S3 9, SMB 23, WebDAV 8: all passed |
| `make core-lint` (with the feature matrix), `make cli-lint`, `make core-deny`, `make core-audit`, `make secrets-check` | pass |
| `cargo build -p ferry-ffi --target aarch64-apple-ios` | builds |
| `make bindings-swift` | generates; the new calls and the defaults on the new fields are in the Swift |
| `make core-bench` | all three measures inside their targets (a third run of the memory measure: 139.6 MB peak, 239 MB resident) |
| `make docs-lint` | every citation from `core/` and the three documents resolves; it fails on one line that is not this work's, `apple/FerryTests/PlaceVisibilityTests.swift:7`, which cites a section 16.5 of the SPEC that does not exist yet |

Not run: anything on a device or simulator; `make test-drive` (needs a Google account);
`make cli-official` (needs the official tool); the Keychain test (`FERRY_TEST_KEYCHAIN=1`).

## 4. Memory (gap 14)

Release, Apple M4 Pro, 100,000 files a side, database on disk, two `DeviceStore`s over temp trees,
`cap` as a counting global allocator in the bench binary:

| | |
|---|---|
| Rust heap between runs | 0.3 MB; flat across 6 previews and 3 runs |
| Peak in a preview or an unchanged run | 120.6 MB |
| Peak in the first run | 139.6 MB |
| Process peak RSS (two runs of the bench) | 171 and 243 MB |
| Process peak footprint (two runs) | 219 and 327 MB |

No unbounded growth was found, so nothing was "fixed". The 413 → 500 MB in the engine handoff was
the in-memory stores plus the allocator keeping freed pages. The target (150 MB) is met with 10 MB
to spare at 100k files; it will not be met much above that. Known waste, not removed: the planner
clones every path as a key (`plan/mod.rs`, `hub_keys`/`target_keys`). SQLite's own memory is not in
the heap figure. Nothing was measured on a device.

## 5. Unfinished, and the proper fixes

- **Gap 10 is the flag, not the model.** A side is still a location. The proper fix is a `root`
  path beside the location on `sync` (hub) and `sync_pair` (target), the engine opening
  `layer::Subtree` of the location's store, and no hidden rows. It rebuilds two tables and touches
  every query that reads a side, the overlap check, the marker and the trash paths; ARCHITECTURE §8
  says why it waited. Migration from the flag: for each hidden location, set the root from
  `parent_path`, point the side at `parent_location_id`, delete the row.
- **Hidden locations can still be renamed or removed through the API** by an app that asks; the
  calls do not refuse a hidden id. Harmless (an unused one is swept anyway), but not guarded.
- **Thumbnails:** HEIC previews, RAW, video frames, and the 20 MB-on-Wi-Fi rule are not built.
  V-16 stays open: the EXIF reader was proven on made-up JPEGs, not on files from real cameras.
  The design for the rest: the same `thumb_source::fetch`, one more arm per format (HEIC: read the
  `meta` box from the head, find the `thmb` item's extent, range-read it), and an `on_wifi` flag
  from `DeviceEnvironment` to raise `WHOLE_LIMIT` to 20 MB.
- **`running_syncs` is per process.** The CLI has no use for it (one command, one process).
- **The planner's memory** per file was measured, not reduced.

## 6. What surprised me

- **A cancelled write to a device folder could leave its temporary file behind for good.** Not new
  with this work: any cancelled copy could do it. The device store makes the file on a blocking
  thread, the cancelled call was dropped, the caller's clean-up ran first and found nothing, and
  the thread then made the file. Found because one save test failed once under `make core-test`;
  reproduced with a test that gives up 300 saves; fixed in
  `ferry-store/src/backend/device/mod.rs` (`Unwanted`). SPEC §27 has the note.

- Adding migration 2 made every new database get a `before-v2` backup of nothing. Fixed in
  `migrate.rs`.
- `cargo clippy --workspace` never sees a backend built alone; the first run of the feature matrix
  failed on dead test code in `ferry-store/src/backend/net/mock.rs` under `drive` only.
- `SyncOverview`, `LocationRecord`, `BrowseItem`, `RunItemRecord` and `ThumbnailRequest` are built
  by hand in Swift previews: a new field without `#[uniffi(default)]` breaks the app's build.
- RSS after a peak is the allocator's, not the engine's; two identical runs differed by 70 MB.
- `core/Cargo.toml` had another agent's uncommitted reorder in the working tree while I added a
  dependency; I committed only my line through a private index and left theirs alone.

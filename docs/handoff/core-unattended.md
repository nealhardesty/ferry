# Handoff: core-unattended (phase 3, the core side of unattended sync)

What the core now does about syncs that nobody starts by hand, and exactly what the app calls.
The rules are in SPEC §5.7 (what is owed), §5.8 (standing), §15.4 (one wake), §21.4 (notices) and
§14.6 (the log); how it is built is in ARCHITECTURE §9.7, "Background, as built".

Everything here is additive to the UniFFI surface. Two things can break a build that does not
change: `Event` has a new case, `NoticesWaiting { count }`, so an exhaustive `switch` over `Event`
in Swift needs it; and the database is schema 3 (migration `0003_notices`, a backup
`before-v3` is taken on first open as for every migration).

## 1. The background calls

All are methods of `Core`. Times are Unix milliseconds.

```
fn  run_due_until(request: DueRequest) -> Result<Arc<DueRun>, FerryError>
async fn due_report(request: DueRequest) -> Result<DueReport, FerryError>     // the same look, starts nothing
async fn sync_standing(sync_id: i64) -> Result<SyncStanding, FerryError>
async fn sync_standings() -> Result<Vec<SyncStanding>, FerryError>            // every sync, in list order
async fn take_notices(limit: u32) -> Result<Vec<NoticeRecord>, FerryError>
fn  notices_waiting() -> u32
fn  note_changed(location_id: i64)                                            // a watcher saw something
```

`DueRun` (an object): `id() -> u64`, `expire()`, `cancel()`, `is_finished() -> bool`,
`async wait() -> Result<DueReport, FerryError>`.
`SyncRun` gained `expire()`: as `cancel()`, but the run ends *waiting* / `out_of_time`.

```
enum WakeKind { AppOpened, Timer, BackgroundRefresh, BackgroundProcessing, Automation }

record DueRequest {
  wake: WakeKind,
  deadline_ms: Option<i64>,   // when the system wants the work finished; None = no limit
  sync_id: Option<i64>,       // only this sync, due or not (Run Now, a Shortcuts action naming one)
  in_background: bool,        // true leaves syncs that cannot run in the background alone
}
record DueRan {
  sync_id, run_id: Option<i64>, trigger: RunTrigger, result: Option<RunResult>,
  detail: Option<String>, error_code: Option<String>,
  cut_off: bool,              // ended by the deadline: result Waiting, detail "out_of_time"
  needs_approval: bool, counts: RunCounts,
}
record DueWaiting {
  sync_id, trigger: RunTrigger,
  reason: String,             // see the table below
  owed_since_ms: Option<i64>, retry_at_ms: Option<i64>,
}
record DueReport {
  started_ms, ended_ms, ran: Vec<DueRan>, waiting: Vec<DueWaiting>,
  cut_off: bool,
  next_wake_ms: Option<i64>,  // earliest begin date for the next background task; None = nothing to wake for
  wants_power: bool, wants_network: bool,   // for BGProcessingTaskRequest's two flags
  notices_waiting: u32,
}
```

`DueWaiting.reason` is one of: a condition code of SPEC §16.3 (`offline`, `not_on_wifi`,
`wrong_wifi`, `not_charging`, `no_tailscale`, `low_power`); the detail of the last waiting run
while its retry time has not come (`unreachable:hub`, `locked:target`, ...); `retry_later`;
`running`; `needs_approval`; `foreground_only`; `out_of_time` (not started, too little time
left); `cancelled`; and `due`, from `due_report` only.

Which syncs a wake considers: `AppOpened` adds the on-open trigger; `Automation` with no
`sync_id` runs the syncs that have the automation trigger, plus whatever is owed; a `sync_id`
runs that one sync with trigger `Automation` (wake `Automation`) or `Manual` (any other wake).
A named sync that is switched off fails `wait()` with code `sync.sync_disabled`.

### Call order for a wake

1. `set_utc_offset_minutes(...)` (daily schedules are local time) and `report_environment(...)`
   with what the device says now. Conditions are judged from the last report, nothing else.
2. `let due = core.run_due_until(DueRequest(wake:, deadline_ms:, sync_id: nil, in_background: true))`
3. In the task's expiration handler: `due.expire()`. It returns at once; `wait()` then returns
   within the grace the core kept back (a tenth of the window, 0.5 to 3 s).
4. `let report = try await due.wait()`.
5. Schedule the next background task with `earliestBeginDate = report.next_wake_ms`,
   `requiresExternalPower = report.wants_power`, `requiresNetworkConnectivity = report.wants_network`.
6. If `report.notices_waiting > 0`, `take_notices(20)` and post them.
7. Complete the task: success unless `wait()` threw.

With the app open, the same call with `wake: .timer` (or `.appOpened` on foreground) and
`in_background: false`, no deadline. `run_due(on_open)` still exists and does the same without a
report. On-change syncs need no call: the core runs them itself once a change has been quiet
for the trigger's delay; the app only forwards what its folder watchers see with
`note_changed(location_id)` (`cloud_changed` already does this for iCloud Drive).

## 2. Standing

```
enum StandingState { Off, Running, NeedsApproval, Waiting, Overdue, Due, Scheduled, Idle }

record SyncStanding {
  sync_id, state: StandingState,
  trigger: Option<RunTrigger>,        // the trigger a run is owed for
  owed_since_ms: Option<i64>,
  overdue_at_ms: Option<i64>,         // when it is, or will be, overdue: known in advance
  overdue: bool,                      // may be true together with state Waiting
  overdue_notice: Option<String>,     // the identifier the overdue notice will carry
  waiting_for: Option<String>,        // a code of SPEC §16.3
  retry_at_ms: Option<i64>,
  next_run_ms: Option<i64>,           // the schedule's next firing
  runs_in_background: bool,
  foreground_reason: Option<String>,  // "no_trigger" | "picked_folder" when it does not
}
```

- Ask after `SyncsChanged`, `SyncRunFinished` and `EnvironmentChanged`; it is one database read
  per sync.
- **Overdue notification without being woken:** for each sync with `overdue_at_ms` in the
  future, schedule a local notification at that time with identifier `overdue_notice`
  (`overdue.sync:<id>:owed:<firing ms>`), and replace or remove it whenever the standing
  changes. If the core is running at that moment it raises a notice with the same identifier.
- The "Syncs in background" / "Syncs when open" label is `runs_in_background`.

## 3. Notices

```
enum NoticeKind { Overdue, NeedsApproval, Conflict, RunFailed, NeedsSignIn, LockedVault, RunFinished }

record NoticeRecord {
  id, kind: NoticeKind,
  identifier: String,        // "<kind>.<subject>", stable: use as the UNNotificationRequest identifier
  sync_id: Option<i64>, sync_name: Option<String>, run_id: Option<i64>,
  connection_id: Option<i64>, vault_id: Option<i64>,
  detail: Option<String>,    // a reason or error code; never a file name
  count: u64,                // conflicts, or files moved
  raised_ms,
}
```

`take_notices` marks what it returns as taken in the same transaction: each notice is handed
over once, ever, including across restarts. Call it on `Event::NoticesWaiting { count }`, when a
report's `notices_waiting` is not zero, and once after `Core.start`. Only unattended runs
(scheduled, on change, automation) raise notices. Settings: `sync.notify_overdue`,
`notify.needs_approval`, `notify.conflict`, `notify.run_failed` (also covers needs sign-in),
`notify.locked_vault` (all on), `notify.run_finished` (off).

## 4. The log

```
fn  log_info() -> LogInfo                         // { folder, files: u32, bytes: u64, detail: "normal"|"detailed" }
async fn export_log(destination: String) -> Result<LogExport, FerryError>   // { path, bytes, lines }
fn  clear_log()
fn  log_note(area: String, message: String)       // the app's own line, area "app.<area>", scrubbed like any other
```

`export_log` writes one text file (oldest line first, a header line on top) to `destination`, a
full path the app chooses, replacing what is there; code `log.export.failed` when it cannot.
`<support>/logs/` holds `ferry.log` and up to nine older files of 2 MB. The setting
`diagnostics.log_detail` now does something: `detailed` adds debug lines with the paths a sync
touched (never inside a vault).

## 5. Line comparison (SPEC §6.22)

```
async fn compare_conflict(conflict_id: i64, context_lines: u32) -> Result<TextComparison, FerryError>
async fn compare_files(left_location_id: i64, left_path: String,
                       right_location_id: i64, right_path: String,
                       context_lines: u32) -> Result<TextComparison, FerryError>
fn compare_text(left: String, right: String, context_lines: u32) -> TextComparison   // free function

enum CompareStatus { Same, Different, TooLarge, NotText }
enum DiffLineKind { Unchanged, Removed, Added }
record DiffLine { kind, left_line: Option<u32>, right_line: Option<u32>, text: String }   // numbers from 1; text has no line ending
record DiffHunk { left_start: u32, left_count: u32, right_start: u32, right_count: u32, lines: Vec<DiffLine> }
record TextComparison {
  status, left_lines: u32, right_lines: u32, added: u32, removed: u32,
  only_line_endings: bool, coarse: bool, hunks: Vec<DiffHunk>,
}
```

Left is the hub's version, right the target's (the conflict copy when both were kept). `TooLarge`
(over 1 MB) and `NotText` are answers with no hunks, not errors. Errors: `NotFound` when a version
is gone, `Unsupported` / `compare.folder` for a folder conflict, `Locked` for a locked vault.
Three lines of context is the usual choice.

## 6. The Ferry PIN (SPEC §14.3)

```
async fn pin_state() -> Result<PinState, FerryError>               // { is_set, wrong_tries: u32, wait_until_ms: Option<i64> }
async fn set_pin(current: Option<String>, new_pin: String) -> Result<PinCheck, FerryError>
async fn check_pin(pin: String) -> Result<PinCheck, FerryError>
async fn remove_pin(current: String) -> Result<PinCheck, FerryError>
async fn forgive_pin_tries() -> Result<(), FerryError>             // biometrics recognised their user
async fn discard_pin_record() -> Result<(), FerryError>            // a record found at launch with the lock off

record PinCheck { ok: bool, waiting: bool, wrong_tries: u32, wait_until_ms: Option<i64> }
```

- A wrong PIN is `ok: false`, not an error. `waiting: true` means the PIN was not looked at.
- Error codes: `pin.invalid` (not 6 to 12 ASCII digits; not a try), `pin.not_set`, `pin.needed`
  (`set_pin` with no `current` while one is set), `pin.lock_is_on` (`discard_pin_record` while
  `security.app_lock` is true), `pin.failed` (the record is damaged beyond checking).
- The record lives in the app's `SecretStore` under `app.pin`, the count under `app.pin.tries`.
  The app's Keychain items for those two names should be `WhenUnlockedThisDeviceOnly`.
- **The record's format is the core's own** (JSON: `v`, `log_n`, `r`, `p`, `salt` and `hash` as
  hex). A PIN set by the app's own check (`PinVerifier`) is in another Keychain item and another
  format: moving to the core means either asking for the PIN once and calling `set_pin(nil, pin)`
  after the old check accepts it, or keeping the old verifier until the user next changes the PIN.
- `set_pin` and `check_pin` take about as long as scrypt at N 16384 does on the device.

## 7. The command-line tool

- `ferry due list|run|notices` with `--network`, `--wifi`, `--battery`, `--low-power`,
  `--tailscale`, `--opened`, `--automation`, `--background`, `--sync`, `--deadline <seconds>`.
- `ferry diff <location>:<path> <location>:<path>` and `ferry diff --conflict <n>`, `--context <n>`;
  status 24 when the files differ or were not compared.
- `ferry sync due` is unchanged.

## 8. Scanning from a change feed (SPEC §6.23)

Nothing for the app to call. A side that is a folder on a store with a change feed (Drive) is
scanned from the listing kept in `scan_entry`/`scan_state` (schema 4) and the feed, when that is
provably what a walk would give; otherwise it is walked. The code is
`ferry-engine/src/engine/feed.rs`; `EngineConfig.change_feed` switches it off, and
`feed_full_every_ms` (7 days) and `feed_full_every_scans` (50) set how often a walk is made
anyway. A plan that would trash or remove anything is never carried out from a feed listing: both
sides are walked and the plan is made again.

`ferry-store`: `Change::Gone { store_id }` is new (an identity that left, path unknown), and
`Change::path()` now returns an `Option`. The simulated store's feed now carries every edit,
changes of time and of flags included.

## 9. Tailscale (SPEC §8.8)

**The app must report `DeviceEnvironment.tailscale_addresses` from VPN interfaces only** (`utun*`
on iOS), never from the mobile interface: carriers use 100.64.0.0/10 too. An empty list means
"Tailscale is off"; not having reported at all means "unknown", which the core treats as up.

- A connection whose only address is a tailnet host is not opened while Tailscale is off:
  `store.unreachable.tailscale_off` at once, from Browse and from a sync alike.
- A sync through it waits with detail `tailscale_off:hub` or `tailscale_off:target`; the words
  for the code `tailscale_off` are in `codes` ("Tailscale is off."). The button that opens
  Tailscale is the app's.
- `sync_standing` says `tailscale_off:<side>` in place of `unreachable:<side>` for a home-and-away
  connection that did not answer while Tailscale was off.
- Not built: which address is in use (the mark in Browse).

## 10. Files the system transfers (SPEC §15.5, ARCHITECTURE §9.4)

Built and tested against a stand-in; **no app calls it yet**, and nothing of it has run on a
device.

```
protocol SystemTransfers {            // the app implements; one background URLSession
  func begin(request: SystemTransferRequest) async throws   // returns when the system has TAKEN it
  func cancel(transferId: Int64) async throws               // returns when it is STOPPED
}
core.setSystemTransfers(service)                       // every launch, straight after start
core.handOverTransfers(syncId, limit) -> [SystemTransferRecord]
core.systemTransferProgress(transferId, bytesDone)
core.systemTransferFinished(transferId, outcome) -> SystemTransferRecord
core.systemTransfers(syncId?, liveOnly) -> [SystemTransferRecord]
core.cancelSystemTransfer(transferId) -> SystemTransferRecord
```

- `SystemTransferRequest`: `transfer_id`, `sync_id`, `upload`, `method`, `url`, `headers`
  (send exactly these), `local_path` (an upload's body: use an upload task *from a file*; `nil`
  for a download), `name`, `size`, `good_until_ms`. **It is a permission.** Do not log it. Put
  `transfer_id` in the task's `taskDescription`, so a later launch can report it.
- `SystemTransferOutcome`: `http_status` (`nil` = no answer), `error` (the system's words, logged
  scrubbed), `downloaded_path` (where `didFinishDownloadingTo` left the file: call
  `systemTransferFinished` **inside** that delegate call, or move the file somewhere the core can
  read first; the core removes it).
- States: `prepared`, `handed`, `done`, `failed`, `withdrawn`. `error_code` says why:
  `http_<status>`, `no_answer`, `destination_taken` (HTTP 412, or the path was taken),
  `source_changed`, `not_arrived`, `size_mismatch`, `content_mismatch`, `unverified`, `expired`,
  `not_taken`, `run_starting`, `cancelled`.
- When to hand over: a wake's report left a sync waiting as `out_of_time`, or there is no time
  for a run. `handOverTransfers` returns nothing when the sync is running, off, awaiting approval,
  held by a condition, or has no new file between a plain device folder and S3 or Drive.
- After a launch: compare `systemTransfers(nil, liveOnly: true)` with the session's tasks, and
  report any the session lost with an empty outcome.
- A run of the sync cancels what the system holds for it, through `cancel`, and **does not start
  if `cancel` throws** or no service was handed over (`transfers.system.busy`). Background,
  scheduled and on-change starts skip the sync instead (`DueWaiting.reason == "handed_over"`).
- Not built: vaults (a file going into a vault is never handed over), resuming a Drive session,
  refreshing a Drive download token.

## 11. Self-test

`SelfTestCheck.platformStores` now also asks the iCloud service for the items of every folder it
keeps, and its note ends `iCloud: no service`, `iCloud: service in place, no folder of it added`
or `iCloud: 1 folder(s) listed, 2 item(s)`. `PreviewCore.swift` still says "none provided".

Asked for and not done: `cloud_status` saying "unchanged since" (the core would only be repeating
what the app told it through `cloud_changed`, and the poll exists because that is not trusted);
`LocationKind::ICloud` stays unbuilt, since a folder in iCloud is a device location the service
covers.

## How to run the tests

```
cargo test --manifest-path core/Cargo.toml -p ferry-engine --test feed --test handoff
cargo test --manifest-path core/Cargo.toml -p ferry-engine --lib feed
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib system_transfers
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib tailscale
cargo test --manifest-path core/Cargo.toml -p ferry-engine --lib schedule
cargo test --manifest-path core/Cargo.toml -p ferry-db notices
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib background
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib log::
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib compare
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib pin
```

## What is not proven

- How often iOS gives a background task, and for how long (V-07, V-08): the core is told a
  deadline and keeps it; nothing here was measured on a device.
- The overdue margin (a quarter of the schedule's gap, 1 to 6 hours) and the retry delays are
  choices, not measurements.
- On change is remembered in memory: a change reported just before the process is killed is
  found by the next scheduled or on-open run, not by an on-change run.
- The change feed has met a simulated store and a fake Drive only (V-03). The by-hand test
  `a_store_that_listed_nothing_hears_what_changed` in `ferry-store/tests/drive/live.rs` was
  written and never run: there is no sign-in here.
- System transfers: nothing ran on a device or against a real S3 or Drive. Whether a background
  `URLSession` sends the headers of a Drive session upload as given, and what it does with a
  412, is unknown.
- The feed's limits (7 days, 50 scans, 1,000 changes plus a quarter of the listing) and the
  12-hour life of a pre-signed address are choices.

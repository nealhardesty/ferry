# Handoff: api

`core/crates/ferry-ffi/` (the one API of the core) and `core/crates/ferry-cli/` (the `ferry`
command on top of it). ARCHITECTURE §9.7 lists every exported call by group; SPEC §24.6 is the
command-line tool. This file is what those two do not say.

## What exists

| Path | What |
|---|---|
| `ferry-ffi/src/core.rs` | `Core`: start, stop, environment, app lock, the shared state every call group hangs off |
| `…/registry.rs`, `backends.rs` | The store registry: one open store per location, layers per connection, secrets fetched at open. SMB, S3, WebDAV and Drive open; iCloud answers `store.backend.not-built` |
| `…/connections.rs`, `locations.rs`, `accounts.rs`, `settings.rs` | Setup |
| `…/vaults.rs` | Detect, create, add, unlock, lock, idle lock, kept and unattended passwords, the notices |
| `…/files.rs` | File calls that act at once: list, stat, small reads and writes, download, upload, copy, delete |
| `…/ops.rs`, `thumbs.rs` | `ferry-ops` through the boundary: the transfer queue, Browse, search, thumbnails; its `Stores` trait over the registry |
| `…/working.rs` | Opening a file to a working copy and saving it back; small reads; archives |
| `…/syncs.rs` | Syncs as records, the engine (built on first use), its `Stores` over the registry |
| `…/sync_runs.rs` | Preview, runs and approval, history, conflicts, trash, exclusions, the merged listing, what is due, the overlay `browse` uses |
| `…/drive.rs` | Google sign-in in two halves, the token store on the app's secret store, opening a Drive connection |
| `…/relocate.rs` | Device locations follow the app's container when the system moves it; bookmarks |
| `…/play.rs` | `ferry-serve`'s loopback player |
| `…/diagnostics.rs`, `events.rs`, `job.rs`, `error.rs`, `services.rs`, `runtime.rs` | Self-test and database report; the five patterns of ARCHITECTURE §9.6 |
| `ferry-cli/src/main.rs` | The command table. Parsing, help and completions are generated from it |
| `ferry-cli/src/cmd/<name>.rs` | One file per command |
| `ferry-cli/src/secrets.rs`, `prompt.rs` | The Keychain and file secret stores; the password prompt |
| `ferry-cli/tests/cli.rs`, `official.rs` | The built binary end to end; the official Cryptomator tool both ways |
| `mk/cli.mk` | `cli-test`, `cli-official`, `cli-lint` |
| `core/.cargo/audit.toml` | The one advisory `make core-audit` passes over, with the reason |

## How to run and test it

```
make cli                       # builds core/target/debug/ferry (mk/core.mk)
make cli-test                  # ferry-ffi's and ferry-cli's tests
make cli-lint                  # Clippy with every backend feature, and with none
make cli-official CRYPTOMATOR_CLI=/path/to/cryptomator-cli
make stores-up && eval "$(scripts/stores/env.sh)" && make cli-test   # also signs in to Samba
FERRY_TEST_KEYCHAIN=1 cargo test --manifest-path core/Cargo.toml -p ferry-cli keychain
```

A vault from nothing:

```
export FERRY_DATA_DIR=/tmp/ferry-demo FERRY_SECRETS=file
ferry location add Disk --path /tmp/ferry-demo-files
ferry vault create Papers --in Disk:vaults/papers      # asks for the password twice
echo hello | ferry put - Papers:notes/hello.txt        # asks again, or FERRY_VAULT_PASSWORD
ferry ls Papers:notes --json
ferry sync add Safe --hub Disk --to Papers             # a vault is a target by its name
ferry sync plan Safe                                   # what a run would do, and why
ferry sync run Safe; echo $?                           # 21: a first run stops to ask
ferry sync approve Safe
```

## Decisions made here that a reader should know

- **`lock_after_secs` of 0 means a vault never locks for idleness.** It still locks with the
  app and on stop.
- **Secrets are named by the core**: `connection.<id>.secret`, `vault.<id>.password`,
  `account.<id>.token`. Removing the thing removes the secret.
- **Inside a vault, Browse does not use `ferry-ops`' listing cache** (it is in the database).
  See ARCHITECTURE §9.7. A vault has one folder view; only its root can be a favourite.
- **The engine is built on first use**, so that `set_utc_offset_minutes` can come first. The
  database closes interrupted runs when it opens, which is what `Engine::recover` is for.
- **A run a guard stopped is remembered in `<support>/sync-approvals.json`**: the run's ID and
  each pair's guards. `approve_run` rebuilds the engine's report from it, so approval works in
  a later process (the command-line tool) and approves that plan only.
- **The engine has no restore from trash.** `restore_trash` renames the entry back through the
  store and forgets the row; the next run sees a new file.
- **The overlay for `browse`** is the engine's merged listing for every pair whose target is the
  location, kept 30 seconds per folder and dropped when a run ends or a sync changes. Marks
  made: `Conflict`, `KeptNotSyncing`, `NotOnThisDevice`, `WaitingToDownload`. Not made:
  `Synced`, `WaitingToUpload`.
- **A Google account's client ID is a secret-store entry**, `account.<id>.client`, as JSON with
  the optional Desktop client secret. One `DriveConnection` per account, shared by its locations.
- **A job touching a vault stores no path** (`ferry-ops`, `Stores::keeps_names_private`). A
  location that cannot be looked up counts as private.
- **The command-line tool's exit statuses 20 to 23** are for how a sync run ended (SPEC §24.6).
- **The queue's own files** (working copies, thumbnails) are under `<caches>/ops`.
- **`Event` is a large enum** (a `TransferRecord` rides in it); UniFFI cannot box a record.
- **The command-line tool does not use the queue.** A command is one process; a queue that
  outlives it would have nobody to run it. `cp`, `put`, `get`, `rm` use the calls at once.

## Needed from someone else

- **`ferry-store`: `SmbCredentials::account_in(domain, user, password)`** takes three strings in
  an order nobody guesses. `ferry-ffi` no longer calls it, but the next caller will; a builder
  (`account(user, password).in_domain(d)`) would end it.
- **`ferry-engine`: a conflict copy's name is recorded folded to lower case** in the conflict's
  `kept_copy` and in the run's items (`note (conflict, b, …).txt`) while the file on disk keeps
  the location's own spelling (`… B …`). Cosmetic on a case-insensitive disk; wrong on another.
- **`ferry-engine`: no restore from trash**, and no `Synced`/`WaitingToUpload` in the merged
  listing. Both are worked around or left out here.
- **The apps** must call `set_utc_offset_minutes`, then `run_due(true)` at launch and on coming
  forward; register the callback scheme `drive_callback_scheme` returns; and resolve bookmarks
  at launch (`location_bookmark`, `update_location_bookmark`).

## Unfinished

- **Google Drive has not met Google** (V-03). Sign-in, the token store and opening a connection
  are tested against a stand-in on the loopback address. `ferry drive login` has never been run
  with a real client. A Drive location below the top is found with `DriveStore::subfolder`,
  which creates the folder when it is missing.
- **Background**: nothing calls `run_due` while the app is closed, and nothing watches a folder,
  so the "on change", "every", "daily" and "cron" triggers are stored and evaluated by
  `due_syncs(false)` but have no caller. Only "on open" runs by itself.
- **A sync into a vault records the paths it tracks in the database**, in the clear. SPEC §10.5
  now says so. Whether that is acceptable is the owner's call, not settled here.
- **Android**: `cargo check --target aarch64-linux-android` stops in the C dependencies' build
  scripts on this Mac (no NDK compiler configured), so the `drive` default is unmeasured there.
  It builds for `aarch64-apple-ios`. Kotlin bindings have not been generated.
- **`make cli-official`** (the official Cryptomator tool) skips without `CRYPTOMATOR_CLI`.
- **iCloud Drive** is a platform store the app provides; the registry answers not-built.
- **Git, GitHub, the built-in server, configuration export, log export**: not exported.

## What surprised me

- A Tokio runtime with only `enable_time()` panics at the first socket. The core's is
  `enable_all()`.
- `#[uniffi::export]` wants `impl Core`, not `impl crate::Core`.
- `security -i` exits 0 whatever happened; the Keychain store reads back what it wrote.
- `ferry-ops` shows hidden files by default in a new location, and serves a locked vault's
  folder from its cache with the error beside it. Both are right for it and wrong for a vault.
- `mk/core.mk` already had `cli` and `cli-install`; `mk/cli.mk` adds only what was missing.
- With the rule "keep both", a file changed on both sides is settled by the run itself and never
  waits in the inbox. An open conflict needs something the rule cannot settle: a stray file in
  a mirror's target, a file against a folder.
- A first run of a mirror ends "done with issues" when the target holds a file the hub does
  not: that file is the conflict, and it is how "a first run deletes nothing" shows.
- A row of the transfer table was the leak nobody had listed: sealing only the vault's side of
  a copy leaves the same names on the other side of the row.
- UniFFI records are constructed by position in Swift, so adding a field to one breaks every
  caller that builds it. New facts went into new calls instead (`location_bookmark`).

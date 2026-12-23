# Handoff: api

`core/crates/ferry-ffi/` (the one API of the core) and `core/crates/ferry-cli/` (the `ferry`
command on top of it). ARCHITECTURE §9.7 lists every exported call by group; SPEC §24.6 is the
command-line tool. This file is what those two do not say.

## What exists

| Path | What |
|---|---|
| `ferry-ffi/src/core.rs` | `Core`: start, stop, environment, app lock, the shared state every call group hangs off |
| `…/registry.rs`, `backends.rs` | The store registry: one open store per location, layers per connection, secrets fetched at open. SMB, S3 and WebDAV open; Drive and iCloud answer `store.backend.not-built` |
| `…/connections.rs`, `locations.rs`, `accounts.rs`, `settings.rs` | Setup |
| `…/vaults.rs` | Detect, create, add, unlock, lock, idle lock, kept and unattended passwords, the notices |
| `…/files.rs` | File calls that act at once: list, stat, small reads and writes, download, upload, copy, delete |
| `…/ops.rs`, `thumbs.rs` | `ferry-ops` through the boundary: the transfer queue, Browse, search, thumbnails; its `Stores` trait over the registry |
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
FERRY_TEST_KEYCHAIN=1 cargo test --manifest-path core/Cargo.toml -p ferry-cli keychain
```

A vault from nothing:

```
export FERRY_DATA_DIR=/tmp/ferry-demo FERRY_SECRETS=file
ferry location add Disk --path /tmp/ferry-demo-files
ferry vault create Papers --in Disk:vaults/papers      # asks for the password twice
echo hello | ferry put - Papers:notes/hello.txt        # asks again, or FERRY_VAULT_PASSWORD
ferry ls Papers:notes --json
```

## Decisions made here that a reader should know

- **`lock_after_secs` of 0 means a vault never locks for idleness.** It still locks with the
  app and on stop.
- **Secrets are named by the core**: `connection.<id>.secret`, `vault.<id>.password`,
  `account.<id>.token`. Removing the thing removes the secret.
- **Inside a vault, Browse does not use `ferry-ops`' listing cache** (it is in the database).
  See ARCHITECTURE §9.7. A vault has one folder view; only its root can be a favourite.
- **The queue's own files** (working copies, thumbnails) are under `<caches>/ops`.
- **`Event` is a large enum** (a `TransferRecord` rides in it); UniFFI cannot box a record.
- **The command-line tool does not use the queue.** A command is one process; a queue that
  outlives it would have nobody to run it. `cp`, `put`, `get`, `rm` use the calls at once.

## Needed from someone else

- **`apple/Ferry/App/AppModel.swift` does not compile against the current `Event`** (not my
  path): its `switch` in `apply(_:)` lists every case, and the core has gained fourteen. Replace
  `case .appLockChanged, .selfTestProgress, .missed:` with `default:`. With that one line,
  `make ios-build` and `make ios-test` pass (checked in a scratch worktree, 2026-12-22).
- **`make lint` does not run `make cli-lint`**, so the `drive` feature of `ferry-ffi` is only
  linted by hand. `core-lint` covers `smb`, `s3` and `webdav` because they are defaults now.
- **SPEC §10.5** should say what ARCHITECTURE §9.7 says about a vault in Browse (one view, root
  only as a favourite, jobs leave the list on lock). Not my section.

## Unfinished

- **Syncs, runs, conflicts, trash, exclusions, background**: nothing exported; `ferry-engine`
  was not ready to wire. `ferry sync` is registered and every action fails with exit status 8.
  `browse` passes no overlay, so no sync marks and no placeholders.
- **Google Drive**: the `drive` feature compiles, nothing opens a Drive connection. Missing:
  sign-in calls (begin, finish, sign out) over `OAuthClient`, a `TokenStore` on the app's
  secret store, and the client ID as a setting the app supplies (D-10).
- **From `ferry-ops`, not exported**: `open_file` and working copies, `save_working_copy`,
  archive listings, `new_file`, `read_small`/`write_small` (the calls at once cover these two).
  `Event` has no case for `OpenProgress`.
- **A job touching a vault names its files in the `transfer` table** until it finishes and the
  vault locks. Closing this needs `ferry-ops` to keep such a job's paths in memory only.
- **iCloud Drive** is a platform store the app provides; the registry answers not-built.
- **Git, GitHub, the built-in server, configuration export, log export**: not exported.
- **Kotlin bindings** have not been generated.

## What surprised me

- A Tokio runtime with only `enable_time()` panics at the first socket. The core's is
  `enable_all()`.
- `#[uniffi::export]` wants `impl Core`, not `impl crate::Core`.
- `security -i` exits 0 whatever happened; the Keychain store reads back what it wrote.
- `ferry-ops` shows hidden files by default in a new location, and serves a locked vault's
  folder from its cache with the error beside it. Both are right for it and wrong for a vault.
- `mk/core.mk` already had `cli` and `cli-install`; `mk/cli.mk` adds only what was missing.

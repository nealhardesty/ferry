# Handoff: core-connstate

A connection's state follows real use (SPEC §8.10). Before this, only the test a person asked for
wrote it, so a NAS that was added, browsed and synced without anyone pressing Test said "Not
tested yet" for ever.

## What exists

- **`ferry_store::layer::Watch`** and **`Watcher`** (`core/crates/ferry-store/src/layer/watch.rs`):
  a pass-through store that tells a watcher how each request ended. ARCHITECTURE §6.4 says what
  counts as reached.
- **`core/crates/ferry-ffi/src/reach.rs`**: the watcher of a connection, the memory of what the
  database holds for each, and `Shared::note_connection`, the one place a connection's state is
  written. `test_connection` goes through it too.
- **`registry.rs`**: every store built for a remote location is `layer::stack(...)` inside
  `Shared::watched(...)`. A failure to open the backend (the Keychain lost the password, a Drive
  sign-in that cannot be renewed) and the Tailscale-off refusal (SPEC §8.8) are recorded there as
  well.
- `Registry::stand_in(location, backend)`: for tests, a simulated server where a connection's
  backend would be, under the real layers and the watch. `attach` is unchanged and unwatched.

## For the iOS agent: what changed for the app

Nothing in the generated API changed shape. No new field, no new event, no migration.

1. **`ConnectionState.unknown` now means *never reached*.** Nothing has been asked of the
   connection yet, by a test or by use. It is not a fault and does not mean "untested". The label
   "Not tested yet" (`apple/Ferry/Shared/Setup/PlaceLabels.swift`) is wrong for it now: suggest
   **"Not used yet"**. A connection that has been browsed or synced even once is no longer
   `unknown`.
2. **`ok`, `unreachable` and `needsSignIn` are kept by every request**, not only by Test: a
   listing, a read or write, a sync run, a probe. They can change at any moment while the app is
   in use. `needsSignIn` can now appear without anyone having pressed Test.
3. **The time is the field that was already there: `ConnectionRecord.lastSuccessMs`**
   (`last_success_ms: Option<i64>`, Unix milliseconds). The brief asked for `last_reached_ms` "if
   it is not already there"; it was, under this name, so none was added. It is `nil` until the
   connection has been reached, is kept when the state stops being `ok` (so "last connected
   yesterday" can be said), and may be **up to five minutes behind** while requests keep
   succeeding. "Connected · 5 minutes ago" is the grain it supports.
4. **`ConnectionRecord.stateCode`** carries the error's code when the state is not `ok`:
   `store.unreachable.tailscale_off` for a connection reached only over Tailscale with Tailscale
   off, otherwise the store's code (`store.auth`, `store.unreachable`, …).
5. **The event is the existing `Event.connectionStateChanged(connectionId:state:)`.** It is now
   published once for each change of state whatever caused it, so a Locations list that reloads
   on it updates without a relaunch. It is *not* published when only `lastSuccessMs` is
   refreshed: read the record again when a screen appears if the time matters.
6. A test that fails for a reason that says nothing about the connection (not found, a refusal on
   one folder) no longer resets a known state to `unknown`.

## How to run

```
cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib reach     # 15 tests
cargo test --manifest-path core/Cargo.toml -p ferry-store --lib layer   # the 5 watch tests among them
```

## Unfinished, unproven

- **Not run against a real server.** Everything is proven with the simulated store behind a real
  connection row. That an SMB, S3, WebDAV or Drive failure arrives as `Auth` or `Unreachable`
  where it should is each backend's own test; nothing here adds to it. The owner's NAS will show
  whether it reads right.
- A store the app attaches (`attach`) and a device folder are not watched: they have no
  connection.
- Editing a connection's settings does not reset its state; the next request does.
- `ferry-cli connection list` says "not used yet" for `Unknown`.

## Surprises

- The retry layer waits out a retryable `Unreachable`, and retries some kinds a test might inject
  once: tests of the state inject errors that are not retryable, or the fault is gone before the
  watcher hears of it.
- A simulated error made with `sim::injected(kind)` carries the code `store.<kind>.injected`,
  not `store.<kind>`.

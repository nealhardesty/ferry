# Handoff: serve

Written 2026-12-22, phase 2. Covers `core/crates/ferry-serve`, SPEC §9.5 and the start of SPEC §12.

## What exists

**The loopback player** (SPEC §9.5), complete for phase 2: `LoopbackPlayer` gives a file on any `Arc<dyn Store>` an address on 127.0.0.1 that the system media players can seek within. Start with the crate documentation (`make core-doc`, then `ferry_serve`): it has the table of answers, the list of what is protected and how, the calls `ferry-ffi` should export, the Swift that uses them, and the lifetime rules for the apps.

| File under `src/` | Holds |
|---|---|
| `player.rs` | `LoopbackPlayer`: `register`, `register_with`, `revoke`, `revoke_group`, `revoke_all`, `renew`, `status`, `stop`, `recover`. The registry, expiry, the listener's life, the `/_ferry/play/` route |
| `site.rs` | **The router seam.** `Site` runs the checks every route gets (peer, `Host`, method, path) and dispatches to a `Route` mounted at a prefix |
| `listener.rs` | **The listener seam.** `bind_loopback` (the only function that opens a socket), the accept loop with its connection limit, `serve_connection` over any byte stream |
| `file.rs`, `validator.rs`, `range.rs` | Answering `GET` and `HEAD` for one file: ranges, the validator, conditional requests. Shared with the phase 6 shares |
| `reader.rs`, `cache.rs` | Reading a range from a store as a stream: block cache, shared fetches, resumption, cancellation |
| `token.rs`, `lease.rs`, `address.rs` | Tokens; use and revocation of a registration; decoding and encoding one path segment |
| `respond.rs`, `body.rs`, `mime.rs` | Guard headers, plain answers, status for a store error; the response body; content types |
| `observe.rs` | `RequestRecord`, `RequestObserver`, and `DbRequestLog`, which writes the `server_log` table |
| `share.rs` | Phase 6 model, **not reachable from a socket**: `Address::classify` (SPEC §12.2), `resolve_in_share` (SPEC §12.3), `is_valid_share_name`, `is_listed` |

## How to run it

```sh
cargo test   --manifest-path core/Cargo.toml -p ferry-serve
cargo clippy --manifest-path core/Cargo.toml -p ferry-serve --all-targets -- -D warnings
cargo test   --manifest-path core/Cargo.toml -p ferry-serve --release --test bench -- --nocapture
```

104 tests: 83 in the crate (requests made in-process, with a simulated clock where time matters, and one property test: any range request returns exactly those bytes, for generated file sizes, block sizes, cache sizes, store chunk sizes and request sequences), 19 over real connections with a client that sends exactly the bytes it is told to (`tests/loopback.rs`), the measurement, and the documentation example. Nothing is skipped on this machine. One test skips, loudly, on a machine with no network address but loopback.

The tests were checked against deliberate breakage: 17 one-line faults were put into the code in turn (no `Host` check, no query check, no peer check, no method check, a wrong cache index, no revocation check, and so on) and every one made a test fail.

## What it does, where it had to be decided

- **hyper 1 directly, not axum.** Every HTTP crate needed was already in the lock file through `reqwest`; the lock file gained no package. The addresses of SPEC §12.2 are a handful of fixed prefixes, and `dav-server` speaks `http` types, so phase 6 does not need a router framework either. **ARCHITECTURE §14 still says axum 0.8** and is not mine to edit.
- **The address** is `http://127.0.0.1:<port>/_ferry/play/<token>/<name>`. `/_ferry/` is the server's own namespace in SPEC §12.2, so the route cannot collide with a share.
- **Small requests and long ones are read differently.** What is left of a request that fits in one block (256 KiB) is served from whole blocks, each fetched once by a task of its own and shared by every request that wants it. A longer request is one stream from exactly the byte asked for. The measurement shows why (SPEC §27).
- **A registration's lifetime slides.** 15 minutes idle, 12 hours in all. A film playing over one long request keeps itself alive with every chunk; a *paused* one does not, so the app renews while the player is on screen.
- **Revoking is thorough**: the address, responses in progress (at their next chunk), and the file's cached blocks.
- **The request log is not written for the loopback player.** A player makes hundreds of requests for one film and the log keeps 1,000 rows. `LoopbackPlayer::with_observer` is there for `ferry-ffi` to turn requests into events; a reported path never holds a token or a file name.

## Measured

Release build, Apple M4 Pro, simulated store in memory, 2026-12-22. **The machine was busy with other agents' builds throughout (load average 30 to 110), so the throughput figures are noisy and low.**

| | |
|---|---|
| 1 GiB file, one connection | 0.4 to 5.7 GiB/s over five runs |
| 4 KiB range on an open connection | median 26 to 49 µs, 99th percentile 0.1 to 4 ms |
| Opening a film and seeking twice (14 requests), store answering in 80 ms | 0.25 s and 3 store reads; without the cache 1.1 s and 14 reads |
| First byte after a seek to a new place, same store | 81 to 113 ms: the store's answer plus 1 ms or so |

Not measured: a phone, a real player, a real store, memory.

## What is not done

- **No real player has played anything.** Everything is tested with a hand-written client. AVPlayer and Media3 are first met in the apps. What they send that this server has not seen is the main risk.
- **`recover` is untested against iOS.** The test kills the accept task; what a socket looks like after iOS has really suspended it is unknown. This wants a row in ROADMAP §3 (a `V-nn`), which is the supervisor's to add; SPEC §9.5 says "not yet tried on a device".
- **`ferry-ffi` does not call any of this yet.** The crate documentation gives the four calls to export and when `ferry-ffi` itself must call `revoke_group`, `revoke_all` and `stop`.
- **Android needs cleartext to 127.0.0.1 permitted** in its network security configuration. iOS exempts loopback IP addresses from App Transport Security by itself; neither was run.
- **One address is one file.** HLS and DASH playlists with separate segment files do not play. That needs a registration for a folder, which is the share model, deliberately left for phase 6.
- **No multipart ranges.** Several ranges in one request get the whole file with 200, which RFC 9110 allows. No player is known to ask.
- **A stalled store stalls the response.** The server relies on the store's own timeout layer (ARCHITECTURE §6.4), except for a block fetch, which gives up after 60 seconds.
- **Cached blocks are not wiped**, only dropped. `Bytes` cannot be zeroed in place.
- **A measurement wants a make target.** `core-bench` in `mk/core.mk` is pending and not mine; the command is above.

## Phase 6: where it attaches

Nothing below exists. This is where each part goes so that nothing above is reworked.

- **A network listener** is a second function beside `bind_loopback` in `listener.rs`. `accept_loop` and `serve_connection` are already independent of the address. `HostPolicy` gets a variant listing the phone's names and addresses; the peer check moves into it the same way.
- **TLS** (rustls, Ferry's authority, SPEC §12.6): do the handshake on the accepted socket and pass the stream to `serve_connection`, which takes any `AsyncRead + AsyncWrite`.
- **Shares** are `Route`s mounted on a second `Site`: `/<name>/`, `/s/`, `/dav/`, `/_ferry/`. `Address::classify` already tells them apart and `resolve_in_share` already resolves a path inside a share's root. A file inside a share is served by `file::respond` unchanged. The play route must never be mounted on that site.
- **`Site::read_only`** allows `GET` and `HEAD`. Uploads and WebDAV need a site with more methods and a `RequestHead` that carries the body; today the body is dropped unread.
- **The request log and events**: pass `DbRequestLog::shared(db)` to `Site::observed`. `RequestRecord` has no share ID yet; add it when a route knows one.
- **`share.rs` has had no security review**, and says so at the top. It must have one before a route is mounted on it. Its rules are tested (including a property: a resolved path never leaves the root), but nobody has attacked it.

## What surprised me

In SPEC §27 with the date. The ones that will bite someone else:

- The first version of the cache read the block around each small request and still went to the store 9 times for 14 requests, because a player's second request arrives before the first block is back. Requests for a block must share its fetch.
- `watch::Receiver::wait_for` inside `tokio::select!` makes a task that cannot be spawned.
- `core/Cargo.lock` at `HEAD` and in the working tree differ by other agents' unfinished work. I built the lock-file hunk from an export of `HEAD` plus my files, and committed that through a private index.
- The shared index was stale for another agent's paths when I committed (it showed their committed SMB files as staged deletions). I left it alone. A commit without a pathspec at that moment would have undone their work.

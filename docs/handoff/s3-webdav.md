# Handoff: the S3 and WebDAV backends

2026-12-22. Both backends exist, pass the store conformance suite against the local test
servers, and are off by default behind cargo features of `ferry-store`.

## What exists

| Path | What |
|---|---|
| `core/crates/ferry-store/src/backend/s3/` | `S3Store` on Apache OpenDAL 0.60 (feature `s3`) |
| `core/crates/ferry-store/src/backend/webdav/` | `WebDavStore`, a client of our own on reqwest and quick-xml (feature `webdav`) |
| `core/crates/ferry-store/src/backend/net/` | The HTTP client and TLS setup both share, and the Drive backend uses too: compiled-in roots, extra authorities, a pinned certificate, `fetch_certificate` (ARCHITECTURE §7.8). Also a test-only mock HTTP server, `net::mock` |
| `core/crates/ferry-store/tests/s3.rs`, `webdav.rs` | Tests against the containers; ignored in a plain `cargo test` |
| `core/crates/ferry-store/tests/net_support/` | Test settings, and a TCP proxy that resets or stalls connections on command |
| `scripts/stores/test.sh` | What `make test-stores` runs |

## Constructing them

```rust
use ferry_store::backend::s3::{Addressing, S3Config, S3Store};
use ferry_store::backend::webdav::{WebDavConfig, WebDavStore};
use ferry_store::backend::net::TlsOptions;
use ferry_store::layer::{self, LayerConfig};

let s3 = S3Store::new(
    S3Config::new("bucket", access_key, secret_key)     // required
        .with_endpoint("https://s3.eu-central-003.backblazeb2.com") // default: AWS in the region
        .with_region("eu-central-003")                  // default us-east-1
        .with_prefix("phone/photos")                    // default: the whole bucket
        .with_addressing(Addressing::Path)              // default; or VirtualHost
        .with_tls(TlsOptions::new()),                   // extra roots or a pin
)?;                                                     // also: session token, part size, upload concurrency
let s3 = s3.with_probed(&s3.probe().await?);            // learns conditional writes
let store = layer::stack(Arc::new(s3), &LayerConfig::default());

let dav = WebDavStore::new(
    WebDavConfig::new("https://cloud.example.com/remote.php/dav/files/alice") // the root folder
        .with_password("alice", app_password)           // Basic or Digest as the server asks; or with_bearer
        .with_tls(TlsOptions::new().with_pinned(fingerprint)), // a home server's certificate
)?;                                                     // also: with_temp_names(false)
let dav = dav.with_probed(&dav.probe().await?);         // learns set-modified, usage, case
```

S3 only: `write_with_source_time` (records the source's time under rclone's key),
`recorded_modified`, `presign_get`, `presign_put`.

## Running the tests

```
make stores-up
make test-stores                      # every backend with tests; BACKENDS="s3 webdav" for some
cargo test --manifest-path core/Cargo.toml -p ferry-store --features s3,webdav   # no containers needed
```

Without the containers the container tests show as ignored, each naming what it needs; run
anyway, they fail naming the missing variable. `scripts/stores/test.sh` checks the ports first.

## Results (rclone 1.76 containers, this machine)

| Run | Passed | Skipped | Failed |
|---|---|---|---|
| S3, bare | 49 or 50 | 1 | 0 or 1: see below |
| S3, behind the retry layer only | 50 | 1 | 0 |
| S3, through all four layers | 50 | 1 | 0 |
| WebDAV, bare | 49 | 2 | 0 |
| WebDAV, through all four layers | 49 | 2 | 0 |
| WebDAV, bare, without temporary names | 48 | 3 | 0, or 1 tolerated: see below |

Skips: `read_only_location_refuses_changes` (the location is writable) everywhere;
`folders_exist_only_while_full_where_declared` on WebDAV (it has real folders);
`write_is_atomic_where_declared` without temporary names (not declared).

Two results are tolerated by the tests and said out loud when they happen:

- **S3, bare:** rclone's server answers 500 to uploads that create the same folder at the same
  moment. The backend reports it as retryable `Unreachable`, which is right, so any check that
  failed on exactly that is allowed in the bare run and the suite is repeated behind the retry
  layer, where it must pass in full.
- **WebDAV without temporary names:** the suite's probe check counts "a failed upload left
  nothing" as a disagreement when atomic writes are not declared. A best-effort delete often
  makes that true. Only that message is allowed.

Unit tests (no containers): 71 for `net`, `s3` and `webdav` together, against the mock server
and a real TLS server on a thread. The TLS test makes a throwaway authority with the `openssl`
command and skips loudly without it.

## Decisions someone should know about

- **V-04 is settled:** rclone's key is `mtime` (SPEC §8.4, §27). ROADMAP §3 still lists it as
  open: the supervisor ticks it.
- **`deny.toml` gained an exception:** CDLA-Permissive-2.0 for `webpki-roots` only. That is a
  licence decision I made because ARCHITECTURE §7.8 asks for compiled-in roots; overrule it by
  switching `net::tls_config` to the platform's trust store.
- **I added to ARCHITECTURE §7.8**, which my brief did not name, because the shared `net` module
  had no other home.
- **TLS provider is aws-lc-rs**, because the workspace `reqwest` line (shared with Drive) uses
  reqwest's `rustls` feature, which selects it. It compiles C. Cross-compiling for iOS and
  Android with `s3` or `webdav` on has not been tried.
- **The test containers now run with `--no-unicode-normalization`.** Recreate them
  (`make stores-up`) if yours predate that.

## What it costs

A small program that links `ferry-store` and constructs the stores, built for macOS arm64 in
release (`opt-level = "s"`, LTO, stripped). The app's own numbers will differ; the differences
are the point.

| Features | Size | Crates in `ferry-store`'s tree |
|---|---|---|
| none | 0.47 MB | 29 |
| `webdav` | 2.58 MB | 117 |
| `s3` | 3.99 MB | 190 |
| `s3,webdav` | 4.04 MB | 191 |

About 2 MB of either is the shared HTTP and TLS stack (reqwest, hyper, rustls, aws-lc-rs, the
root list), which Drive needs too. WebDAV adds about 50 kB on top of S3.

## Requests for other owners

- **`store.rs`:** a `WriteOptions` field for "the source's modified time, as a hint", which a
  store that cannot set times may record or ignore. Today the engine would have to know it has
  an `S3Store` to call `write_with_source_time`.
- **`mk/core.mk` `core-lint` and `test`:** they build default features, so nothing in CI compiles
  `s3`, `webdav` or `smb` except the nightly `test-stores`. `--all-features` on the clippy line
  would. It passes today.
- **`ferry-ffi`:** switches no backend feature on yet.
- **Drive agent:** `core/Cargo.toml` at HEAD has one `reqwest` line, in the S3/WebDAV block. Your
  working tree has it in the Drive block instead. Keep one.

## Not proven

Everything here was run against rclone's two servers and nothing else.

- Any real S3 service: AWS, Backblaze B2, Cloudflare R2, Wasabi, MinIO. In particular
  virtual-host addressing against a live service (only the address shape is tested), which
  services honour conditional writes, real throttling and quota codes, a copy over 5 GiB,
  session tokens, and a bucket in another region than configured.
- A listing over 1000 keys against a server (paging is tested against canned pages).
- Any real WebDAV server: Nextcloud, ownCloud, Apache mod_dav, nginx, Synology, a Fritz!Box.
  In particular Digest against a real server, a server without ETags, one that folds case, one
  that refuses chunked uploads (a write without a known size is sent chunked), one whose `MOVE`
  is slow or not atomic, and locks held by another client for longer than a second.
- Timing and memory: nothing was measured.
- `make core-audit` fails on `basic-toml` (RUSTSEC-2026-0374, unmaintained), which was in the
  lock file before this work and comes from UniFFI's tooling. Nothing I added is flagged.

## What surprised me

In SPEC §27, dated today. The three that cost the most: `io::Error::source()` hides the error
it wraps; an abandoned request can still complete on the server; and OpenDAL fails a range that
runs past the end of an object.

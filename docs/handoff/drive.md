# Handoff: drive

`core/crates/ferry-store/src/backend/drive/`: the Google Drive backend (ARCHITECTURE §7.5,
SPEC §8.5), behind the crate's `drive` feature, and the OAuth sign-in for an installed app.

**Nothing here has met Google.** Every test runs against a fake Drive written from Google's
documentation. `make test-drive` is written and has never been run with an account.

## What exists

| Path under `core/crates/ferry-store/` | What |
|---|---|
| `src/backend/drive/mod.rs` | `DriveStore` (`impl Store`), `DriveConfig`, `DriveItem`, `list_items`, `trash`, `subfolder`, `open_upload`, `upload_status`, `duplicate_names` |
| `…/http.rs` | `DriveConnection` and its builder: one account, the token on every request, 401 → refresh → once more |
| `…/oauth.rs` | `OAuthConfig`, `OAuthClient` (`begin`, `exchange`, `refresh`, `revoke`), `Redirect`, `AuthorizationRequest`, `TokenStore`, `MemoryTokenStore`, `Authorizer`, `Secret` |
| `…/upload.rs` | Multipart and resumable uploads, resume after an interruption, the session for iOS system uploads |
| `…/api.rs`, `fault.rs`, `tree.rs`, `time.rs`, `mime.rs` | Drive's records and which duplicate wins; Drive's errors to ARCHITECTURE §5.1; the folder memory and per-path locks; RFC 3339; types by extension |
| `examples/drive_login.rs` | The loopback sign-in behind `make drive-login` |
| `tests/drive.rs`, `tests/drive/` | `fake.rs` (a Drive v3 in memory, over HTTP), `conformance.rs`, `behaviour.rs`, `wire.rs`, `live.rs` |
| `scripts/drive/`, `mk/drive.mk` | `test.sh`, `login.sh`, `env.sh`; `drive-test`, `drive-lint`, `drive-login`. `test-drive` is in `mk/core.mk` |

## How to use it

```rust
let oauth = OAuthConfig::new(client_id);                       // the user's own (D-10)
let connection = DriveConnection::builder(oauth, tokens).build()?; // tokens: Arc<dyn TokenStore>
let drive = DriveStore::new(connection.clone(), DriveConfig::default()); // or .at_folder(id)
let store = layer::stack(Arc::new(drive), &layer::LayerConfig::drive());
```

Sign-in, from the app:

```rust
let request = connection.authorizer().client().begin(&Redirect::ReversedClientId, None)?;
// open request.url in ASWebAuthenticationSession with the scheme of request.redirect_uri;
// keep `request` (it holds the PKCE verifier) until the redirect comes back
let code = request.code_from_redirect(&redirect_url)?;         // Cancelled if the user declined
connection.authorizer().complete_sign_in(&request, &code).await?; // saves through TokenStore
```

`needs_sign_in(&error)` says when to show sign-in again. `authorizer().sign_out()` revokes and
forgets.

## How to test it

```
make drive-test     # 33 unit tests and 64 against the fake; no network, about 3 seconds
make drive-lint     # Clippy with the feature on, warnings as errors
make drive-login    # by hand: needs a Desktop-type client; opens a browser
make test-drive     # by hand: the suite and more against Google; skips loudly if not set up
```

`docs/guides/google-client-id.md`, "A client for the command line", says what to create.

## Unfinished, and what the next person should know

- **V-03 is still open.** The reversed-client-ID redirect is built exactly as Google's older
  documentation and other apps describe, and is tested as a string. Google's current pages no
  longer document the raw iOS flow, and one of them says custom schemes are "no longer
  supported" in general while the client-type pages still allow them for iOS. Only a sign-in on
  a phone settles it. If it fails, `Redirect::Custom` and a Desktop-type client are the fallback.
- **`make core-lint` and `make core-test` do not turn the `drive` feature on**, so CI does not
  build this backend until `ferry-ffi` (or a workspace feature) enables it. `make drive-test`
  and `make drive-lint` do; they are not yet part of `make check`. Adding them is a line in
  `mk/general.mk`, which is not mine.
- **The engine does not use the change feed yet** (phase 3). The backend's `changes` has two
  limits, both in ARCHITECTURE §7.5: an item deleted for good that the store never saw is
  skipped, and a folder renamed elsewhere is reported as two folder paths, not every path below.
  The engine must treat a removed or new folder as "look again below here".
- **`list` is not lazy by page.** A folder is read to its last page before the first entry is
  handed out, because with duplicate names the winner is not known sooner. A folder of 100,000
  items is 100 requests and held in memory.
- **A body of unknown length is buffered one piece (8 MiB) at a time**, and the unconfirmed
  tail of any resumable upload is kept in memory for resume: at most one piece.
- **The probe leaves its scratch folder in Drive's trash**, as every delete does.
- **Duplicates made by two devices at once are possible.** In one process, per-path locks stop
  two writes creating two files or folders of one name. Two phones writing the same new path at
  the same moment will make two; Drive has no create-if-absent. They are then reported as
  duplicates (SPEC §8.5), not lost.
- **Shared drives and Shared with Me are not handled** (SPEC §8.5, "Later"): requests say
  `corpora=user` and `spaces=drive`.
- **A file Drive reports without a size** is passed on with size unknown, not zero.
- `wiremock` is a dev-dependency of `ferry-store` whether or not the feature is on.
- The fake's `q` parser accepts only the forms the backend sends and fails anything else, so a
  new kind of search must be taught to the fake too.

## What surprised me

- Loopback redirects are for Desktop-type clients only. The app's iOS client cannot sign in from
  a terminal, so `make test-drive` needs a second client.
- Google's console has a new **Personal** audience that removes the publishing step, the warning
  screen and the 7-day expiry for a single-owner project. It is in the guide, unproven.
- An empty page with a next-page token is not the end of a Drive listing. The conformance suite
  against a fake that returns one caught a non-empty folder being trashed as empty.
- reqwest 0.13's own `rustls` feature checks certificates with the platform's verifier, not a
  compiled-in list. The backend uses the shared client in `backend::net` instead (§7.8).
- `wiremock`'s `MockServer::start()` lends servers from a pool. A request still in flight when a
  test ends (an abandoned upload being cancelled in the background) reaches the next test's
  server: one failure in about thirty runs on a busy machine. The tests use
  `MockServer::builder().start()`, a server of their own. Running sixteen copies of the suite
  at once runs macOS out of local ports ("Can't assign requested address"); that is the
  machine, not the backend.

# Handoff: the SMB backend

2026-12-22. The backend exists on the `smb2` crate, passes the store conformance suite against
Samba in a container, and is off by default behind the `smb` cargo feature of `ferry-store`.
**It has not been run on a phone, against the home NAS, or over Tailscale.** V-01 and V-17 are
partly settled; the checklist at the end is what settles the rest.

## What exists

| Path | What |
|---|---|
| `core/crates/ferry-store/src/backend/smb/` | `SmbStore`, `SmbConfig`, `SmbCredentials`, `SmbEncryption`, `SmbAddress`, `SmbSessionInfo`, `list_shares` (feature `smb`) |
| `…/smb/tests.rs` | 31 tests that need no server: the error table, names, entries, settings, and what happens when nothing answers |
| `core/crates/ferry-store/tests/smb.rs` | 23 tests against a server; ignored in a plain `cargo test`, each naming what it needs |
| `scripts/stores/compose.yml` | Samba with four shares (`ferry`, `ferry-ro`, `ferry-enc`, `ferry-guest`) on port 11445, and a second Samba held to SMB 2.1 on 11446 |
| `scripts/smb/test.sh`, `mk/smb.mk` | `make smb-test`, `make smb-lint`, `make test-smb` |

ARCHITECTURE §7.3 has the comparison of the two clients, the decision, and how the backend is
built. SPEC §8.3 has the rules; SPEC §27 has what was learned.

## Constructing it

```rust
use ferry_store::backend::smb::{SmbConfig, SmbCredentials, SmbEncryption, SmbStore, list_shares};
use ferry_store::layer::{self, LayerConfig};

let config = SmbConfig::new("192.168.1.10", "media")          // home address and share
    .with_away_host("nas.example.ts.net")                     // SPEC §8.8; tried second
    .with_port(445)                                           // default
    .with_credentials(SmbCredentials::account_in("WORKGROUP", "alice", password))
                                                              // or ::account(user, password), ::Guest, ::Anonymous
    .with_root(RelPath::new("backups/phone")?)                // default: the share's top
    .with_encryption(SmbEncryption::WhenOffered);             // default; or Required, WhenDemanded

let shares = list_shares(&config).await?;                     // before a share is chosen
let store = SmbStore::connect(config).await?;                 // dials now; SmbStore::new dials at first use
let store = store.probed().await?;                            // case, IDs, copy, read-only: found out, then declared
let info = store.session().await?;                            // dialect, signed, encrypted, guest, which address
let store = layer::stack(Arc::new(store), &LayerConfig::default());
```

The password is held in memory that is wiped when dropped and is never printed. Nothing is read
from the keychain here: the caller supplies it (ARCHITECTURE §9.3).

## Running the tests

```
make smb-test       # no server needed
make smb-lint
make stores-up      # the containers (if the SMB ones are older than this change: run it again)
make test-smb       # the 23 server tests, one at a time, with timings printed
make test-stores    # the same tests with the other backends'
make test-smb ARGS=stable_ids     # only the tests whose names match
```

Results on 2026-12-22, Samba 4.23 on the loopback address: 31 of 31 without a server; 23 of 23
with. The conformance suite: 48 passed, 3 skipped, 0 failed, on the share, through the layers
and on the SMB 2.1 server; 8 passed and 43 skipped on the read-only share. The three skips are
checks that do not apply (the share is writable; writes are not declared atomic; empty folders
are declared). One test, the away address, has an optional last step that needs
`FERRY_TEST_SMB_AWAY_HOST` and was not run.

## What is not proven

- **A phone.** `ferry-store` with `smb` builds for `aarch64-apple-ios` and `aarch64-apple-ios-sim`
  and passes `cargo check` for `aarch64-linux-android`. No Android build was linked (no NDK
  here). Nothing has run on a device or in the simulator.
- **The home NAS, or any server but Samba 4.23.** Synology, QNAP, TrueNAS, Windows and a Mac's
  file sharing all differ in guest handling, index numbers and attributes.
- **Tailscale.** The longer timeouts for tailnet addresses are tested as arithmetic only.
- **Throughput.** 85 MiB/s up and 147 MiB/s down for a 64 MiB file in a release build to a
  container on loopback, once. That measures this laptop, not a network.
- **Background behaviour on iOS.** What happens to the connection when the app is suspended.

## Not built

- Change notices (SPEC §8.3 says later). `changes` answers "missing ability".
- DFS referrals (switched off), Kerberos, compression (off), multichannel.
- Nothing in `ferry-cli` or `ferry-ffi` constructs an SMB store yet, so the app cannot reach one.
  That is the next step before any phone test.

## What surprised me

All of these are in SPEC §27 with how they were learned. The ones most likely to bite again:

- A file deleted while a handle is open is only *marked*. A read stream that was finished but
  not dropped kept its folder from being deleted. The backend now gives the handle back with
  the last piece, counts its own closes, and lets folder deletion wait for files on their way out.
- `smb2` stretches a response deadline shorter than 15 seconds to 15, through its keepalive. The
  backend keeps the two in proportion.
- A mistyped user name gets a working guest session from many servers. It is reported as `Auth`.
- `smb2` rewrites forbidden characters as macOS does. Ferry refuses those names first.
- On Samba, IDs are reused after a delete, and a file replaced through a temporary name has a
  new ID. An ID alone never proves a rename.
- `make core-audit` fails today on `basic-toml` (unmaintained), which UniFFI's code generator
  brings in. It is not from SMB: `smb2`'s own tree audits clean.

Two things I did outside my paths, both by accident and both harmless but worth knowing: one
`cargo fmt -p ferry-store` run reformatted the whole crate, which may have touched other agents'
uncommitted files under `backend/webdav`, `backend/drive` and `tests/drive`; and ARCHITECTURE
§13.2 still says "three containers" where there are now four. I did not edit §13.2.

## The checklist for someone with the NAS and an iPhone

Each step says what it settles. Steps 1 to 3 need only a Mac on the same network as the NAS.

1. **Make a folder on the NAS that the tests may write in**, in a share your account can write
   to. The tests work only inside folders they create there, named `ferry-test-…`, and remove
   them.
2. **Run the server tests against it from the Mac** (settles "does it work against the home
   server" and V-17 for that server):
   ```
   FERRY_TEST_SMB_HOST=<nas address> FERRY_TEST_SMB_SHARE=<share> \
   FERRY_TEST_SMB_ROOT=<that folder> FERRY_TEST_SMB_USER=<user> \
   FERRY_TEST_SMB_PASSWORD='<password>' make test-smb
   ```
   Keep the output. Look for: the `--- session:` line (dialect, signed, encrypted); the
   `--- probe:` lines (is `stable_ids` Present? `case_sensitive`? `copy`?); the three `--- V-17:`
   lines; `--- large file:` for real throughput on your network; and any `SKIPPED` banner.
   Optional variables widen it: `FERRY_TEST_SMB_GUEST_SHARE` (a share guests may write to),
   `FERRY_TEST_SMB_READONLY_SHARE`, `FERRY_TEST_SMB_ENCRYPTED_SHARE`, `FERRY_TEST_SMB_DOMAIN`.
   The file `core/crates/ferry-store/tests/smb.rs` lists them all.
3. **Run it again over Tailscale** (settles the Tailscale half): turn Wi-Fi off or leave the
   house, then the same command with `FERRY_TEST_SMB_HOST=<the NAS's tailnet name or 100.x
   address>`. Then, back at home, with the local address as `FERRY_TEST_SMB_HOST` and the tailnet
   one as `FERRY_TEST_SMB_AWAY_HOST`, run `make test-smb ARGS=away_address`.
4. **Guest**, if the NAS has a guest share: `FERRY_TEST_SMB_GUEST_SHARE=<share> make test-smb
   ARGS=guest` with the other variables as before. Settles the guest half of V-01 for that server.
5. **On the iPhone** (settles "does it run on a phone"; needs the app to be able to add an SMB
   connection, which it cannot yet): add the NAS at home, list its shares, open a folder of a few
   hundred files, upload a photo and check its date on the NAS, play a large video and seek in
   it, rename a file on the NAS and sync again (it should be followed as a rename, not deleted
   and re-uploaded). Then the same on mobile data over Tailscale. Then lock the phone in the
   middle of an upload, wait a minute, unlock: the transfer should show as waiting and then
   resume, not fail.
6. **Android**: install the NDK, then `cargo build -p ferry-store --features smb --target
   aarch64-linux-android` must link. Repeat step 5 on an Android phone when the app exists.

When 2 to 5 pass, tick V-01 and V-17 in ROADMAP §3, remove their marks from SPEC §8.3 and
ARCHITECTURE §6.3, §7.3 and §14, and add what the NAS said to SPEC §27.

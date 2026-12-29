# Handoff: all of an SMB server's shares in one connection (core)

2026-12-28. The rule is SPEC §8.11; the build is ARCHITECTURE §7.3. This file is what the app side needs, what is not proven, and what was surprising.

## What exists

An SMB connection is to **all shares** (the default: `SmbSettings.share` is empty) or to **one share** (`share` names it). Both are first-class.

| | All shares | One share |
|---|---|---|
| The top of a location added at path `""` | The shares the account can open, as folders | The share's own top |
| A path | `media/films/a.mkv` | `films/a.mkv` |
| Free space | Per share (`location_usage_at`) | As before |
| A sync's folder | A folder inside a share, never the top | Any folder, the top included |

One share is exactly what an SMB connection was before, so every existing connection, location and sync keeps working with no migration: they all name a share.

Why the share is the top in one-share mode, rather than one path form everywhere: a person who chose one share expects to see its files, not a folder with one folder in it. The cost in code is nothing, because a folder inside a share on an all-shares connection is opened as the same single-share store anyway.

### Store (`core/crates/ferry-store/src/backend/smb/`)

- `server.rs`: `SmbServer`, a `Store` that lists shares at its top and routes `share/rest` to that share's `SmbStore`. `SmbServer::share_store(share, root)` hands out the plain single-share store on the same connection.
- `session.rs`: one TCP connection and one sign-in per server; each share opened (tree connect) on first use and kept, keyed by lower-cased name; a share the server closes is reopened alone.
- `SmbConfig::server(host)`, `SmbConfig::is_all_shares()`, `SmbShare::hidden`, `Entry::share`, `Reason::ShareLevel`, `Reason::SharesNotListed`.

### Boundary (`core/crates/ferry-ffi/src/`)

All additive; a record field that is new has a UniFFI default.

| Call or field | For |
|---|---|
| `SmbSettings.share` (now defaults to `""`) | `""` is all shares; a name is one share. This is how the app sets the mode |
| `smb_mode(settings) -> SmbMode` (`.allShares`, `.oneShare`) | Saying which mode a connection is in without the app comparing strings |
| `test_connection_draft(draft)` | With no share: signs in, counts the shares the account can open, `ok` and a summary such as "Connected to nas.local: 4 shares.". `report.shares` is always what the server *offers* (not filtered by access): the list to choose from in One Share |
| `add_connection`, then `add_location` with `path: ""` | Unchanged. The location is the server's top |
| `BrowseItem.is_share`, `FileEntry.share` | True for the rows at the top of an all-shares location. Draw as a share; offer no Rename, Move, Delete, and no New Folder or paste at that level |
| `add_sync_folder(location, "media/photos", create)` | Unchanged call. On an all-shares location it now also probes the folder (a second or so; it writes and removes a `.ferry-probe-…` folder there), because shares differ |
| `location_usage_at(location, path)` | Free space where `path` is. `location_usage` at the top of all shares answers `store.unsupported.missing_ability` |
| `update_connection` | Refuses a change of `share` (all to one, one to all, one to another) while a sync or a vault uses the connection |

Codes the app will meet, with the words the core carries for them:

| Code | When | Words |
|---|---|---|
| `store.unsupported.share_level` | Making, renaming, deleting or putting anything at the top of all shares | "Only shares are here. Open a share first." (`error_words`); the error's own message is particular, e.g. "A share cannot be made here; make folders inside a share." |
| `store.permission.shares_not_listed` | Listing the top when the server will not list shares for this account | "The server does not list its shares for this account. Name one share in the connection." |
| `sync.side.all-shares` | The top of all shares given as a sync's folder (`add_sync`, `update_sync`, `add_sync_target`, `check_sync_folders`) | "A sync needs a folder inside a share. Open a share and choose a folder there." |
| `connection.smb.share.in-use` | Changing a connection's shares while syncs use it | "Syncs use this connection, and changing its shares would change where they point. Add a new connection for the other shares, or remove the syncs first." |

### Suggested wording for the app's form

- A picker labelled **Shares** with two choices: **All Shares** (selected) and **One Share**.
- Under All Shares: "Every share you can open on this server appears as a folder."
- Under One Share: a **Share** field that can be typed in, with the names from the last test's `report.shares` offered beneath it. Footer: "Use this for a single share, or when the server does not list its shares."
- When a test or the top of a location answers `store.permission.shares_not_listed`: show its words with a button **Choose One Share** that switches the picker.
- In the folder picker for a sync, at the top of all shares: the shares are rows to open, and **Choose** is unavailable until inside one ("Open a share to choose a folder.").
- Editing a connection that syncs use: show the Shares picker disabled with "Syncs use this connection. To use other shares, add another connection." rather than letting the save fail.

### Command line

`ferry connection add nas --kind smb --host nas.local --user me` (no `--share`) is all shares; `--share media` is one. `ferry ls nas:` lists the shares (`s` in the first column with `--long`); `ferry connection list` shows `smb://me@nas.local (all shares)`.

## How to run and test

```sh
make smb-test       # no server: the rules against simulated shares (16 tests) and the rest of the backend
make stores-up
make test-smb       # against Samba: 30 tests, 7 of them for all shares
eval "$(scripts/stores/env.sh)" && cargo test --manifest-path core/Cargo.toml -p ferry-ffi --lib all_shares -- --nocapture
                    # through the boundary against Samba: test, browse, copy and move between shares, a sync that follows a rename
```

Without the environment the three boundary tests need, two of them print `SKIPPED` and pass; the third needs no server.

## Not proven, and what is needed

- **A share the account cannot open, in the shared fixture.** `scripts/stores/compose.yml` has no such share, so `a_share_the_account_cannot_open_is_left_out_of_the_list` skips under `make test-stores`, saying so. It passed against a Samba started by hand with one (`valid users = other`). To make it permanent, outside my paths: in `scripts/stores/compose.yml` add to the `smb` service `ACCOUNT_other`, `UID_other: "1001"` and `SAMBA_VOLUME_CONFIG_ferrylocked: "[ferry-locked]; path=/shares/locked; valid users = other; guest ok = no; read only = no; browseable = yes"` with a volume or tmpfs at `/shares/locked`; in `scripts/stores/env.sh` add `export FERRY_TEST_SMB_LOCKED_SHARE=ferry-locked`; mention it in `scripts/stores/describe.sh`. The guest test (`a_guest_sees_only_the_shares_that_admit_guests`) proves the same rule today with the fixture as it is.
- **⚠ V-38** Hidden shares (`C$`) listed, marked hidden, when the account can open them: only against simulated shares. Samba in the container has none. Needs a Windows server or a NAS with an administrator account.
- **⚠ V-39** A share removed from the server while in use is reopened alone, without ending the connection: only the status mapping is tested. Needs a server whose share can be removed mid-session.
- **⚠ V-40** A server that refuses to list shares answers `shares_not_listed`: only against simulated shares. Needs a server with share listing restricted for the account.
- Nothing here was run against the owner's NAS, a Windows server, on a phone, or over Tailscale (that is still ⚠ V-01).
- `make ios-build` was not run by me after the boundary changed: another agent's `make ios-test` was building at the time, and I did not start a second one. The boundary changes are additive (new fields have defaults), and the Rust side passes `make core-lint` and `make core-test` (1409 passed), `make core-deny`, `make docs-lint` and `make test-smb` (30 passed, the locked-share test skipped) at 230254c.

Rows for ROADMAP §3 (I do not edit it):

| V | Claim | How to settle it |
|---|---|---|
| V-38 | A hidden SMB share (`C$`) the account can open is listed at the top of all shares, marked hidden (SPEC §8.11) | List the top as an administrator of a Windows server or a NAS that has `$` shares |
| V-39 | A share removed while in use is reopened by itself and the other shares carry on (SPEC §8.11) | Remove a share from a server's settings during a session with two shares open; the next call on it is not found, the other share still answers, one connection throughout |
| V-40 | A server that will not list its shares answers `store.permission.shares_not_listed`, and a named share still works (SPEC §8.11) | Against a server with `restrict anonymous` or share enumeration denied to the account |

## Unfinished, and limits to know

- **A move between two shares shows no progress.** The operations queue treats a move inside one location as a store rename, with no fallback, so the store carries the whole move itself (copy, then delete): `SmbServer::above_layers`, which the registry puts round the layered store so that each read and write is timed and retried by itself (inside `rename`, under the layers, the whole move had thirty seconds). It is correct and loses nothing, but a large folder moved from one share to another runs as one silent step, and cancelling it leaves at the destination what had been copied so far (the source is whole). The better home for this is `ferry-ops`: treat two paths of an all-shares location that are in different shares as different stores, so its own copy-then-delete, with progress and its journal, does the work. That is a change in `ferry-ops/src/queue/copy.rs` (`same_store`), outside my paths.
- **A copy between two shares** goes file by file through the queue as usual, but each file's bytes pass through the device without byte-level progress (the queue believes the store is copying server-side).
- **A refused share is not asked again for a minute** by a look at the list. Someone who has just been given access on the server and pulls to refresh within that minute still does not see the share; opening it by path, or waiting, does.
- **`location_usage_at`** asks the share directly on the server's connection, outside the retry and timeout layers and the connection-state watch. One short request.
- **Share names in paths are kept as spelled.** `Media/x` and `media/x` reach the same files, but two sync folders so spelled would be two locations to the database, and its overlap check would not see them as one. Paths come from listings, which use the server's spelling, so this needs a typed path to happen.
- **Favourites and recents** on a connection whose shares were changed (allowed only when nothing uses it) point at paths that now mean something else; they answer not found, or another file of that name.

## The same idea for other servers (not built)

The router in `server.rs` is already written against a small trait (`Shares`: sign in, list the names, open one), which is how it is tested without a server. Lifting it out of `backend/smb` into a layer, with the "top holds containers only" rules, is perhaps a day, and then:

- **S3: an account's buckets.** Wanted, and more work than SMB. `S3Settings.bucket` becomes optional; listing needs `ListBuckets`, which the present client (OpenDAL) does not expose, so a signed request of our own; buckets live in different regions and, off AWS, sometimes at different endpoints, so each bucket needs its own client found by `GetBucketLocation`; and many keys are scoped to one bucket and may not list at all (Backblaze application keys, R2 tokens), which is the "one bucket" mode. Creating a bucket at the top would stay refused, as a share is.
- **WebDAV: nothing to do.** A WebDAV address already is a folder, and its top lists whatever collections the account has. "All shares" there is typing the address of the top (for Nextcloud, `/remote.php/dav/files/<user>/`). There is no separate list of containers to merge.
- **Google Drive: shared drives.** The analogue is "My Drive and every shared drive" at the top of one connection. The Drive backend would list shared drives beside the root; identities already differ per drive. Not looked at closely.

## What surprised me

- Samba lists every share to everyone, a guest included; the list says nothing about access. Opening each share is the only test, so the top of a server costs one tree connect per share the first time.
- The operations queue has no fallback when a same-location rename fails, which decided where the move between shares had to live.
- The shares of one Samba each report their own volume serial number, so file IDs do not collide across them there. A server that reports zero for all would give colliding IDs across shares at the top of the server; nothing depends on that, because a sync is always inside one share.
- The timeout layer times a `rename` as one call. My first version did the move between shares inside `SmbServer::rename`; under the layers any move longer than thirty seconds would have been cut off and retried over its own leftovers. Found by reading `layer/timeout.rs` after everything passed against Samba, where the test files were small. Now proven on a paused clock (`under_the_layers_a_long_move_between_shares_is_done_above_them`). Not proven with a file that really takes more than thirty seconds against a server.
- The share list (an RPC over the `IPC$` pipe) works over an encrypted session. The old code signed in a second time without encryption just to list; it now uses the one connection.

# Ferry: architecture

How Ferry is built, and why it is built that way.

[SPEC.md](SPEC.md) says what Ferry does; this document says how the code is arranged to do it. [ROADMAP.md](ROADMAP.md) says which phase builds each part. Section numbers here are stable and are cited from code as `ARCHITECTURE §6`; `make docs-lint` checks every citation. The marks `⚠ V-nn` and `D-nn` mean what they mean in SPEC.md: an open question in ROADMAP §3, and a settled decision in SPEC §4.

**Status**, 2026-12-24. Phases 1 and 2 are built: every crate named below but `ferry-git` has its behaviour and its tests, and the iPhone and iPad app is built over the core. `ferry-git`, the HTTPS and WebDAV server in `ferry-serve`, background work on iOS and the whole Android app are not built; where a section describes one of them, it describes the design. ROADMAP §1 says exactly what exists.

## Contents

1. [The shape](#1-the-shape) · 2. [Options considered](#2-options-considered) · 3. [What lives where](#3-what-lives-where) · 4. [Crates and runtime](#4-crates-and-runtime) · 5. [Errors, events and logging](#5-errors-events-and-logging)
6. [The storage interface](#6-the-storage-interface) · 7. [Backends](#7-backends) · 8. [Data model](#8-data-model) · 9. [The boundary between core and apps](#9-the-boundary-between-core-and-apps) · 10. [Platform storage](#10-platform-storage)
11. [Toolchain and repository layout](#11-toolchain-and-repository-layout) · 12. [Build, release and CI](#12-build-release-and-ci) · 13. [Testing](#13-testing) · 14. [Dependencies](#14-dependencies) · 15. [The daemon and the terminal screen](#15-the-daemon-and-the-terminal-screen)

---

## 1. The shape

One Rust core does the work; each platform gets a thin native app (D-01).

```mermaid
flowchart TB
    subgraph apps[Native apps]
        direction LR
        ios["<b>iPhone and iPad app</b><br/>SwiftUI · Quick Look · Keychain<br/>Shortcuts · background tasks · Files"]
        android["<b>Android app</b><br/>Jetpack Compose · Keystore<br/>WorkManager · intents"]
        cli["<b>ferry</b> command-line tool<br/>Mac and Linux · the test harness"]
        later["<i>Later: Mac and Windows</i><br/>native shell per platform"]
    end

    ffi["<b>ferry-ffi</b> · generated bindings (UniFFI)<br/>Swift and Kotlin call the same Rust API"]

    subgraph core[Shared core, written in Rust]
        direction LR
        engine["<b>Sync engine</b><br/>snapshots, plans,<br/>conflicts, trash"]
        ops["<b>File operations</b><br/>queue, archive,<br/>search, thumbnails"]
        vault["<b>Vault layer</b><br/>Cryptomator format,<br/>wraps any location"]
        git["<b>Git</b><br/>libgit2, GitHub"]
        serve["<b>Built-in server</b><br/>HTTPS shares, WebDAV,<br/>loopback player"]
        db[("<b>State store</b><br/>SQLite")]
        store["<b>Storage interface</b><br/>one API for every location"]
    end

    subgraph stores[One backend per kind of store]
        direction LR
        device[On device] ~~~ smb[SMB] ~~~ drive[Google Drive] ~~~ s3[S3] ~~~ webdav[WebDAV] ~~~ icloud["iCloud Drive<br/><i>Swift, in the app</i>"]
    end

    ios --> ffi
    android --> ffi
    cli --> ffi
    later -.-> ffi
    ffi --> core
    engine --> store
    ops --> store
    vault --> store
    serve --> store
    store --> stores
```

**The apps own everything the user touches and everything the operating system schedules. The core owns everything that must behave identically on both platforms:** what gets copied, when a conflict is raised, how a vault is decrypted.

Three properties of this shape do most of the work in the rest of the document:

1. **Every store looks the same from above.** The engine, the browser, the server and the vault layer use one storage interface and nothing else (§6). Remote-to-remote sync, a vault on any store, and a web share of an S3 folder all fall out of that without their own designs.
2. **The boundary is coarse.** A few dozen calls such as "list this folder", "plan this sync" and "run this plan", with progress reported as one stream (§9). Chatty boundaries are where shared-core projects get slow and fragile.
3. **Planning is pure.** The planner is a function from two listings, a snapshot and settings to a plan, with no I/O. That is what lets thousands of generated scenarios run in seconds, on a laptop, before any phone is involved (§13).

---

## 2. Options considered

| Option | Interface on iOS | What is shared | Verdict for this app |
|---|---|---|---|
| **Rust core, UniFFI, SwiftUI and Compose** | Fully native | Engine, backends, vaults, git, server | **Chosen.** The native parts (Files integration, background transfers, biometrics) need native code in any option |
| Kotlin Multiplatform with Compose on iOS | Drawn by Compose, not system controls | Interface and logic | No mature Kotlin libraries for SMB, vaults or git, so a Rust or C core is still needed underneath |
| Flutter with a Rust core | Drawn by Flutter | Interface and logic | One interface to write, but the least native feel, and extensions still need native code |
| Tauri mobile | A web view | Interface and logic | Thin mobile plugin coverage for background and file-provider work |
| Embedding rclone | Any | Backends and sync | Huge backend list, but rclone's own documentation says the iOS build is untested, and it brings a Go runtime |

The cost of the chosen option is writing the interface twice. The interface is the smaller half of this app, and "looks like Apple made it" is a stated goal (SPEC §1.1) that a shared interface cannot meet.

**The pattern is proven.** UniFFI generates Swift and Kotlin bindings from a Rust interface, including async functions. It is at version 0.33 and Mozilla describes it as ready for production though short of 1.0. Firefox on iOS and Android and Bitwarden's mobile apps ship this way. Every minor release so far has had breaking changes, so the version is pinned exactly (§11.1).

---

## 3. What lives where

| Shared Rust core | Native app |
|---|---|
| Sync planning, snapshots, conflicts, trash | Every screen and gesture |
| Storage backends | Quick Look, system thumbnails, the text editor component |
| Vault encryption | Keychain and Keystore |
| Git and the GitHub client | Background scheduling and system transfer sessions |
| Web and WebDAV server | Files app location and Android documents provider |
| Database: syncs, favourites, recents, history, settings | Shortcuts actions, widgets, notifications |
| Markdown rendering (so both platforms render identically) | The iCloud Drive backend (Swift, §7.2) |
| Bonjour: nothing. | Bonjour browsing and announcing, through the platform's own API |

The test for where something goes: **if it must behave identically on both platforms, it is core. If only the platform can do it, it is app, and the core reaches it through a service the app provides (§9.3).** Decisions go in the core; screens stay thin. That keeps the cost of the second interface down.

---

## 4. Crates and runtime

```mermaid
flowchart BT
    store[ferry-store]
    db[ferry-db]
    vault[ferry-vault] --> store
    engine[ferry-engine] --> store
    engine --> db
    ops[ferry-ops] --> store
    ops --> db
    git[ferry-git] --> store
    serve[ferry-serve] --> store
    serve --> db
    mosh[ferry-mosh]
    ffi[ferry-ffi] --> vault & engine & ops & git & serve & mosh & backup
    backup[ferry-backup]
    wire[ferry-wire]
    daemon[ferry-daemon] --> ffi & wire
    config[ferry-config] --> ffi
    tui[ferry-tui] --> wire
    cli[ferry-cli] --> ffi & config & daemon & wire & tui
    apps([iOS and Android apps]) -.-> ffi
```

| Crate | Responsibility | May depend on | First phase |
|---|---|---|---|
| `ferry-store` | The storage interface, every backend, retry and rate-limit layers | (nothing in the workspace) | 1 |
| `ferry-db` | The SQLite database, migrations, typed queries | (nothing in the workspace) | 1 |
| `ferry-vault` | Cryptomator format 8 as a location that wraps another location | `ferry-store` | 1 read, 3 write |
| `ferry-engine` | Sync planning, snapshots, conflicts, trash, run journal, triggers | `ferry-store`, `ferry-db` | 1 |
| `ferry-ops` | Copy, move, delete, archive, search, thumbnails, the transfer queue | `ferry-store`, `ferry-db` | 2 |
| `ferry-git` | Working copies, the one-button sync, the GitHub client | `ferry-store`, for its HTTPS client | 5 |
| `ferry-serve` | The HTTPS and WebDAV server and its certificates; the loopback player | `ferry-store`, `ferry-db` | 2 loopback, 6 shares |
| `ferry-mosh` | A mosh client of Ferry's own, for a terminal that lives through sleep and changes of network. Knows nothing of SSH or files | (nothing in the workspace) | SSH |
| `ferry-backup` | The file a configuration is backed up in (SPEC §13): its format, its limits, its encryption, the names of copies. Knows nothing of the database or of secret stores | (nothing in the workspace) | 4 |
| `ferry-ffi` | The only crate the apps link. Owns the runtime and exposes the API | All of the above | 1 |
| `ferry-wire` | What `ferry` and its daemon say to each other, and the socket they say it over (§15.3) | (nothing in the workspace) | Computer |
| `ferry-daemon` | The lock on the data folder, the daemon's server, the state of every sync (§15) | `ferry-ffi`, `ferry-wire` | Computer |
| `ferry-config` | The setup file: read, checked, changed, made true in the core (§15.4) | `ferry-ffi` | Computer |
| `ferry-tui` | The terminal screen: a view of the daemon, and nothing else (§15.9) | `ferry-wire` | Computer |
| `ferry-cli` | Command-line build over the same API; the daemon's program | `ferry-ffi`, `ferry-config`, `ferry-daemon`, `ferry-tui`, `ferry-wire` | 1 |

**This table is enforced.** `core/tests/tests/architecture.rs` reads every crate's manifest and fails when a dependency appears that the table does not allow. Changing the table is a design change: update this section and the test in one commit.

Why the graph is this shape:

- `ferry-store` and `ferry-db` are leaves. A backend never knows about syncs; the database never knows about stores.
- `ferry-vault` depends only on `ferry-store` because a vault *is* a store. The engine never learns that one of its sides is encrypted.
- `ferry-engine` and `ferry-ops` do not depend on each other. The engine is the automatic path and the operations queue is the manual one; they share stores and the database, not code paths, so a change to manual copying cannot change what sync does.
- `ferry-git` knows a folder and its remote, not the database. Which location that is, whose token it uses and when it syncs by itself is `ferry-ffi`'s to know. It uses `ferry-store` for one thing: certificates and trust are set up in one place (§7.8).
- Nothing but `ferry-ffi` sees everything, and nothing sees `ferry-ffi` but the apps and the program for a computer, which is `ferry-cli` with `ferry-config` and `ferry-daemon`.

### 4.1 Runtime

- **One runtime.** `ferry-ffi` owns one multi-threaded Tokio runtime for the whole process: two to four worker threads, by the number of cores, and at most sixteen more for blocking file work. It is created the first time the core is used and lives until the process ends. Stopping the core cancels every task and waits for each to wind down; the idle workers stay parked, which costs nothing. The apps never create threads for core work.
- **Exported calls do their work on that runtime.** UniFFI polls an exported `async fn` on whichever thread the caller's executor wakes it on, a Swift concurrency thread or a Kotlin dispatcher, where there is no Tokio context. So every exported call hands its work to the runtime (`runtime::run`) and only awaits the task's handle from outside. A panic in the core becomes an `Internal` error in the app instead of taking it down. This is why the functions are not exported with UniFFI's `async_runtime = "tokio"`: that runs the future on a second, single-threaded runtime of its own.
- **In an iOS app** this works: on the iOS 27.3 simulator the app with the core running uses about 24 MB, of which the core's runtime is a small part (SPEC §27 has the measurements). On a device, and inside an extension's limit, it is not yet measured: ⚠ V-02.
- **Cancellation.** Every long-running call returns a handle with a cancel method. Cancellation takes effect between files, and between chunks inside a transfer.
- **Platform services.** The core cannot reach the Keychain, picked folders, system transfer sessions or network state by itself. The app supplies each as an object the core calls back into (§9.3).
- **Unsafe code** is forbidden across the workspace by lint. `ferry-ffi` relaxes that for the generated UniFFI scaffolding, and only that crate may: its own lint table is the workspace's with `unsafe_code` denied, not forbidden, and the crate allows it at its root, because the macros expand to `extern "C"` functions wherever something is exported. No `unsafe` is written by hand there. `core/crates/ferry-ffi/tests/boundary_rules.rs` fails if any appears, or if the crate's lints drift from the workspace's. **`ferry-git` holds the only hand-written `unsafe`: one block, in `src/setup.rs`.** git2 marks three functions unsafe because they change libgit2 for the whole process: registering a transport, setting where configuration is looked for, and turning off the check of who owns a folder. A fourth call, to `libgit2-sys` itself, turns on flushing to the disk (§7.9). The block runs once, behind a `OnceLock` that every use of libgit2 waits for. The crate also holds the only C written for Ferry, `android/strcasecmp.c`, for x86_64 Android alone (§7.9). `core/crates/ferry-git/tests/unsafe_code.rs` fails if there is a second block or a second C file, or if the lints drift.

---

## 5. Errors, events and logging

### 5.1 Errors

Every failure the apps can see is one of these kinds, with a stable code, a retryable flag and optional detail such as the path. Apps turn a kind into words (SPEC §22.4: library error text never stands alone); they never parse messages.

| Kind | Meaning | Typical handling |
|---|---|---|
| `Auth` | Credentials rejected or expired | Stop the run; mark the connection as needing sign-in |
| `Unreachable` | Host not found, refused, or timed out | Retry; then report as **waiting, not failed** |
| `NotFound` | Path does not exist | Per operation |
| `Permission` | The store or the system refused access | Report with the path |
| `Conflict` | A precondition failed: the file changed underneath | Re-plan the item |
| `Unsupported` | The store cannot do this | Fall back or skip with a reason |
| `Corrupt` | Data failed verification: bad vault chunk, size mismatch after transfer | Never retried silently; reported |
| `Quota` | Store is full or rate-limited | Back off; report |
| `Locked` | A vault is locked or the app is locked | Report as waiting |
| `Cancelled` | The user or the system cancelled | No error shown |
| `Internal` | A bug | Logged with detail |

The split between `Unreachable`/`Locked` and everything else is what lets the interface keep "waiting" apart from "failed" (SPEC §16.3). A backend that maps a timeout to the wrong kind breaks that promise, so each backend's error mapping is tested.

#### 5.1.1 Codes

A code is a short, stable string: `store.unreachable.timeout`, `vault.locked`, `sync.overlap`. It is what a failed item of a run or a transfer keeps as its reason, in a database row, and what a script matches. Codes are part of the public surface (SPEC §24.3): one is never renamed or given a new meaning.

- **A store's failure is `store.<kind>` or `store.<kind>.<reason>`**, the kind in lower case and the reason where the backend knew one (`store.conflict.already_exists`, `store.unsupported.too_large`). A failed sync item carries the kind alone (`unreachable`, `conflict`) or one of the engine's own reasons for an item it would not or could not sync (`changed`, `trash_failed`, `link`, `duplicate_name`), or `disk_error`, the one reason of a store that stands for itself: it is of kind `Corrupt`, whose words would be wrong.
- **One code has one meaning wherever it was raised.** A server certificate the device does not trust is `store.tls.untrusted` whichever backend met it and whichever crate carried it: the app answers that code by showing the certificate and offering to trust it (SPEC §8.7), and matches no message text. It is still of kind `Unreachable`, with the reason kept beside it.
- **The table of codes is closed and is in the code**, `ferry-ffi/src/codes.rs`, with plain English for every row. `error_codes()` returns it and `error_words(code)` the words for one; `ferry errors` prints it. A test fails when a kind or reason a store can raise has no row.
- **The decision on words.** An item's failure crosses as a code *and* words: `RunItemRecord.error_message` beside `error_code`. The words come from the table, not from the library that failed: a library's message is for the log (SPEC §22.4), is in no particular language, may name what a row should not, and would be stored ten thousand times when a server goes away mid-run. An app with its own translated string for a code shows that, and falls back on the core's words for a code it has no string for, so no row ever shows a bare code.

### 5.2 Events

The apps subscribe once to a stream of typed events and drive every live display from it: run started, run progress, run finished, item failed, conflict raised, transfer progress, connection state changed, vault locked or unlocked, server request served, and settings changed. There is no polling across the boundary.

### 5.3 Logging

The core writes its log to rotating files in the app's container, `<support>/logs/ferry.log` and up to nine older ones of 2 MB each, so 20 MB at most, and nothing older than 7 days. Logs contain numbers, counts and error codes, and paths only at the Detailed level and never from inside a vault. **They never contain credentials, tokens, vault keys or file contents.** Nothing is sent anywhere; the user exports the log from Diagnostics. SPEC §14.6 has the rule for what a line may hold.

The log lives in `ferry-ffi` (`log.rs`), which is the one crate that sees everything: it writes what crosses the event stream (a run started, a pair finished, a vault locked, a connection's state) and what the scheduler decides, so the crates below it need no logging of their own and cannot leak through it. Every line passes the scrubber before it is written. The secret store the app provides is wrapped on the way in (`WatchedSecrets`), so every value that is stored or fetched is known to the scrubber from then on, and each JSON string inside a stored record separately, because a token is logged, if ever, without the record around it.

---

## 6. The storage interface

Every store implements one interface. The engine, the browser, the server and the vault layer use nothing else.

- A **connection** is a server or account: one SMB host, one bucket, one Drive account.
- A **location** is a connection plus a root path. A device folder is a location with no connection. A vault is a location that wraps another location.

### 6.1 Operations

| Operation | Does | Notes |
|---|---|---|
| `list(dir)` | Streams the entries of one folder | Paged; the caller can stop early |
| `walk(dir)` | Streams every entry below a folder | Uses a flat listing where the store has one (S3); otherwise parallel `list` calls |
| `stat(path)` | Returns one entry | |
| `read(path, range)` | Streams bytes | Range is optional |
| `write(path, bytes, options)` | Writes a whole file and returns its new entry | Options: expected size, modified time to set, and a precondition on the version being replaced |
| `create_dir(path)` | Creates a folder and any missing parents | |
| `delete(path)` | Deletes one file or one empty folder | Recursive deletion is built above this, so it can be journalled |
| `rename(from, to)` | Renames or moves inside the location | |
| `copy(from, to)` | Copies inside the store without downloading | Only where the store supports it |
| `set_modified(path, time)` | Sets the modified time | Only where the store supports it |
| `changes(cursor)` | Returns what changed since a cursor | Only where the store has a change feed. A change is an entry at a path, a path removed, or `Gone`: an identity that is no longer here, when the store cannot say what path it had. The engine scans from it (SPEC §6.23) |
| `usage()` | Returns space used and available | Optional |
| `probe()` | Tests what the location can actually do | Run when a location is added |
| `thumbnail(path, pixels)` | Returns the picture the store itself keeps of a file, or nothing | Only where the store draws them (`Abilities.thumbnails`): Google Drive. At most 1 MiB, named by its first bytes (JPEG, PNG, GIF, WebP). Every other store answers nothing without being asked, and so does a vault whatever it is kept on (SPEC §9.6) |
| `direct_request(path, upload or download)` | Returns one HTTP request (method, address, headers, how long it is good for) that moves one file with no further credentials | Only where the store can (`MissingAbility` otherwise): S3 pre-signs; Drive opens a resumable session for an upload and gives a token-bearing request for a download; the simulated store when told to. It is a permission: its `Debug` shows none of it, and nothing stores it (§9.4) |

`delete` is deliberately small. A recursive delete that fails halfway must be resumable and reportable file by file, so recursion lives in the engine and the operations queue, where the journal is.

**Rules every store keeps.** They are written out on the `Store` trait in `ferry-store`, and the conformance suite (§7.7) checks each one.

- `write`, `rename`, `copy` and `create_dir` create missing parent folders, so a caller never has to know whether a store has real folders.
- Nothing is replaced by accident. `rename` and `copy` refuse a destination that exists. Only `write` replaces, and only a file.
- A missing path is `NotFound`. The wrong kind of thing is `Conflict` with a reason (`NotAFolder`, `IsAFolder`, `FolderNotEmpty`, `AlreadyExists`, `VersionMismatch`). An operation the store lacks is `Unsupported` with the reason `MissingAbility`. A body that is not the promised size is `Corrupt`.
- Looking below a file or a link is `NotFound`; making something there is `Conflict`.
- `stat` answers at the path it was asked for. Only a listing shows a name as it was written.
- `write` returns the entry `stat` would return at that moment, so the engine records size, time, version and identity without a second round trip.
- On a store without empty folders, a folder exists exactly while something is below it: `create_dir` succeeds and creates nothing, and listing a folder with nothing below it is `NotFound`. The root always lists.

### 6.2 Entry

Every listing and `stat` returns the same record.

| Field | Meaning |
|---|---|
| `path`, `name` | Relative to the location root |
| `kind` | File, folder, link, or other |
| `size` | Bytes; absent for folders |
| `modified` | The store's modified time, if it has one |
| `version` | An opaque tag that changes when content changes: ETag, Drive version, or absent |
| `store_id` | A stable identity that survives renames: file number, Drive file ID, or absent |
| `hash` | A content hash and its algorithm, only when the store supplies it without reading the file |
| `hidden`, `read_only` | Flags, where the store has them |

In code the record is `Entry`. It is built with `Entry::file`, `Entry::folder` and `with_` methods and is marked non-exhaustive, so a field can be added without breaking a backend. A path is a `RelPath`: always well formed (no leading slash, no `.` or `..`, so it cannot climb out of its location), kept exactly as written, and compared through `RelPath::key`, which gives the NFC form and, for a store that ignores case, the case-folded form (SPEC §3). A time is a `Timestamp` in UTC milliseconds, with the 2-second tolerance as `Timestamp::same_as`.

### 6.3 What each store can do

**The engine chooses its method from these flags and never from the store's name.** "Probed" means it varies by server or volume, so Ferry tests it when the location is added and stores the answer.

| Ability | Device | SMB | S3 | Google Drive | WebDAV | SSH |
|---|---|---|---|---|---|---|
| Set modified time | Yes | Yes | No | Yes | Probed | Yes, whole seconds |
| Version tag | No | No | Yes (ETag) | Yes (head revision) | Usually (ETag) | No |
| Content hash without reading | No | No | Sometimes | Yes (MD5) | Rarely | No |
| Stable ID | Yes | Probed (⚠ V-17) | No | Yes | No | No |
| Rename in one step | Yes | Yes | No: copy then delete | Yes | Yes | Yes |
| Copy inside the store | Yes | Probed | Yes | Yes | Yes | Where the server has `copy-data` |
| Change feed | While Ferry runs | Later | No | Yes | No | No |
| Empty folders | Yes | Yes | No | Yes | Yes | Yes |
| Case-sensitive names | Probed | Probed | Yes | Yes, and allows duplicates | Probed | Probed |
| A write appears only when complete | No: needs a temporary name | No: needs a temporary name | Yes | Yes | Probed; a temporary name is used | Where the server has `posix-rename`, through a temporary name |

A vault inherits the abilities of the location under it, with two changes: it never has a content hash, and its names are limited by the vault format. iCloud Drive has stable IDs and is otherwise like a device folder whose files may not be downloaded (§7.2).

This table is why S3 and WebDAV, which cannot set times, still sync correctly: each side is compared with its own snapshot record (SPEC §6.1), so a store only has to be consistent with itself.

**The flags in code.** `Abilities` is a set of `Ability` flags, the step of the store's modified times in milliseconds, and its name rules (SPEC §6.5). The rows of the table are `SetModified`, `VersionTags`, `ContentHash`, `StableIds`, `AtomicRename`, `Copy`, `ChangeFeed`, `EmptyFolders`, `CaseSensitive` and `AtomicWrites`. The code needs eight more to say everything the engine asks:

| Flag | Says |
|---|---|
| `Write` | The location accepts writes at all. Off for a read-only share |
| `ModifiedTimes` | Entries carry a modified time |
| `Rename` | `rename` can be called. `AtomicRename` says it is one step; S3 has the first and not the second |
| `NormalizationSensitive` | Composed and decomposed Unicode forms are different names here |
| `WriteIfAbsent`, `WriteIfVersion` | `write` honours a precondition: nothing there, or the version expected |
| `RangeReads` | `read` honours a byte range without fetching the whole file |
| `Usage` | `usage` reports numbers |

**`Abilities.partial_listings` is a field beside the flags, and not an ability.** It is true when this store's listings may leave out entries that are there. One store sets it today: a vault unlocked to skip the entries it cannot read (SPEC §10.4), and with it a folder of that vault used as a side (SPEC §6.21).

| | An ability | `partial_listings` |
|---|---|---|
| Says | What the store can do | How this handle was opened |
| Declared by | The backend, then corrected by the probe | Nobody: `Abilities::all()` and `Abilities::none()` leave it off, and `with_partial_listings` sets it |
| Kept with the location | Yes | No. It ends when the vault is locked or unlocked the ordinary way |
| Through a layer or a vault | The two sets are intersected: what both have | Kept if either has it (`intersect`), so no wrapper can lose it |
| The engine's use | Chooses a method | Refuses to run: the pair ends *waiting* with `locked.skipping_unreadable:hub` or `:target`, before anything is read, cleared or planned (SPEC §6.20 rule 24, SPEC §16.3) |

It rides with the abilities because that is what every layer already passes on and what the engine already asks of each side when it opens it. An entry left out of a listing looks deleted, and the planner cannot tell the difference; the store can, so the store says so. At the boundary (§9.7) the same fact of the vault is `VaultStatus.skipping_unreadable`.

**`Abilities.thumbnails` is the second field beside the flags**: the store keeps pictures of its files and `thumbnail` is worth calling. Like `partial_listings` it is not an `Ability`: it is not probed, not kept with the location and not a row of the table, because the engine never chooses a method by it; only Browse asks. Unlike `partial_listings` it is lost through any wrapper that does not pass it on by name: `intersect` always clears it, the four layers and `Subtree` forward the call and so keep the store's own answer, and a vault declares it off and answers nothing, so no arrangement of stores can hand a vault's row a picture its store drew.

Three flags rest on another: `SetModified` on `ModifiedTimes`, `WriteIfVersion` on `VersionTags`, `AtomicRename` on `Rename`. **A declaration must be right in both directions.** A store that claims an ability it lacks sends the engine down a path that fails; one that hides an ability it has makes the engine do work it need not, and is just as much a lie about which method is in use. The conformance suite fails both.

**The probe is written once.** `probe::run` tests any store through the interface alone, inside a scratch folder `.~probe-<id>` at the root that it removes: it writes a file and looks at what the entry carries, asks for the same name in another case and another Unicode form, sets a time and reads it back to find the step, renames, copies, makes an empty folder, reads a range, tries both preconditions, and writes one name of each kind SPEC §6.5 lists to see which the store refuses or silently changes. To learn whether a half-written file is visible it holds a write open after the first chunk and looks. A location that refuses writes is reported as read-only, not as an error. Whether a rename is one step cannot be seen from outside, so that flag stays as declared.

### 6.4 Layers

Each backend is wrapped in the same four layers, in this order from the outside in.

1. **Name rules.** Rejects names the store cannot hold. SPEC §6.5 gives the rules; Ferry never rewrites a name to make it fit.
2. **Concurrency limit.** A cap on parallel requests per connection: 4 by default, 2 for Drive. A connection never waits for itself (below).
3. **Retry.** Repeats safe operations on transient errors with backoff. Writes are retried only when they can be restarted from the beginning.
4. **Timeout.** 30 seconds without progress fails the request; 60 seconds for hosts reached over Tailscale.

Layers are written once and tested against the simulated store (§7.7), so a new backend gets them for nothing.

A fifth, `layer::Subtree`, is not part of the stack and is applied where it is wanted: it presents one folder of a store as a store of its own. Every path going in is put under the folder and every path coming out has it taken off; an entry outside the folder never appears. It is how a folder inside a vault is one side of a sync (SPEC §6.21): the vault's unlocked handle with `Subtree` around it, so the folder is exactly as locked as the vault. Its abilities, change feed and usage are the store's own; the identity marker and the sync's trash are files inside the folder like any others.

A sixth, `layer::Watch`, changes nothing: it passes every call through and tells a `Watcher` how it ended. *Reached* is told when a plain call succeeds, and when a listing, a walk or a read delivers its first item or ends cleanly with none (opening one is not counted: a backend may open lazily); every error is told with its kind, from a call or from the middle of a stream. A thumbnail that is no picture, a usage with no numbers and a direct request are not counted as reached, because a backend answers them without asking the server. The registry puts it outside the four layers of every remote location, so its watcher hears the answer the caller got, after the retries, and `ferry-ffi/src/reach.rs` keeps the connection's state from it (SPEC §8.10): which failures say something about a connection, the memory of what the database holds, and the rule that it is written only on a change or every five minutes are there, not in the layer. A device folder, a vault's own failures and a store an app attaches are not watched; a vault's backing store on a connection is.

What each layer does at the edges, as built (`ferry_store::layer`; `layer::stack` applies all four):

- **Names** checks only what would be *created*: a write, a new folder, the destination of a rename or copy. A file that already has a bad name can still be listed, read, renamed away and deleted. The refusal carries the exact rule broken, so the engine can report it once.
- **The limit** belongs to a connection, not a location: every location stacked from the same `LayerConfig` shares its slots. An open listing or download holds its slot until it is finished or dropped. The limit sits outside the retries, so a request that is backing off keeps its slot and a struggling server is not handed more work. **Nobody waits for themselves.** A caller that holds a slot and asks the same connection for another can wait for ever once every slot is held that way, and no timeout ends it, because the timeout is inside the limit. Two rules make that impossible. A request made *while another request of the same connection is being driven* rides on that request's slot: the read a write's body makes, which is every copy within one connection. And when requests are waiting and nothing on the connection has moved for two seconds (`layer::STALL`: no request finished, no listing or read delivered anything, no write took a byte), one waiting request is let through over the limit, and again every two seconds while nothing moves. A busy connection never looks like that, so the cap holds whenever it matters; `ConcurrencyLimit::let_through` counts how often it gave way, and a test holds the vault to zero. Code above the layers should still not hold a listing or a read open while asking the same store for something else: read it to the end, then ask (`ferry-vault`'s `list` does, SPEC §27, 2026-12-23).
- **Retry** goes by the error's own retryable flag (`Unreachable` and `Quota` by default; a full disk says no). Four attempts, waiting about 0.5, 1 and 2 seconds, each shortened by up to a fifth at random, and never shorter than the wait a server asked for. A write is repeated only when its `Body` can be produced again. A read that breaks part-way is resumed from the byte it reached, where the store has ranged reads. When a repeated `delete` finds the path gone, or a repeated `rename` finds the source gone and the destination there, the earlier attempt did the work and its answer was lost: that is success. A repeated `copy` or guarded `write` that finds its destination taken is reported as the `Conflict` it is, because nothing at this level can tell a lost answer from someone else's file; the engine looks again.
- **Timeout** measures progress, not duration. A plain call must answer within the allowance; a listing or read must open within it and then deliver each next item within it; a write must keep taking bytes from its body. A timeout is `Unreachable`, so it is retried and then shown as waiting. One gap is known: a copy inside the store gives no sign of progress, so a server that takes longer than the allowance to copy a very large object is cut off.

### 6.5 How the interface is written

- **Async methods are boxed futures, through `async-trait`.** The interface is used as `Arc<dyn Store>`: the engine holds two stores of unknown type, a vault wraps any store, and each layer wraps any store. Rust's own `async fn` in traits cannot be used behind `dyn`, so each method returns a boxed `Send` future. The cost is one allocation per call, beside a network round trip or a system call.
- **Listings and content are streams that own their state**, so they can move into tasks and through layers without borrowing the store. Backends fetch lazily; a caller that has seen enough drops the stream.
- **A write takes a `Body`** that knows whether it can be produced again: bytes in memory and a reopenable source can, a one-shot stream cannot. That is the fact the retry layer needs.
- **Cancellation is dropping.** Dropping a call or a stream stops the work behind it. A `CancelToken` turns a cancel request from another thread into exactly that, and yields `Cancelled`. The only thing a dropped write may leave is a partial file, and only where the store declares its writes are not atomic.
- **Errors carry a kind, a finer reason, a retryable flag, an optional wait and an optional path** (§5.1). The message is for the log.
- **A backend written in Swift** (§7.2) does not implement this trait across the binding. `ferry-ffi` declares a callback interface with paged listings and chunked reads, and a small Rust adapter presents it as a `Store`. Streams do not cross the binding; pages do. Not built yet.
- **A backend does not retry, limit, time out or police names.** The layers do. A backend declares its abilities, maps its errors, and passes the suite.

---

## 7. Backends

Library facts in this section were checked against each project's documentation on 2026-12-22. **None of the libraries has been run on a phone yet.** What each store does as the user sees it is SPEC §8; this section is how.

| Store | Library | Phase |
|---|---|---|
| Device folders | Rust standard library, with native calls for picked folders | 1 |
| iCloud Drive | A Swift backend in the app | 2 |
| SMB | [`smb2`](https://github.com/vdavid/smb2) 0.44 (§7.3 says why not [`smb`](https://docs.rs/crate/smb/latest)) | 1 |
| S3 and compatibles | [OpenDAL](https://opendal.apache.org/docs/rust/opendal/services/index.html) 0.60 | 1 |
| Google Drive | A direct client for Drive's own API | 1 |
| WebDAV | OpenDAL 0.60 | 3 |
| SFTP, OneDrive, Dropbox | OpenDAL | Later |

OpenDAL supplies S3 and WebDAV. SMB, Google Drive and iCloud Drive each have their own client: OpenDAL has no SMB service, and it hides the file IDs that Drive sync depends on.

### 7.1 Device folders

- Plain paths use the Rust standard library.
- A folder picked on iOS is held as a bookmark in the `location` table. The app resolves it and opens an access window around each operation, through the folder-access service (§9.3). For folders owned by another provider the final move into place goes through the system's file coordinator, called from the core through the app.
- File-system events are a hint to start an on-change run. Every run still scans; events alone are never trusted.

As built (`ferry_store::backend::device`):

- **It declares what a local folder really does.** A write is not atomic: the file appears empty and fills, and a failed or cancelled write leaves what had arrived. The engine therefore always uses a temporary name here (SPEC §6.6); the rename that finishes it is one step. No version tags, no content hashes, and no change feed: events are a hint, so `changes` is unsupported.
- **Identity** is the device number and file number, in hexadecimal, for files and folders alike, so a renamed folder is followed too (SPEC §6.4).
- **What varies is probed.** `DeviceStore::new` declares the platform's usual answer (names matched without case or Unicode form on Apple systems, exactly elsewhere); `probed()` tests the folder itself, which matters for SD cards and USB drives.
- **Links are reported and never followed.** Every folder on the way to a path is checked not to be a link, and files are opened with no-follow, so a link inside a location cannot lead a sync out of it. The root itself may be reached through a link.
- **Nothing is overwritten by a rename or a copy.** Rename uses the system's exclusive form (`renameat2` with no-replace on Linux and Android, `renamex_np` on Apple systems) and falls back to looking first where the file system lacks it. A copy creates its destination exclusively, copies inside the kernel where it can, and carries the source's modified time.
- **Writes are flushed to the device** before they return, so that an item the journal marks done survives a power cut. Tests turn this off.
- **Usage** is the volume's, from `statvfs`, not the folder's.
- **The folder-access service** (§9.3) is the `FolderAccess` trait: the backend opens it before every operation and holds it until the operation, or the stream it returned, is finished. The move through the file coordinator is not built.
- Names that are not UTF-8 cannot be paths in Ferry and are left out of listings. They cannot occur on Apple's file systems.

### 7.2 iCloud Drive

iCloud needs system calls that the Rust standard library does not have: file coordination, the metadata query that reports placeholders and upload state, the calls that download and evict a file, and file versions. The core sees an ordinary store whose entries carry true sizes and dates for files that are not downloaded.

The first design was a whole backend written in Swift (`PlatformStore`, §9.3, which still has only its one proving call). **What is built divides the work the other way**, because the rules that keep a sync safe are the ones that most need the core's tests: the files are read and written by the device backend (§7.1), in Rust, and the app supplies only what the platform alone can do, as one small service.

- **`ferry_store::backend::device::CloudStore`** is a `DeviceStore` and a `CloudFiles`. It is a store like any other: it passes the conformance suite (§7.7), alone and behind the four layers.
- **`CloudFiles`** is seven calls on absolute paths: `items(folder)` and `item(path)` (what the service knows of each item: real name, size and time of its content, whether the content is on the device, whether it has gone up, versions held back as conflicts); `begin(intent, path, other)`, which opens a coordinated access and returns a guard, and for a read returns only when the content is on the device; `start_download`, `evict`; and `keep_version(path, version, save_as)`, which writes a held-back version out as a new file and marks it resolved.
- **Every operation is inside an access.** A read's guard lives in the stream it returns. A listing is a coordinated read of the folder.
- **A stand-in on disk is never an entry.** A file named `.<name>.icloud` is replaced in a listing by the item the service describes under `<name>`; `stat` of a name with nothing under it looks for the stand-in before saying `NotFound`. A stand-in the service does not describe is `Unreachable` and retryable, for the listing and for the `stat`: the planner must never see that file as absent (SPEC §8.2 has the rules; SPEC §7, P1). Where the system keeps a file that is not downloaded under its own name with its metadata intact, there is no stand-in and the device backend's own listing is already right; both forms are handled, and which one current systems use is ⚠ V-24.
- **Changes reach through a stand-in**: delete removes it, rename renames it, write replaces it and removes it; a precondition of "nothing there" sees it.
- **Held-back versions** come out during a listing, best effort, named by a function the caller supplies. `ferry-store` cannot name a conflict copy (the engine does, §4), so `ferry-ffi` hands it `ferry_engine::names::conflict_name`.
- **The declared abilities are the device folder's.** Writes are not atomic there, so the engine uses its temporary name inside the folder and iCloud may start uploading it. Staging outside the folder and moving in under coordination is not built.
- **`ferry_store::testing::cloud::FakeCloud`** is the service for tests, over a real folder: it takes content off the device and leaves the stand-in, brings it back at a coordinated read, can be offline, can decline to describe a stand-in, holds versions back, and logs every access. The store's, the engine's and the boundary's tests all run against it. It is what an app's implementation is written against; nothing here has met iCloud.
- **At the boundary** (§9.3, §9.7) the service is the foreign trait `CloudDrive`, handed over with `Core.set_cloud_drive`. A device location is opened as a `CloudStore` when the service says it covers the location's folder, with a timeout of fifteen minutes in place of thirty seconds, since a download comes before a read's first byte. There is no separate kind of location to add.

This is the pattern for any future store whose files are files but whose rules are the platform's. A store that only the platform can reach at all, such as Photos (ROADMAP §4), would still be a `PlatformStore`.

### 7.3 SMB

The [`smb2`](https://github.com/vdavid/smb2) crate (0.44), behind the `smb` cargo feature of `ferry-store`. Pure Rust, no unsafe code, SMB 2.0.2 to 3.1.1 and nothing older.

**The spike.** libsmbclient is GPL and libsmb2 is LGPL, which complicates App Store builds, so the two pure-Rust clients were tried first. Both were run through the same harness on 2026-12-22 against Samba 4.23 in a container, and cross-compiled:

| | `smb2` 0.44.0 | `smb` 0.13.0 |
|---|---|---|
| Licence, minimum Rust | MIT or Apache-2.0, 1.90 | MIT, 1.93 |
| Crates it brings (its own lock file) | 75 | 293 |
| `cargo deny` with Ferry's rules | Passes | Passes |
| `cargo audit` | Clean | **Fails**: RUSTSEC-2023-0071 (`rsa`, through `sspi`), and an unmaintained crate |
| Builds for `aarch64-apple-ios` and `-ios-sim`; checks for `aarch64-linux-android` | Yes | Yes |
| Signs in at SMB 3.1.1, signed, AES-GCM encrypted | Yes | Yes |
| A wrong password | Reported as a failed sign-in | Reported as "message not signed": cannot be told from a broken server |
| Guest | With no account and as `Guest` | Only as a user named `GUEST` |
| Listing a server's shares | Yes | **Fails against Samba** (the server refuses its RPC bind) |
| After the connection drops | Dials again; in-flight calls fail cleanly | **Stays dead**; a new client must be built |
| Index number and volume serial | Yes | Yes |
| List, stat, ranged read, write, rename, delete, set time, attributes | Yes | Yes |

**Decision: `smb2`.** `smb` fails `make core-audit` by itself, cannot list shares on the most common server, and leaves reconnection and telling a wrong password apart to the caller. It is not kept as a fallback: a second client that cannot pass the audit is not one Ferry could ship. libsmb2 was not needed and is not linked. `smb2` is young and its author says it is largely AI-written; what Ferry relies on is therefore held by tests against a real server rather than by trust.

**What the spike did not do** is run on a phone, against the NAS, or over Tailscale: it had Samba on the loopback address and a cross-compiler. That is what remains of ⚠ V-01, and [`docs/handoff/smb.md`](docs/handoff/smb.md) has the checklist.

As built (`ferry_store::backend::smb`):

- **One share, or all of them** (SPEC §8.11). `SmbStore` is one share or a folder of one. `SmbServer` is every share the account can open, as folders at its top; it routes each path to the `SmbStore` of its share, and `SmbServer::share_store` hands out that store for any folder of any share. The registry keeps one `SmbServer` for each connection to all shares and opens every location on the connection from it: the top as the server, and a folder inside a share (which is what a sync's side always is) as that share's plain `SmbStore`. So the engine never sees a path with a share in it, and a sync on `media/photos` of an all-shares connection runs on exactly the store a connection to `media` would give it.
- **One connection per server, shared by every store on it**, carrying many requests at once. It signs in once; each share is opened (a tree connect) when first used and kept, by a name folded to lower case. A location's listings, reads and writes interleave on it; the concurrency limit of §6.4 decides how many. The volume serial number is asked of the share's top folder, so it is the same whichever folder of the share a location is rooted at.
- **Between two shares `SmbServer` does the work itself**: a copy is a read and an "only if absent" write, a move is that and a delete, files before folders, nothing deleted before everything is copied. When this was made the operations queue took a move inside one location for a rename and had no fallback, so refusing would have been an error for the person (SPEC §27, 2026-12-28); since 2027-01-01 it has one, for a store that answers `Reason::AnotherDisk`. Under the layers of §6.4 that work is done *above* them, by `SmbServer::above_layers`, which the registry puts round the layered store: the timeout layer gives a rename one allowance, and a move between shares is as long as its files, so it has to be made of reads and writes the layers time one by one. Such a move reports no progress while it runs: see [`docs/handoff/core-allshares.md`](docs/handoff/core-allshares.md).
- **`SmbServer` declares what is true of every share**: what an SMB share usually can, less free space, and names case-blind. Its probe signs in and writes nothing. A sync's folder is probed as its own share's store when it is chosen.
- **Signing is always on for an account**; the library refuses a server that will not sign. **Encryption has three settings** (SPEC §8.3): when offered (the default, which tries an encrypted session first and falls back to a signed one only when the server cannot encrypt), required, and only when the server demands it. The session reports which it got, and the probe notes it.
- **A guest session is never mistaken for an account.** Many servers answer a failed sign-in with a guest session. The library refuses that, and Ferry reports `Auth`, so a mistyped user name cannot quietly show the guest's view. A guest who is refused the one share a connection names is also `Auth`, so the app asks for credentials; on a connection to all shares the same refusal is `Permission`, because the sign-in stands and the other shares are in use (SPEC §8.11). Guest sessions are unsigned and unencrypted: the protocol gives them no key.
- **No retries here; the retry layer does that** (§6.4). A call that meets a dead connection fails as `Unreachable` and marks it; a call told its share is gone (`STATUS_NETWORK_NAME_DELETED`) marks only that share, to be opened again. The next call dials again, the home address first and then the away one (SPEC §8.8), starting with whichever answered last time. Callers queued behind a dial that failed are given its answer rather than each waiting out a timeout.
- **Timeouts suit the link.** Connecting allows 10 seconds, and each request 30 without an answer; an address inside a tailnet (100.64.0.0/10, `fd7a:115c:a1e0::/48`, or a `.ts.net` name) gets 20 and 60. The library probes a quiet server and gives a request up to six times its allowance while the probes are answered, so a NAS that is slow under a large write is not cut off; a server that answers nothing is given up at the allowance.
- **Names are refused, not mapped.** The library would write `?` as a private-use character, as macOS does. Ferry never rewrites a name (SPEC §6.5), so a name SMB cannot carry is refused before it reaches the library, with the rule it breaks. A name a Mac did write that way is listed exactly as stored.
- **Stable IDs** are the volume serial and the file's index number, in hexadecimal. A server that reports no index number gives entries with no ID. The probe decides whether the location has them.
- **A write is not atomic** (the engine uses a temporary name, SPEC §6.6). Missing folders are made first; the modified time is set on the open handle before it closes, so no second request can miss; "only if absent" is the server's own exclusive create.
- **A read is ranged requests of 1 MB, four in flight**, so a seek costs one request and memory does not grow with the file. The handle is given back with the last piece rather than when the caller drops the stream.
- **A file deleted while open is only marked.** It goes when its last handle closes, and until then its folder is "not empty". Ferry counts its own closes and waits for them before a change, and deleting a folder waits up to five seconds for files that are only on their way out.
- **A call that is dropped gives its handle back too.** Opening, writing and closing run to their end by themselves when the caller leaves, and the handle is closed and counted like the others: up to two seconds for any handle, up to thirty for one on the very path about to change. So a copy that is cancelled and begun again at once does not meet its own handle as a sharing violation. A copy inside the share that is dropped removes its unfinished destination. **Another program's lock is never waited for here:** it is a `Conflict` that may be retried, and the retry layer and the engine do that (§6.4, SPEC §6.13); no conflict copy is ever made of it.
- **Copy is done by the server**, after the destination has been claimed with an exclusive create, and carries the source's time.
- **Hidden and read-only flags** are read into every entry and set with `SmbStore::set_flags`. A name beginning with a dot is hidden whatever the flag says (SPEC §17.4).
- **`list_shares`** lists a server's disk shares, without the administrative ones, opening none. `SmbServer` lists at its top only the ones that open.
- **Not built:** change notices (SPEC §8.3, later), DFS referrals (off), Kerberos, compression (off) and multichannel.

The tests need a server: `make test-smb` runs them against the Samba containers or, given `FERRY_TEST_SMB_*`, against a NAS. They cover the conformance suite (on a share, through the layers, on a server held to SMB 2.1, and on a read-only share), each failure by kind, guest access, the three encryption settings, stable IDs across rename and reconnection, a connection that is cut or goes quiet, a transfer cut in the middle, and all of a server's shares: what the top lists to an account and to a guest, shares opened once on one connection, a copy and a move between two shares, and the conformance suite on a share's folder taken from the server's connection. The rules of `SmbServer` that need no server run against simulated shares (`backend/smb/server_tests.rs`), in `make core-test`.

Discovery is not this crate's job. Bonjour browsing goes through the platform's own API on each platform (§9.3). On iOS a Rust mDNS library would need a multicast entitlement that Apple grants case by case.

### 7.4 S3

OpenDAL's S3 service (`opendal-core` and `opendal-service-s3` 0.60, not the `opendal` facade), behind the `s3` cargo feature of `ferry-store`. OpenDAL signs requests, reads listings and errors, and runs multipart uploads. Ferry hands it the HTTP client of §7.8 and adds:

- **A tree.** A folder exists while a key lies below it. The checks a file system makes for free are made by asking: a write below a file, a write onto a folder and a listing of a file are refused. A write therefore costs the upload, one listing, one `HEAD` afterwards for the entry, and one `HEAD` per parent folder not checked in the last minute.
- **Rename**, which OpenDAL reports as unsupported on S3: copy, then delete. For a folder every object is copied before any is deleted, and a failed copy undoes the rest, so the source is never left partial.
- **Pre-signed addresses** for system transfers on iOS (§9.4), so no secret leaves the core: `S3Store::presign_get` and `presign_put`, computed locally, valid for at most a week, a `PUT` for at most 5 GiB.
- **The source file's time in user metadata** under rclone's key (SPEC §8.4), through `S3Store::write_with_source_time`, since S3 cannot set an object's own time and the interface's `modified` option is refused by a store that cannot.
- **Errors by meaning** (§5.1), read from the service's error code, with one extra request when a refused `HEAD` did not say why.
- **A probe that tries conditional writes**, which vary by service, and declares them only if both a refusal and an acceptance were seen.

Nothing is read from the device's environment: no `~/.aws`, no instance metadata. Proven against rclone's S3 server only; ROADMAP §2 lists the real services still to be tried.

### 7.5 Google Drive

Written directly against Drive's API. Sync needs file IDs, the change feed, trash and duplicate-name handling, which a path-based layer hides.

- Everything is keyed on Drive's file ID. Paths are resolved through a cached tree.
- Sign-in is the system browser sheet with PKCE and no client secret, using a client ID the user supplies (D-10, ⚠ V-03).
- Phase 1 lists folders in full. Since phase 3 the engine scans a Drive folder from the change feed (SPEC §6.23), which makes a no-change run one request.

**As built.** `ferry_store::backend::drive`, behind the crate's `drive` feature. It speaks Drive v3 over the HTTP client and TLS setup every HTTP backend shares (§7.8), and passes the conformance suite (§7.7) against an in-process fake of Drive's API. What that does and does not prove is at the end of this section.

| Part | What it is |
|---|---|
| `DriveConnection` | One account: the HTTP client, the sign-in, the addresses. Built from an `OAuthConfig` (the user's client ID) and a `TokenStore`. Cheap to clone; every location in the account shares one |
| `DriveStore` | One location: a connection and a root, which is My Drive or a folder ID. `subfolder(path)` makes a store rooted lower down. Implements `Store` |
| `oauth` | The sign-in for an installed app: `OAuthClient::begin` gives the address to open and the PKCE verifier to keep, `AuthorizationRequest::code_from_redirect` checks the redirect belongs to that request, `Authorizer::complete_sign_in` exchanges the code. Refresh, revoke and sign-out are here too |
| `TokenStore` | Three methods, `load`, `save`, `clear`, for the refresh token. The apps implement it over the Keychain and Keystore; the core never writes a token anywhere itself. Access tokens stay in memory |

**Paths.** A path is resolved folder by folder with a search by parent and name. Folder IDs are remembered for five minutes by default (`DriveConfig::with_folder_cache`); the last step, the item itself, is always asked of Drive, so a stat never answers from memory. Every listing and walk fills the memory, and the change feed corrects it. A folder renamed by another app inside the five minutes can make the old path answer for that long; a rename or delete through Ferry clears it at once.

**Duplicate names.** Drive lets two items in one folder share a name, and a path can mean only one of them. The choice is the same every time and is made in one function: a folder before a file, before a shortcut, before a Google document; of folders the **oldest created**; of files the newest modified. Folders go by creation and not by modification because a folder's modified time moves whenever something inside it changes, so "newest" would send one path to a different tree from one run to the next. `list` and `walk` return the chosen item for each name; `DriveStore::list_items` returns every item with the others marked, which is what Browse shows and what sync reports (SPEC §8.5). Drive's search by name ignores case, so results are filtered to the exact name here.

**What a path cannot say.** A name containing `/`, or that is `.` or `..`, has no path. Such an item is left out of `list` and `walk` and appears in `list_items`. It still counts when asking whether a folder is empty, so a folder holding only such items is never trashed as empty.

**Listing.** `files.list` with `q` by parent, `fields` cut to what is read, and up to 1,000 items a page. A folder is read to its last page before its first entry is handed out, since which item a name means is not known until then. A page that is empty but carries a next-page token is not the end; every loop follows the token. `walk` goes level by level and asks for up to 50 folders' children in one request (`'a' in parents or 'b' in parents …`); when such a request returns nothing for several folders it asks each folder singly, in case a server does not honour the form.

**Writing.** Up to 5 MB goes in one `multipart/related` request. Anything larger, or of unknown length, opens a resumable session and is sent in pieces of 8 MiB (a multiple of the 256 KiB Drive requires). The bytes are streamed from the source while the request is being sent, so the timeout layer sees progress (§6.4). When a piece fails, the store asks the session how much arrived (`Content-Range: bytes */total`) and carries on from there, keeping only the unconfirmed tail of the body in memory, so even a body that can be read only once survives a dropped connection. After three attempts without progress the write fails as `Unreachable`. A session Drive no longer knows (404 or 410) is a retryable failure, and the retry layer starts the write again when the body can be produced again. The last bytes are held back until the source has ended, so a body shorter or longer than announced never becomes a file (`SizeMismatch`). Drive's MD5 is compared with the MD5 of what was sent. A write to an existing path updates that file by ID and keeps its ID. A new file's MIME type is guessed from its extension so Drive's own apps can preview it. `WriteIfAbsent` and `WriteIfVersion` are not declared: Drive v3 has no conditional request, and a check before the write would be a promise the store cannot keep.

**The rest.** A rename, a move, or both, is one `files.update` (`name`, `addParents`, `removeParents`) and keeps the file ID. `copy` is `files.copy` with the source's modified time sent in the same request, since a copy is otherwise stamped with the time it was made. `delete` sets `trashed`; `files.delete` is not called anywhere in the backend, and the fake counts permanent deletions so every test can assert there were none. The version tag is `headRevisionId`, which changes only with content, and falls back to `version`. The hash is `md5Checksum`. `usage` is `about.storageQuota`, whose `usage` counts Mail and Photos too, since that is what decides whether an upload fits.

**Errors** follow §5.1. A 429, or a 403 whose reason is a rate limit, is `Quota` and retryable, carrying `Retry-After` when Drive sends one; a full Drive or a daily limit is `Quota` and not retryable. A 401 makes the connection fetch a new access token and send the request once more; a refresh token Google refuses is `Auth`, which the app answers by asking for sign-in again. Not reaching Google, or its sign-in service, is `Unreachable` and never `Auth`. 5xx is `Unreachable`. No error text carries a token, a session address or a request address.

**The change feed** is implemented behind `changes(cursor)` and declared. A cursor is Drive's page token. Each changed item is placed by walking its parents up to the location's root, so changes elsewhere in the account are dropped, and each touched path is then resolved again, so the answer is always what the path means now: an entry, or removed. Two limits: an item that is gone, or moved out of the location, and that this store never saw is reported as `Gone` with its ID alone, because that is all Drive then says, and the engine finds it in the listing it kept; and a folder renamed elsewhere is reported as the folder's two paths, not as every path below it. A token Drive refuses comes back as `reset`, which tells the engine to scan in full.

**System uploads on iOS (§9.4).** `DriveStore::open_upload` creates a resumable session for a path and returns its address, which the app hands to a background `URLSession`; the address is the permission, and needs no token. `upload_status` asks afterwards whether the file arrived.

**Sign-in details.** The scope is `https://www.googleapis.com/auth/drive`. The redirect on iOS is the client ID reversed, `com.googleusercontent.apps.<id>:/oauth2redirect`, with one slash. `Redirect::Loopback` is the form for a Desktop-type client, which is the only type Google lets redirect to `127.0.0.1`: `make drive-login` uses it, and it is the fallback of SPEC §8.5. A client secret is sent only when one was configured. The scopes granted are read from the answer, because Google's consent page lets the user untick Drive; a sign-in without Drive is refused and nothing is stored.

**What is proven, and what is not.** The tests (`make drive-test`) run the backend against a fake Drive written from Google's documentation, and against scripted answers in the documented shapes. They prove the client against this project's reading of the API. Nothing here has yet met Google: `make test-drive` is written and has never been run with an account, and no sign-in has been completed on a phone. ⚠ V-03

### 7.6 WebDAV

A client of Ferry's own on `reqwest` and `quick-xml`, behind the `webdav` cargo feature, and not OpenDAL's WebDAV service. What makes WebDAV usable for sync is what a general client leaves out: Digest sign-in, setting a modified time (`X-OC-Mtime`, `PROPPATCH`), `MOVE` and `COPY` that refuse to overwrite, raw properties, and trying things to see what one server does. The protocol is small enough that owning the client costs less than working around one.

Abilities vary by server, so `probe()` matters most here. Declared before a probe: what the protocol gives every server (listing with times and ETags, ranged reads, move, copy, empty folders) and what Ferry's own temporary-name upload gives (a write that appears only when complete, and "only if nothing is there"). Found by the probe: whether a modified time can be set, whether space is reported, whether names differ by case or Unicode form.

Requests that carry a WebDAV verb never follow a redirect. Proven against rclone's WebDAV server only, which offers Basic and not Digest; Digest is tested against the examples in RFC 7616 and RFC 2617 and against a server in the test suite that checks the response. ROADMAP §2 lists the real servers still to be tried.

### 7.7 The simulated store

An in-memory backend that exists for tests and is the first backend built. Its abilities can be switched one by one (no modified times, no rename, case-blind names, no empty folders), and it can fail on command: mid-write, or after any number of operations. The property tests of the planner and every layer in §6.4 run against it. A real backend is correct when it passes the same conformance suite the simulated store defines.

As built (`ferry_store::backend::sim`, `ferry_store::testing::conformance`):

- **Every ability switches on its own**, all eighteen of §6.3, and the store then behaves that way: without atomic writes a half-written file is there to see; without one-step rename both names exist for a moment; without empty folders a folder goes with its last file.
- **Faults** strike before a call, part-way through it (after so many bytes of a write or read, so many entries of a listing, between the two halves of a rename), or after it has taken full effect, which is the lost answer that makes retrying interesting. A fault can be limited to operations and paths, let any number of calls through first, act a set number of times, and be an error or a delay.
- **It is deterministic.** Time is a counter that moves at each change, by more than the 2-second tolerance unless a test asks otherwise. Identities and versions are counters. The same calls give the same store, byte for byte.
- **It is cheap.** The tree is persistent: a fork or a snapshot is one pointer, and a change copies only the folders on the way to it. This is what lets thousands of generated scenarios each start from a copy.
- **It keeps a log** of every call for tests to assert on, counts calls in flight, has a change feed with pages and expiry (every edit is in it, a change of time or of a flag included), requests for the system to carry out when told to (`set_direct`), a capacity that fills, and setters that stand for another device changing the store behind Ferry's back.

**The conformance suite** is one call, `conformance::run(&store).await.assert_passed()`. It works in its own scratch folder through the interface alone, reads the store's declared abilities, and holds the store to them in both directions, along with the error kinds of §5.1 and every rule in §6.1. The simulated store passes it with every ability switched off alone, on alone, in the shape of each real store in §6.3, and under random sets of abilities; the suite is itself tested against stores that lie. The device-folder backend passes it, and a property test drives the simulated store and a real folder with the same random calls and requires the same answers, errors and resulting tree from both. That test is what makes an engine test on the simulated store say something about a phone's own storage.

### 7.8 Certificates

Connections to public services are checked against a root list compiled into the app. A home server with its own certificate is trusted by showing its fingerprint on first connection and pinning it once the user accepts.

`ferry_store::backend::net` is the one place this is set up, for every backend that speaks HTTP: a `reqwest` client on rustls (no OpenSSL), with `webpki-roots` compiled in, any authorities the user added (`TlsOptions::with_extra_root_pem`), or one pinned certificate by SHA-256 fingerprint (`with_pinned`), which is then the only certificate accepted, whatever its name or dates. `fetch_certificate(url)` completes a handshake without trusting anyone, to show the fingerprint before the user decides. A certificate that is not trusted is a permission error and is not retried; every other failure to reach a server is `Unreachable`.

The cryptography provider is aws-lc-rs, which is what `reqwest`'s `rustls` feature selects. It builds C with the platform compiler; that it cross-compiles for iOS and Android inside `make ios-core` and `make android-core` has not been tried with these backends switched on.

### 7.9 Git over HTTPS, and GitHub

`ferry-git` is libgit2 (`git2` 0.22, vendored) built **without TLS and without SSH**, so no OpenSSL and no second list of root certificates. libgit2 lets a program carry its smart HTTP itself. `transport.rs` does, over the client of §7.8, so certificates, pinning and proxies behave as for every other server.

- **The transport** sends the two requests of git's smart protocol. A body up to 1 MB is sent whole; a larger push is streamed in pieces. libgit2 blocks, so each request runs on the core's runtime while the blocking thread waits, and cancelling or a minute without a byte ends it.
- **What the platform must link.** libgit2 uses the system's zlib, and on Apple systems its iconv, which mends how a Mac spells accented names. A static library cannot say so, so the generated Swift package names both. On Android zlib is the NDK's own and iconv is not used.
- **Its own `strcasecmp` on x86_64 Android, and nowhere else.** libgit2 sorts names by a rule of its own and compares some of them with the C library's `strcasecmp`. Android's for x86_64 takes bytes as signed, so letters beyond ASCII come before all others. On a disk that does not mind case, a folder whose names all begin with such a letter then showed an unchanged file as deleted and new. `build.rs` compiles `android/strcasecmp.c`, which compares as POSIX says, for that target only; for all others it does nothing. The two functions are hidden, so they serve what is linked into Ferry's library and nobody else. The linker does not say which one it took: `make test-git-names` runs the case in an x86_64 container, and `make test-git-names SO=<libferry_ffi.so>` looks at a built library. It can go when libgit2 compares by one rule everywhere, or when Android's function does as POSIX says.
- **Credentials** are added to requests for the server they belong to and are never given to libgit2. A redirect to another host is an error. An `insteadOf` in a repository's settings cannot send a token elsewhere, because the address is Ferry's and not the file's.
- **Placing files** is Ferry's own (`place.rs`), not libgit2's checkout: look, prepare the new files in `.git/ferry/ready`, write down where it is going, then rename each file into place. A run that was cut off is finished by the next one. If a file holds neither the old version nor the new one by then, somebody has edited it, and the move is undone instead: the edit has to be judged against the commit it was made on. The new file and the old one change places in one step (`renameatx_np`, `renameat2`), and what came out is compared with what was looked at; if another program has saved it meanwhile, they change back. A file system without that step (exFAT, Android's shared storage) has the old file leave first and the new one go only to where nothing is. Either way the old file waits in `.git/ferry/moved-out` until the index is written, and is looked at once more before the branch moves and it is deleted. What a cut-off run left there is deleted only if a commit or the index has it; anything else is somebody's edit and is given back. Ferry 0.9.0 can end a move and leave files there without the note: what only another branch has is then deleted, also when this branch has a file of that name and it is gone, because somebody deleted it. A discard has no note either, but keeps each file under `refs/ferry/discarded` first: if whoever held the repository last was cut off, a file of the newest discard is put back.
- **One holder at a time:** a lock on `.git/ferry/lock`, beside git's own `index.lock`, which other programs hold. Lock files a cut-off run left are removed by the next change, never by a look (SPEC §11.2). Git's lock files do not say who made them, so `.git/ferry/writing-index` is there while Ferry writes the index, and an `index.lock` from that moment is Ferry's. In the same way `writing-shallow` is there from the moment a fetch has received everything until libgit2 has written `.git/shallow`, renewed once a second, and a `shallow.lock` made within ten seconds of it is Ferry's. libgit2 2.0 also writes the index after a plain status or diff, to remember what the files look like, unless `update_index(false)` is given: a lock without a mark, which a cut left about once in 2,000 rounds of a test. Every look gives it. The price is that files which a sync wrote again, with the same contents, are read at every look: for 5,000 files of 60 KB each look took 0.7 s and read 300 MB, where one that need not read them takes 0.02 s (a Mac's SSD, files in memory, half of what `ferry repo status` takes, which looks twice). So after a look of more than 0.03 s, if much more than last time is not as the index remembers it (a hundred small files, or 6 MB), the core lets the index learn what they look like, once and in the background (`Repo::remember_files`). It reads the files without holding the repository, takes hold only to put the copy in place, and gives up if anybody else is at work there. Staging, unstaging, discarding and committing do the same before and after their work, by the same measure, and a look that finished a cut-off switch always does. Every change of the index is written to a copy in `.git/ferry`, which takes the index's place under `index.lock` in one step, and only if the index is still the one the copy was made of: another git may have staged something while Ferry read files. Then it is done again from the new index, five times at most, and after that the repository is busy (`Repo::change_index`). A refresh of what the files look like is dropped instead. Its index gets the time at which the copy was written, read from the copy: Android gives files the time of a coarser clock, some milliseconds behind the system's, and a file saved in between would pass for an older one. `.git/ferry` itself must be a folder: a link there is refused.
- **On the disk before it counts.** libgit2's option to flush objects and references is on, and prepared files are flushed before the note is written. `git2` has no call for the option, so `setup.rs` calls `libgit2-sys` in the crate's one unsafe block. A commit of 1,000 files took 1.4 s with it and between 0.7 and 2.2 s without, on a busy Mac. A clone's own files are not flushed.
- **Names that only look like `.git`.** An Apple disk takes `.g`, an invisible character and `it` for `.git`. libgit2 refuses such a name by itself only on Apple's systems; on Android and Linux Ferry sets `core.protectHFS` in the repository, before a clone writes its first file and whenever one is opened to change it, so a sync cannot carry the folder to a Mac.
- **Discarded files** are commits under `refs/ferry/discarded/<time>`, which nothing pushes.
- **No refspec forces a push.** The only `+` is on the refspec that records what the server has.
- **GitHub is asked with plain REST over the same client, not with `octocrab`.** Ferry uses thirteen addresses. `octocrab` would bring a second HTTP stack with its own certificates and retries, for types that are mostly unused. The cost is that the answers are read by structures of our own, tested against a stand-in written from GitHub's published descriptions.

### 7.10 A computer over SSH

`ferry_store::backend::ssh`, behind the feature `ssh`, on `russh` 0.67 (SSH) and `russh-sftp` 4 (SFTP version 3), both Apache-2.0. What it does is SPEC §8.12.

| Part | How |
|---|---|
| `SshServer` | One computer: one connection, signed in to once, behind every `SshStore` (a location) and every terminal. `ferry-ffi` keeps one for each connection, as it does for SMB, and does not depend on `russh` itself |
| Order of connecting | TCP; the key exchange, in which the library checks that the computer holds its key; our comparison with the accepted key; only then `none`, which asks what the computer takes; then the one try |
| Coming back | As SMB (§7.3): the call that notices fails as `Unreachable`, the next one connects, and only the retry layer repeats. Silence ends the whole connection; a file channel that ends alone is opened again alone. Callers waiting for the same attempt share its answer |
| The raw SFTP session | And not the library's file objects: it lets many requests be under way and shows the server's own answer. Its queue has no limit, so the store bounds what it puts there: up to 4 MiB of one file, less when answers take longer than three seconds, because a request waiting behind others would look unanswered |
| Three ways to the files | `ways.rs`: an enum `Files` over `Sftp` (`files.rs`, for the offered server and for the program started over `exec`) and `Shell` (`shell/`). What the store does is written once against it; only the single steps differ. The way is told by `SshServer::files_way`. `SshConfig::with_files_way` gives the known one, and `on_files_way` is called with a new one before anything is done over it: `ferry-ffi` (`ssh/files.rs`) writes it into the connection's settings in one transaction that reads them first, so that two processes cannot keep two places. Accepting another is a redirect of the connection (SPEC §6.19) |
| The commands | Up to four `/bin/sh` wait on channels of their own and answer one question after another, so that a small request costs a round trip and no sign-in shell. Large reads and walks take a further one, content goes to an `scp -t` or `cat` on its own channel, and an `scp` is kept for the next file of the same folder. A computer that refuses a channel gets the waiting ones back, for a terminal too |
| Listing by commands | One `find`, which hands the names to `stat` or `ls` in batches; each batch counts itself. `ls` is trusted to name a file only for plain ASCII names that occur once; the others are looked at one by one. `walk` is one `find` over the whole tree, where SFTP lists folder by folder |
| What takes long by command | A checksum or a copy prints nothing, so the shell sends a sign of life every five seconds beside the answer, which counts as movement (`still_moving`, now also heard after the last chunk of a write). It is believed for ten minutes and a second for each MiB |
| Another disk | SFTP says only "Failure". `statvfs` of the two folders tells whether their disks differ; where the computer cannot say, it is taken for that, because the way around is safe either way. The store answers `Reason::AnotherDisk` and moves nothing: a call as long as a file is large belongs above the layers. The queue (`ferry-ops`) and the engine (`move_file`, also for putting back from trash) then copy and delete. A device folder and SMB answer the same |
| A long copy | `copy-data` is asked for in pieces of 8 MiB and put on the disk every 64 MiB, and after each piece the store says that it still moves (`layer::still_moving`), which begins the time limit of §6.4 anew. Otherwise a large file on a slow disk would be cut off after 30 s, however well it went |
| What the server lacks | Is known once the channel for files is open, from the extensions it names, and `abilities()` is corrected then |
| Breaking a broken line apart from a refusal | The library answers "refused" in both cases. The connection being closed by then, and whether the computer sent a goodbye, tell them apart |
| Commands through the sign-in shell | Built in `quote.rs` and nowhere else: `exec /bin/sh -c '…'`, with every byte of a path that is not plain written as an octal number for `printf`. The command `mosh-server` is to run is itself written so, inside the first. What goes to a `/bin/sh` over its input needs no such care: a path is one word between single quotes (`quote::word`) |
| Terminal | `SshServer::terminal` gives two halves, output and input. `ferry-ffi` joins them to a `TerminalSession` through a seam that knows nothing of SSH, so that mosh and tmux are other carriers. `ssh/carry.rs` tries them in order |
| mosh | `SshServer::start_mosh` runs `mosh-server` with one command and reads the port and the key from what it prints, which is never shown, not even by Debug. `ferry-ffi` (`ssh/mosh.rs`) gives both to `ferry-mosh` at once, and Nothing is taken from the session's input before mosh answered, so the change to another way loses nothing; nor before the probe of widths says that it is done (`Client::probed`, five seconds at most), because it reads the same terminal. The SSH connection is not needed after the start |
| tmux | `tmux.rs` in `ferry-store` builds each command through `quote.rs` and reads the answers; it holds no state. `ssh/tmux.rs` in `ferry-ffi` chooses the session, carries the terminal and comes back. A session is known by its number and the moment it was made, never by its name. A mark in the output (`ESC _ferry-tmux … ESC \\`) says which process and terminal tmux is about to draw in; it is taken out of what is shown. Choosing and claiming a session is one step under one lock, so two terminals opened at once get two. Ferry's own terminals are noted in `meta` (`terminal.tmux`) on this device and not exported |
| A line that is dead | TCP notices late. 700 ms after something was typed, and whenever the app comes to the front or the network changes, `is_heard` asks the computer for an answer; that also proves that what was typed arrived |

---

## 8. Data model

The core keeps one SQLite database, `ferry.db`, in write-ahead mode, in the app's private Application Support folder. `ferry-db` owns it: the schema, the migrations and a typed query for everything the other crates need. SQLite is compiled into the core (3.55 at schema 1), so both platforms run the same version.

- **Only the app opens it.** Extensions never do, because iOS ends an app that is suspended while holding a lock on a file in a shared container. The share extension and widgets exchange small files with the app through the app group container instead (SPEC §19.1).
- **Migrations** are numbered and forward-only, run when the database is opened, each in one transaction. Before each one the file is copied aside as `ferry.db.before-v<N>`, a whole consistent database holding the schema from before migration N; the newest two copies are kept, and never fewer than one opening made: a database three schemas behind keeps all three. A failed migration changes nothing. A new, empty file is not copied.
- **Secrets are never stored in the database.** A `secret_ref` column holds the name of a Keychain or Keystore item. A test reads the schema and fails if a text column's name suggests anything else.
- **The schema number is its own integer** and is not the app version (SPEC §24.3). It is SQLite's `user_version`, in the file header, so it can be read before anything is known about the tables and is written in the same transaction as the migration it records. A file with a higher number than the build understands is refused untouched.
- **The file says whose it is.** The header's `application_id` is `0x46525259` (`FRRY`). A SQLite file without it that is not empty is refused, so Ferry never migrates another program's database.
- **`ferry-db` has no clock.** Every call that records a time takes it as an argument, in Unix milliseconds, so the engine can be tested on a simulated clock.

**Conventions.** Times are Unix milliseconds, UTC. Paths are relative to their location's root, `/`-separated, with no leading or trailing slash; the root is the empty string. The database compares paths as bytes, so the engine settles the Unicode form and letter case of a snapshot key (SPEC §6.5). Enumerations are short lower-case text with no `CHECK` constraint, so a new value never needs a table rebuild; the Rust types refuse a value they do not know. Every table is `STRICT`.

| Table | One row per | Main columns |
|---|---|---|
| `meta` | Key | Device ID (random, made with the database), creation time; `place.<location>`: how often a location came to lead elsewhere (SPEC §6.19), read as `Location::place_number`; absent is 0 |
| `account` | Signed-in account | Kind (Google, GitHub), display name, login, `secret_ref`, scopes, state |
| `connection` | Server or bucket | Kind, name, settings as JSON, `secret_ref`, account, home address, away address, last success, state and its error code |
| `location` | Root folder | Kind (device, iCloud, remote, vault), name, connection, root path, platform bookmark, vault it is the inside of, probed abilities as JSON, the stable ID of its top folder as last read, and from schema 2: hidden, the location it is a folder of and the path there (SPEC §6.21) |
| `vault` | Vault | Location of the encrypted files, name, lock-after time, keep-password and unattended switches, `secret_ref` if the password is kept |
| `sync` | Sync | Name, hub location, mode, conflict rule, triggers as JSON, conditions as JSON, filter text, `.git` opt-in, size and age limits, guard percentage, trash days, trash switch, enabled, review-first-run switch (schema 6), needs-preview flag, position |
| `sync_pair` | Hub and one target | Sync, target location, position, enabled, when the snapshot was established, the stable IDs of the two top folders it was taken against, last run, last result and its detail, last success |
| `snapshot_entry` | File or folder in a pair | Pair, path, kind, then for each side: size, modified, version, store ID; an optional hash and its algorithm; time synced |
| `run` | Sync run | Sync, trigger, start, end, result, detail, error code, counts of files each way, trashed, renamed, conflicts, skipped and failed, bytes each way, whether its items were pruned |
| `run_pair` | Pair in a run (schema 2) | Run, pair, position, the pair's own result and detail, the guards that stopped it and the numbers of its plan as JSON, counts of items done, failed and skipped, conflicts, open conflicts, issues |
| `run_item` | Planned action in a run | Run, pair, position in the plan, path, a rename's old path, action, side written to, state, bytes planned and done, attempts, error code, detail, temporary name, start and finish |
| `sync_issue` | File a sync cannot handle (SPEC §6.5) | Pair, path, reason code, side, detail, first and last seen, last run |
| `conflict` | Unresolved or resolved conflict | Pair, path, kind, both sides' details, path of the kept copy, state, resolution, run, times raised, updated and resolved |
| `trash_entry` | File moved to a sync's trash | Pair, side, original path, trash path, kind, size, run, time trashed, expiry |
| `exclusion` | Item left out of a sync by hand | Sync, pair or all pairs, hub path, kind, stable ID, whether copies were kept |
| `skipped_folder` | Folder skipped by a `.syncignore` in it (SPEC §6.14), as the last run found it (schema 8) | Pair, side whose file it is, path, whether the folder is gone from that side, since when |
| `transfer` | Manual copy, move, delete or archive job | Kind, source location and paths, destination location and path, state, clash answer, bytes and files done and total, error code and path, times |
| `repo` | Git working copy | Location, remote address, account, `secret_ref`, branch, auto-sync policy and schedule, author and message overrides, state, last sync and result |
| `share` | Web share | Location, path, file or folder, name in the address, kind, access, `secret_ref`, upload, WebDAV, hidden files, home flag, enabled, expiry |
| `server_log` | Request served | Time, remote address, share and its name, method, path, status, bytes. Capped at 1,000 rows |
| `favourite` | Pinned folder or file | Location, path, kind, name, position |
| `recent` | Opened folder or file | Location, path, kind, time. Capped by a setting |
| `reading_place` | Where a document was left (schema 10; SPEC §22.10) | Location, path, layout, page from 0, right to left, trimmed margins, time; since schema 11 the number of pages, whether it is shown as text, whether Continue Reading lists it, and the pace (milliseconds and pages). The 1000 used last |
| `reading_bookmark` | Bookmarked page (schema 10) | Location, path, page, time. Never by age |
| `folder_view` | Folder with remembered view settings | Location, path, view, sort key and direction, folders first, icon size, hidden-files switch |
| `listing_cache` | Folder last listed | Location, path, time listed, time last used, entry count, entries. Lets Browse open instantly and work offline |
| `thumb` | Cached thumbnail | Location, path, version, size class, file name, bytes, last use |
| `change_cursor` | Location with a change feed | Cursor, time |
| `scan_entry`, `scan_state` | The last listing of a location with a change feed (schema 4; SPEC §6.23) | Location, path, store ID, the entry as JSON; and per location the feed's mark, when the last walk was made, and how many feed scans since. Both change in one transaction |
| `system_transfer` | File handed to the system (schema 5; §9.4) | Sync, pair, snapshot key, source and destination path, side written to, size, the source's time and version as planned, state (prepared, handed, done, failed, withdrawn), error code, bytes reported, good-until, times. At most one live row for a pair and key. No address and no header. Ended rows go with run history |
| `notice` | Something to tell the user once (schema 3; SPEC §21.4) | Kind, subject, sync, run, connection, vault, reason code, count, time raised, time taken. Kind and subject are unique together, which is what makes a notice happen once |
| `setting` | Setting the user changed | Key, value as JSON, time |

**What the columns mean, where it had to be decided.**

- **First run.** A pair's `snapshot_since` is empty until the engine declares the snapshot trustworthy at the end of a first run. Empty means the next run is a first run (SPEC §6.10), however many rows an interrupted first run has written. An empty snapshot is a different thing: two empty folders that have been synced have a snapshot with no rows.
- **Identity** (SPEC §6.19). Nothing is written to a folder. `prepare::read_top_id` asks the store for the entry of its top folder and takes its stable ID, where the store's abilities (as the probe left them) say it keeps IDs. Each pair records the two IDs its snapshot was taken against (`sync_pair.hub_marker`, `target_marker`; the column names are older than the rule); `location.marker` holds the last one read, for display. Before a run the engine compares what it reads with the pair's record; a difference sets that pair's snapshot aside and leaves other pairs to judge their own. `establish` records an ID only if a second read at the end of the first run gives the same one. A device folder's top ID is made for the purpose (`device::top_id`: file number and time of making, APFS only) and is not the ID its entries carry. Schema 7 cleared what earlier schemas had recorded.
- **A snapshot row has one hash.** At the moment of syncing the content is the same on both sides.
- **A run is open while its end time is empty.** Its counts are computed from its items in the transaction that ends it, so a history line stays true after its items are pruned. A run that ends as stopped by a guard, or as waiting, keeps its items as planned, and is opened again to apply them. At start-up every run still open is ended as failed with the code `interrupted`.
- **A run item's action and side** are the vocabulary of SPEC §6.2: copy, trash, delete, rename, create folder, remove folder, record, forget, conflict, skip; the side is the one written to. States are planned, running, done, failed, skipped. The temporary name is kept from the start of a transfer until the item is done or the file is known to be gone.
- **One open conflict per path per pair.** A run that meets the conflict again updates the same row.
- **An excluded path is never in the snapshot.** Adding an exclusion removes its rows, and for a folder everything below it, in the same transaction.
- **`skipped_folder` is a record, not the rule.** The rule is the `.syncignore` in the folder, read at every run; the rows serve lists and marks without a request, and remember a skipped folder that is gone from the side that skipped it. A run rewrites its pair's rows, and drops the snapshot rows of what is skipped, in one transaction.
- **`needs_preview`** on a sync is set when it is reset, or when its mode, hub or targets change after it has run, that is, while one of its pairs has a trusted snapshot (SPEC §6.18, and SPEC §6.20 rule 26), and cleared by the engine when a previewed plan is approved. A new sync is not flagged: whether its first run asks is the planner's to decide from the plan (SPEC §6.10). Migration 6 lowers the flag on a sync made before that rule and never run to its end.
- **Changing a folder discards a snapshot** (SPEC §6.18) inside the transaction that changes it: a new hub discards every pair's, a new target that pair's.
- **Deleting.** A definition that others are built on cannot be deleted from under them: an account with connections, a connection with locations, a location a sync or vault uses. Deleting a sync or a pair removes its snapshot, runs, conflicts, trash records, exclusions and issues with it and touches no file. Deleting a location takes its favourites, recents, views, cached listings, thumbnail records, shares, transfers and repository record. Records that named a run which has since been pruned keep their rows and lose the link.
- **A side that is a folder inside a location is a location** (SPEC §6.21), since schema 2. A sync joins locations, a pair's snapshot is keyed by paths below its two roots, and the identity, the trash and the overlap check all hang on a root; a side that was "a location and a path" would put a prefix into every one of them. So the folder gets a row of its own whose root is the folder: a device location with the joined path, a remote one on the same connection, or a vault location on the same vault whose root is the path inside it. The row is `hidden`, names its parent and the path there, and takes the parent's probed abilities. Deleting the parent deletes its hidden rows with it, and is refused while a sync uses one. What this costs: the apps must leave hidden rows out of every list of places and show such a side as its parent and path, and a call that lists "the locations" returns both kinds. The cleaner model is a `root` column on `sync.hub` and on `sync_pair` beside the location, with the engine opening `Subtree` of the location's store (§6.4), and no hidden rows at all; it is a rebuild of two tables and a change to every query that reads a side, and was left for a schema change that has another reason to rebuild them.
- **`run_pair` is a run's result target by target** (SPEC §6.11), written when the pair's pass ends and replaced if the run's extra pass visits the pair again. `run` keeps the one result for the whole run and `sync_pair` each target's latest; this is what lets a history line of last week say which target waited. It goes with its run.
- **JSON columns belong to the crate that reads them.** Connection settings and probed abilities are the storage layer's; triggers and conditions are the engine's. The database stores them whole.
- **A device folder from a backup waits** (schema 12; SPEC §13). `location.waits_for` holds where it was and is empty for every other location; `location.origin` holds what it is recognized by when the same backup, or a later one, is read again: a hash of the installation's ID and the number it had there. The root is `/dev/null/not-picked/<id>`, which cannot exist, so code that forgets to ask finds nothing and not the top of the disk. `redirect_location` clears `waits_for` in the transaction that gives it a folder.
- **Settings store only what the user changed.** Each key is declared once in `ferry-db` with its type and default (SPEC §18). The device name is a setting, not a `meta` row, because settings travel in an export.

**Retention.** `Db::prune` applies all of it, at start-up and after each run.

| Kept | For |
|---|---|
| Run items | The last 50 ended runs of each sync |
| Run history lines | The last 1,000 runs of each sync |
| Resolved conflicts | 30 days |
| The listing cache | 30 days since last use |
| The request log | 1,000 rows, enforced as each row is written |
| Recents | The numbers in Settings, enforced as each is recorded |
| Finished transfers | 7 days |
| Thumbnails | Least recently used go first when the cache passes its size limit |

Open runs, open conflicts, snapshot rows and trash records are never pruned. The thumbnail files and the listing cache can be deleted at any time without loss.

**The one transaction that matters.** The snapshot row for a path is written in the same transaction that marks its `run_item` done (SPEC §6.6). That single rule is what makes interruption safe (P4): after a crash, every completed action is in the snapshot and every incomplete one is not, so the next run simply plans again. The interface makes the rule hard to break: the only call that marks an item done, `Db::complete_item`, takes the item's outcome, which carries the snapshot change along with any trash records and conflict, and applies it to the item's own pair. A test kills a process inside the transaction and finds neither half.

**Sharing it between threads.** The handle is cloned freely. Inside are one writing connection behind a mutex, so writers queue instead of failing as busy, and a small pool of read-only connections that never wait for the writer. Calls are plain blocking functions. From asynchronous code a call that touches a row or a page is made directly; one proportional to a whole snapshot goes through the runtime's blocking pool.

**Durability.** Connections use `synchronous = NORMAL`. A committed transaction survives the app being killed at any instant. Losing power can drop the last few commits, each one whole, and the next run then looks at those files again and finds the sides equal.

**Measured** on 2026-12-22, on a Mac with an M4 Pro and its internal disk, release build, two pairs of 100,000 files in one database (`cargo test -p ferry-db --release --test bench -- --nocapture`): loading a pair's snapshot 36 ms; recording 100,000 rows in one transaction 146 ms; journalling a 100,000-action plan 130 ms; completing an item, with its snapshot row, 20 microseconds each, so two seconds for a run that changes every file; deleting the sync 125 ms; the file 48 MB. **No phone has run this yet**; these numbers say the database is not where a 100,000-file sync spends its time, and nothing about a phone's disk.

How a folder is known again, which protects a snapshot from being applied to the wrong folder, is specified in SPEC §6.19.

---

## 9. The boundary between core and apps

`ferry-ffi` is the only thing the apps link. UniFFI generates its Swift and Kotlin forms. The app and the core are always built from the same commit, so the boundary carries no version negotiation.

### 9.1 Rules

- Every call that can wait is asynchronous: `async` in Swift, `suspend` in Kotlin. The few that only read or set something in memory are plain functions: subscribing, cancelling, reporting the environment.
- Records are plain values. Nothing on the app side holds a pointer into core state except opaque handles.
- **File content does not cross the boundary.** The core reads and writes files by path; the app passes paths. The exception is small reads under 1 MB, for the editor and previews.
- Long lists are paged.
- Errors arrive as the typed error of §5.1.
- Secrets cross only at the moment of use and are never returned to the app once stored, apart from share passwords.

### 9.2 What the apps call

| Group | Calls |
|---|---|
| Lifecycle | Start with the app's folders, stop, report the environment, report app lock and unlock, subscribe to events |
| Connections | Create, edit, delete, test, list shares on a server, start and finish a sign-in |
| Locations | Create, delete, probe, usage |
| Browse | List, merged list for a sync target, stat, search, read to a file, thumbnail, recents, favourites, folder view settings |
| Operations | Copy, move, rename, delete, new folder, new file, compress, extract, verify; list, pause, resume and cancel jobs |
| Syncs | Create, edit, delete, reset; plan, run, approve, cancel; history, issues, conflicts and their resolution; trash list, restore and empty; exclusions add and remove |
| Background | What is due, run what is due until a deadline, each sync's standing, take the notices to show, hand transfers to the system, take results back |
| Vaults | Add, create, unlock, lock, status |
| Git | Clone, status, stage, commit, branches, log, diff, sync |
| GitHub | Device sign-in, repositories, pull requests: list, read, create |
| Server | Start, stop, status; shares create, edit, delete; certificate details and export; loopback address for a file |
| Settings | Get, set |
| Backups | Write the configuration to a file, look into one, restore from it, pick its folders, clone its repositories; whether a copy is due |
| Diagnostics | The log's size, export and clear it, database statistics, run a self-test |

**Backups** are `ferry-backup` for the file (its form, its limits, its encryption) and `ferry-ffi`'s `backup/` for everything that knows Ferry: `gather.rs` fills a file in, `look.rs` says how each item stands to what is here, `restore.rs` adds what was chosen, `keep.rs` has what copies made by themselves need. Three decisions:

- **The secret store and the database have no common transaction.** So a restore reserves the rows' numbers (`Db::reserve_ids`), notes in `meta` the names its secrets will have, stores the secrets, and then adds every row in one transaction, `Db::restore_setup`, which also clears the note. A failure removes what was stored; a note older than ten minutes is what a crash left, and the next start removes it.
- **The look is taken again when the restore begins**, under a lock. What the person saw may be out of date, and nothing that came in between is doubled.
- **A repository is not a row until it is cloned.** One from a backup waits in `meta`, with its token in the secret store, until a repository with its address is there.

**Browse and Operations are `ferry-ops`.** Its crate documentation has a table with the call behind every item of those two rows; `ferry-ffi` wraps them and adds nothing. What the wrapper must know:

- **One object, `Ops`,** made from the database, a way to open the store of a location (`Stores`), and the app's folders (`Config`). `start()` is called once after launch, inside the runtime: it marks jobs that were running as interrupted and sweeps the working-copy and thumbnail folders. `shutdown()` before suspension stops running jobs and marks them interrupted.
- **One event stream** (`subscribe()`): job changed, job progress (at most ten a second for each job), an item failed, a name clash needs an answer, the queue's totals, a folder changed, a cached listing was checked, a file being opened got further. A subscriber that falls 4,096 events behind is told how many it missed and should ask again for what it shows.
- **Queued operations return the job at once**; everything after that arrives as events. Rename, new folder and new file are immediate and return the new item.
- **The merged list is one call with an overlay.** The engine says what it knows about a folder (marks, and placeholders for what is elsewhere); `ferry-ffi` passes that to `list` as plain data. `ferry-ops` never calls the engine (§4).
- **Errors are one record**: the kind of §5.1, a stable code (`conflict.already_exists`), the path, the location, whether a retry can help, and a message for the log. A cancelled call is an error of kind `Cancelled`.
- **Content crosses as paths.** `open_file` gives a path in app storage (or the file's own path on the device); thumbnails are files in the cache folder. The exceptions are files up to 1 MB (`read_small`, `write_small`), a new file the app has in memory (`new_file`, up to 256 MB: pages taken out of a PDF, which for one in a vault may not touch the disk) and vault thumbnails, which are bytes because they may not touch the disk.
- **Thumbnails are made outside.** `ferry-ffi` installs one `ThumbnailProvider` that sends a request to the system thumbnail service (device files) or to Drive's thumbnail link; the core schedules, caches and evicts. Dropping a `thumbnail` call cancels it.
- **The network and the settings decide the width.** `set_files_at_once` with the setting for the network in use (SPEC §9.7, SPEC §18): at start, whenever the environment is reported, and whenever a setting changes. `ferry-ffi`'s `network.rs` is the one place that says what counts as mobile data and what follows from it.
- **Archives are the `zip` crate** (MIT) with DEFLATE through `flate2`'s pure-Rust backend, bridged to the asynchronous stores on the blocking pool: reading through ranged reads, writing as a stream that is the body of one store write.

### 9.3 What the apps provide

The core calls back into the app for things only the platform can do.

| Service | Purpose |
|---|---|
| Secret store | Read, write and delete a secret by name, in the Keychain or Keystore |
| Folder access | Resolve a bookmark to a path, open and close its access window, move a finished file into place under file coordination, and say whether an iCloud item is downloaded |
| System transfers | Take an upload or download request and run it while the app is suspended; report back when woken |
| Environment | Pushed by the app whenever it changes: network type, Wi-Fi name, power, Low Power Mode, Tailscale addresses, free space |
| Announcer | Advertise and browse services on the local network |
| Platform stores | A whole store implemented by the app, presented through the storage interface (`PlatformStore`): the shape is proven with one call, and nothing uses it yet |
| iCloud service | What only the system can do for a folder in iCloud Drive (`CloudDrive`, §7.2): say whether it keeps a folder, describe the items in one, open and close a coordinated access, start a download, evict, and write a held-back version out. Handed over after start with `set_cloud_drive`, like the thumbnail maker |
| System transfers | The system's own transfer session (`SystemTransfers`, §9.4): take one request (`begin`), stop one and say when it is stopped (`cancel`). Handed over after start with `set_system_transfers`, in every launch, before anything is synced |

The command-line tool provides the same services with desktop means: a keyring or environment variables for secrets, plain paths for folders, nothing for system transfers.

**The iCloud service on iOS** (`apple/Ferry/Services/ICloud/`; SPEC §8.2; ⚠ V-24, it has met no iCloud account):

- **An access is a thread.** The core opens an access, works with plain file calls, and closes it later, perhaps from another thread: a read holds its access to its last byte. `NSFileCoordinator` grants an access only for the length of a block. So each access is a small thread that sits inside the coordinator's block, hands the core a number, and waits to be let go (`CoordinatedAccesses`). A task cancelled while its access waits cancels the coordinator; one granted in the moment it was cancelled is given straight back.
- **One purpose identifier** on every coordinator Ferry makes. The system never makes two accesses of one purpose wait for each other, so the core cannot deadlock against itself when it writes inside a folder it is listing. The order of Ferry's own reads and writes is the core's business; coordination is about the other process.
- **A folder is read without asking for its contents; a file is read whole.** A coordinated read of a folder is for listing and brings nothing down. A coordinated read of a file is granted when its content is on the device. A write over a file asks to replace and never to merge, which would download what is about to be written over.
- **Facts, then a record.** What the system says of an item (URL resource values, a stand-in on disk, the metadata query's percentages) is gathered into `CloudFacts`, and one small function turns that into the `CloudItem` the core is told. The rules of SPEC §8.2 live in that function, where they are tested without an account.
- **`covers` is arithmetic**: a folder is iCloud's when `Mobile Documents` is in its path. The core asks before anything of iCloud has been asked, and often.
- **Two watchers.** `NSMetadataQuery` for Ferry's own container, which also carries progress; an `NSFilePresenter` for each picked folder, which implements only the notices and so never holds another process up. Both feed one batcher, which tells the core's `cloud_changed` a third of a second after the last notice, with each path spelt both as `/var/…` and as `/private/var/…`, since the core matches by text.
- **The order at start**: `Core.start`, then `set_cloud_drive`, and only then is the core handed to the rest of the app, so nothing can list a folder or run a sync before the service is in place.
- **A pretend iCloud** (`PretendCloudDrive`, debug builds, `-FerryICloud pretend`) implements the same `CloudDrive` over a plain folder with `.name.icloud` stand-ins, downloads that take a moment, files marked as not uploaded and versions held back, through the real coordinator. The unit and interface tests drive the real core through it. It proves the app and the core against the documentation, not against iCloud.

### 9.4 System transfers on iOS

A second way of moving files, built only for the cases where it pays. It arrives in phase 3.

- It covers S3 and Google Drive, single files only.
- For S3 the core produces a pre-signed address for each file, valid for hours, so no secret leaves the core. Files above 5 GB cannot be sent in one request and wait for a foreground run.
- For Drive, an upload uses a resumable session address, which is valid for a week. A download carries an access token that lasts about an hour; if the system delays it longer, it fails and is retried at the next wake.
- A file going into a vault is encrypted to a temporary file first, and that file is handed over.
- When the system reports a transfer done, the core verifies it and updates the snapshot. Until then the item stays planned.
- SMB and WebDAV never use this path.

**As built in the core (phase 3; ⚠ V-07, V-08: no app calls it yet).** Three layers, each with one job:

- **`ferry-store`: `direct_request`** (§6.1) makes the request. Every layer passes it through; the path translation of a subtree applies.
- **`ferry-engine`: `handoffs` and `settle_handoff`.** `handoffs(sync, environment)` plans as a preview does and returns the copies of new files from pairs no guard holds and whose run would not be a first run (SPEC §6.20 rule 29). `settle_handoff(claim, commit)` takes the pair's locations as a run does, checks that the source is unchanged and the destination arrived (for a download, writes the bytes the system left into place, only if the path is empty), builds the snapshot row, and passes it to `commit`. It then drops both sides' kept listings (SPEC §6.23).
- **`ferry-ffi`: `system_transfers.rs`.** `hand_over_transfers(sync, limit)` filters to a plain device folder against a connection's folder, records each transfer (`system_transfer`, §8), asks the store for the request and gives it to the app's `SystemTransfers.begin`. `system_transfer_finished(id, outcome)` settles it; the `commit` it passes ends the row and writes the snapshot in one transaction, and returns false if the row had already ended. `system_transfer_progress`, `system_transfers(sync, live_only)` and `cancel_system_transfer` are the rest.

The order in the app: `set_system_transfers` at every launch, straight after `Core.start`; `hand_over_transfers` when a wake's report says a sync was left `out_of_time`, or when there is no time for a run at all; `system_transfer_finished` from the session's delegate, in whichever launch that happens; after a launch, `system_transfers(nil, live_only: true)` compared with the session's own tasks, and any the session has lost reported as finished with no status.

- **Exactly once** is the database's: `end_system_transfer` changes a row only while it is live, in the transaction that writes the snapshot row.
- **Withdrawal is at the one place every run starts** (`spawn_run`): live transfers of the sync are cancelled through the service and ended as withdrawn before the engine is called. No service, or a cancel that fails, refuses the run.
- **Expiry.** A live transfer an hour past its good-until is cancelled and ended as failed, whenever transfers are next looked at.
- **Not built:** the vault path (encrypting to a temporary file and handing that over); resuming a Drive session that stopped part-way; refreshing a Drive download token the system sat on for longer than it lasts (it fails, and a run carries the file).

### 9.5 The command-line build

`ferry-cli` uses the same interface as the apps. Its commands mirror the groups in §9.2: `ferry sync run`, `ferry sync plan`, `ferry ls`, `ferry vault unlock`, `ferry serve`, `ferry config export`. Its commands and flags are part of the public surface (SPEC §24.3).

Each command lives in its own file, `core/crates/ferry-cli/src/cmd/<name>.rs`, registered in one table, so several people can add commands without editing the same lines. The table drives the parser, the help and the completion scripts. The crate depends on `ferry-ffi` and on nothing else of the core. SPEC §24.6 lists the commands as built.

It exists for three reasons: it is the test harness for the engine, it is a desktop tool from the first release, and it keeps the boundary honest, since anything the apps need the tool needs too.

### 9.6 How the boundary is written

`ferry-ffi` uses UniFFI's proc-macros; there is no interface file. Five patterns cover every call, and each is shown once in the crate, in the module named. A new call copies one of them.

| Pattern | Where | How |
|---|---|---|
| An async call | `core.rs` | `#[uniffi::export] async fn` on an object. The body is `runtime::run(async move { … }).await`, so the work runs on the core's runtime (§4.1) |
| The typed error | `error.rs` | `FerryError`, one variant per kind of §5.1, each carrying an `ErrorDetail`: a stable dotted code, the retryable flag, the path, and the library's text for Details. Every exported call returns `Result<_, FerryError>`. `kind()` and `detail()` are exported too |
| The event stream | `events.rs` | A trait exported with `#[uniffi::export(foreign)]`, `EventListener`, with one method. `Core::subscribe` takes it and returns an `EventSubscription`; dropping that cancels it, so the app keeps it. The core calls the listener from its own threads, in order. A listener that falls behind is not waited for: the oldest events are dropped and it receives `Missed` with the count, meaning "read the current state again" |
| A cancellable run | `job.rs` | The call returns an object at once, with `cancel()` and an async `wait()`. It is built on `Job<T>`: one task, one cancellation token that is a child of the core's, one result any number of callers can wait for. UniFFI has no generics, so each kind of run exports its own small handle type |
| A service the app provides | `services.rs` | An `#[async_trait]` trait exported with `#[uniffi::export(foreign)]`, taking owned arguments and returning `Result<_, FerryError>`. The app implements it as a class; the core awaits it. An error the app throws that is not a `FerryError` arrives as `Internal`, code `app.service.unexpected`, through `From<UnexpectedUniFFICallbackError>` |

Records, enums and objects carry `#[derive(uniffi::Record)]`, `Enum` or `Object`; a record may hold a service (`Services` holds the secret store). Methods on records and errors are exported with `#[uniffi::export] impl`.

Names are chosen with both languages in mind. Two are not the obvious ones: `DeviceEnvironment`, because `Environment` is SwiftUI's, and `EventSubscription`, because `Subscription` is Combine's and SwiftUI re-exports it.

**For Swift**, `make xcframework` builds the crate as a static library for each slice (`cargo rustc --crate-type staticlib`, so an ordinary build of the workspace does not pay for it), runs the binding generator built from the same UniFFI against that library, and assembles `apple/FerryCore/`: the generated `FerryCore.swift`, compiled in Swift 6 mode, over `FerryCoreFFI.xcframework`, which holds the library, the C header and its module map. The app depends on that package and on nothing else of the core. `core/crates/ferry-ffi/uniffi.toml` fixes the module names.

**The proof that it works** is the app's test target: `apple/FerryTests/BoundaryTests.swift` starts the real core and has it call a secret store and a whole store written in Swift, throws typed and untyped errors from Swift through Rust and back, follows events, and cancels a run.

### 9.7 The boundary as built

What `ferry-ffi` exports today, by the groups of §9.2. Everything is a method of the one object, `Core`, unless it says otherwise. IDs cross as 64-bit integers; times as Unix milliseconds; records are plain values that also serialise to JSON, which is what `ferry --json` prints.

| Group | Calls | From |
|---|---|---|
| Lifecycle | `Core.start`, `stop`, `is_stopped`, `config`, `start_report`, `subscribe`, `report_environment`, `environment`, `report_app_lock`, `is_app_locked`, `prepare_for_suspend`; the free function `build_info` | `ferry-ffi` |
| Connections | `backends`, `connections`, `connection`, `add_connection`, `update_connection`, `remove_connection`, `test_connection`, `test_connection_draft`, `test_connection_edit`, `connection_shares`, `fetch_certificate`; `accounts`, `add_account`, `remove_account` | `ferry-store`, `ferry-db` |
| A computer over SSH | `ssh_host_key`, `ssh_make_key`, `ssh_read_key`, `ssh_fingerprint` (free), `terminal_support`, `open_terminal`, which gives a `TerminalSession` | `ferry-store` |
| Google Drive | `drive_callback_scheme` (free), `begin_drive_sign_in`, `complete_drive_sign_in`, `cancel_drive_sign_in`, `resume_drive_sign_in`, `drive_sign_out`, `drive_needs_sign_in`, `drive_account_info` | `ferry-store` |
| Locations | `locations`, `location`, `add_location`, `rename_location`, `location_use`, `remove_location`, `probe_location`, `location_usage`, `location_bookmark`, `update_location_bookmark`, `add_sync_folder`, `sync_folders` | `ferry-store`, `ferry-db` |
| Vaults | `vault_notices` (free), `detect_vault`, `create_vault`, `add_vault`, `vaults`, `vault`, `unlock_vault`, `lock_vault`, `lock_all_vaults`, `update_vault`, `remove_vault`, `location_skips_unreadable` | `ferry-vault` |
| Files, at once | `list`, `stat`, `read_range`, `write_small`, `create_folder`, `rename`, `download`, `upload`, `copy`, `delete` | `ferry-store` |
| Browse | `browse`, `folder_view`, `set_folder_view`, `set_show_hidden`, `note_recent`, `recents`, `remove_recent`, `clear_recents`, `favourites`, `add_favourite`, `remove_favourite`, `reorder_favourites`, `reading_place`, `set_reading_place`, `reading_bookmarks`, `set_reading_bookmark`, `reading_under_way`, `remove_reading_under_way`, `reading_pace`, `search` (a `SearchRun`: `next_batch`, `cancel`), `measure`, `checksum`, `set_thumbnail_maker`, `thumbnail`, `store_thumbnail`, `store_has_thumbnails`, `thumbnail_cache_bytes`, `clear_thumbnails`, `is_favourite` | `ferry-ops` |
| Operations | `queue_copy`, `queue_move`, `queue_delete`, `queue_duplicate`, `queue_verify`, `queue_compress`, `queue_extract`, `queue_import`, `transfers`, `transfer`, `transfer_report`, `queue_summary`, `pause_transfer`, `resume_transfer`, `cancel_transfer`, `answer_clash`, `remove_transfer`, `clear_finished_transfers` | `ferry-ops` |
| Open and edit | `open_file` (an `OpenFileJob`), `working_copies`, `working_copy`, `save_working_copy`, `discard_working_copy`, `read_small`, `save_small`, `begin_save` (a `SaveStream`: `changed`, `written`, `piece_limit`, `write`, `commit`, `abort`), `new_file`, `is_writable`, `list_archive`, `open_archive_entry` | `ferry-ops` |
| Syncs | `new_sync_draft` (free), `set_utc_offset_minutes`, `syncs`, `sync`, `check_sync_folders`, `add_sync`, `update_sync`, `set_sync_enabled`, `reorder_syncs`, `reset_sync`, `remove_sync`, `add_sync_target`, `remove_sync_target`, `set_sync_target_enabled`, `exclusions`, `exclude`, `include`, `skipped_folders`, `skip_folder`, `unskip_folder`, `remove_skipped_copies`, `already_skipped`, `add_sync_skipping`, `merged_listing` | `ferry-engine`, `ferry-db` |
| Runs | `preview_sync` (a `SyncPreview`: `pairs`, `items`, `is_empty`), `start_sync`, `start_sync_approved`, `approve_run`, `pending_approval`, `pending_approval_detail` (each run a `SyncRun`: `id`, `sync_id`, `run_id`, `trigger`, `cancel`, `is_cancelled`, `is_finished`, `wait`), `running_syncs`, `due_syncs`, `run_due`, `next_sync_run`, `sync_runs`, `sync_run`, `sync_run_pairs`, `sync_run_items`, `sync_run_progress`, `sync_issues` | `ferry-engine`, `ferry-db` |
| Conflicts and trash | `conflicts`, `conflict`, `open_conflict_count`, `resolve_conflict`, `sync_trash`, `sync_trash_summary`, `restore_trash`, `empty_sync_trash` | `ferry-engine`, `ferry-db` |
| Server | `play_address`, `play_renew`, `play_release`, `play_recover` | `ferry-serve` |
| Settings | `settings`, `setting_json`, `set_setting_json`, `setting_bool`, `setting_int`, `setting_text` and their `set_` forms, `reset_setting` | `ferry-db` |
| Backups | `write_backup`, `open_backup` (a `BackupFile`: `contents`, `restore`), `pick_location_folder`, `restored_repositories`, `clone_restored_repository`, `forget_restored_repository`, `keep_backup_passphrase`, `has_backup_passphrase`, `backup_status`, `note_backup_made`, `note_backup_failed`, `backup_file_name`, `old_backups` (SPEC §13; `docs/handoff/config-backup.md`) | `ferry-backup`, `ferry-db` |
| iCloud Drive | `set_cloud_drive` (takes the app's `CloudDrive`), `is_cloud_location`, `cloud_status`, `cloud_download`, `cloud_evict`, `cloud_changed` | `ferry-store` |
| Background | `run_due_until` (a `DueRun`: `id`, `expire`, `cancel`, `is_finished`, `wait`), `due_report`, `sync_standing`, `sync_standings`, `take_notices`, `notices_waiting`, `note_changed`; `SyncRun.expire` | `ferry-engine`, `ferry-db` |
| Compare | `compare_files`, `compare_conflict`; the free function `compare_text` (SPEC §6.22) | `ferry-ffi` |
| App lock | `pin_state`, `set_pin`, `check_pin`, `remove_pin`, `forgive_pin_tries`, `discard_pin_record` (SPEC §14.3) | `ferry-ffi` |
| System transfers | `set_system_transfers` (the foreign trait `SystemTransfers`: `begin`, `cancel`), `hand_over_transfers`, `system_transfer_progress`, `system_transfer_finished`, `system_transfers`, `cancel_system_transfer` (§9.4) | `ferry-engine`, `ferry-store` |
| Diagnostics | `self_test` (a `SelfTestRun`), `database_report`, `log_info`, `export_log`, `clear_log`, `log_note`; the free functions `error_codes` and `error_words` (§5.1.1) | `ferry-ffi` |

**Not exported yet:** watching a folder for changes (the app watches and calls `note_changed`), Git and GitHub, and the built-in server and its shares.

**Background, as built** (SPEC §5.7, SPEC §5.8, SPEC §15.4, SPEC §21.4). The rule for what is owed is pure and lives in `ferry-engine` (`schedule.rs`: a sync's triggers, its last twelve runs and the time in, a `Standing` out), so the command-line tool and both apps read the same answer. `ferry-ffi` (`background.rs`) adds what only the running process knows: which syncs are running, what the device last reported, and which folders changed. One wake is one `DueRun`: it looks at every enabled sync, starts the owed ones longest owed first and two at a time through the same `spawn_run` that Sync Now uses, and cuts them off at the deadline by setting the run's `out_of_time` flag and then cancelling it, which is what makes the engine end the run as waiting and not as failed. `due_syncs`, `run_due` and `next_sync_run` are the same rule with the old shapes. The app's part is to report the environment and the time zone before each wake, pass the system's deadline, call `expire` from the expiration handler, schedule its next background task for `next_wake_ms`, and take notices when `NoticesWaiting` arrives or a report says some wait.

What the screens should know:

- **A vault is a location.** Creating or adding a vault makes a second location, the vault's inside (`VaultInfo.location_id`), and every call that takes a location takes that one: `browse`, `queue_copy`, `play_address`, and in time a sync's target. Locked, it answers `Locked` with code `vault.locked`. `create_vault` and every `VaultInfo` carry the notices to show, the unaudited one first (SPEC §10.6); `vault_notices` returns them without a vault.
- **Two sets of file calls.** The ones named "at once" act on a path and return when done, or return a `FileJob` to cancel and wait for; the command-line tool uses them. The `queue_` calls return a `TransferRecord` at once and report through events; the queue survives a restart, runs two jobs at a time, and asks about name clashes with `TransferNeedsAnswer`. Screens use the queue.
- **Nothing that names a file inside a vault is written to the device** (SPEC §10.5). `ferry-ops` caches listings in the database, so `browse` does not go through it for a vault: rows come from the store, or from memory for a minute. One view serves all of a vault's folders; only a vault's root can be a favourite (`browse.vault.not-kept` otherwise); places in a vault are never recents; its thumbnails cross as bytes; and when it locks, its finished jobs leave the queue's list. A job into or out of a vault keeps its paths in memory and stores a row with none (`ferry-ops`, `Stores::keeps_names_private`); after a restart such a job is listed as failed with code `names_not_kept` and cannot be resumed. A sync is the exception SPEC §10.5 states: its snapshot names what it tracks.
- **Every list is paged**: `ListRequest.cursor` and `EntryPage.next` for the calls at once, `offset` and `next_offset` for `browse`, `after` and `next` for `transfers`.
- **Events** (`Event`): `EnvironmentChanged`, `AppLockChanged`, `SelfTestProgress`, `DefinitionsChanged`, `ConnectionStateChanged`, `SettingChanged`, `VaultUnlocked`, `VaultLocked`, `FileProgress`, `TransferChanged`, `TransferProgress`, `TransferItemFailed`, `TransferNeedsAnswer`, `QueueProgress`, `FolderChanged`, `ListingRefreshed`, `ListingRefreshFailed`, `OpenProgress`, `SyncsChanged`, `NoticesWaiting`, `SyncRunStarted`, `SyncPairScanning`, `SyncPairPlanned`, `SyncItemStarted`, `SyncItemProgress`, `SyncItemFinished`, `SyncConflictRaised`, `SyncPairFinished`, `SyncRunFinished`, `Missed`, `Stopped`. After `FolderChanged`, list the folder again; nothing else is needed.
- **Whatever writes into a folder drops what is kept about it and then says `FolderChanged`**, in that order, so `browse` with `cache_then_refresh` straight after the event is the truth. The queue does it for every folder a job wrote into, when the job ends however it ends (done, failed or cancelled); the file calls that act at once do it; and a sync's run does it for both sides. The engine does not send one event per file: it gathers the folders an applied plan wrote into and says them a few times a run and once at its end, each folder once, at most 256 a time (`ferry_engine::Event::FoldersChanged`); past that it says "everything" for the side, which crosses the boundary as dropped listings and `Missed`. They arrive before `SyncRunFinished`. **A folder is announced by every place it is known by** (`ferry-ffi`, `folders.rs`): a side that is a folder inside a location (§8) is announced as the hidden location and its path *and* as the parent location and the path there, and a write through the parent is announced to the hidden location too, since a screen is open on one and a sync's views on the other. A listing being read while its folder is dropped is not kept, in the database's cache or in a vault's in-memory one, so an older answer cannot replace a newer one.
- **Ferry's own files** (SPEC §17.5). `BrowseItem.is_ferry_internal` marks `.sync-trash` at the top of a side that a sync uses, and everything in that trash; every file call that would change one answers `Conflict`, code `files.ferry-own`. Both are decided in `ferry-ffi` (`folders.rs`) from the names and the syncs in the database, with no request to a store. `rename_location` and `remove_location` answer `Conflict`, code `location.hidden`, for a hidden location; the sweep and the removal of a sync or vault are what remove one.
- **Secrets** are kept by the app's secret store under names the core chooses: `connection.<id>.secret`, `vault.<id>.password`, `account.<id>.token`, and `account.<id>.client` for a Google account's client ID, which the user supplies at run time (D-10). The database holds none, and a test reads every column to prove it.
- **The app lock** (`report_app_lock(true)`) locks every vault, forgets every listing held in memory, and ends every loopback address.
- **Backends are Cargo features** of `ferry-ffi`: `smb`, `s3`, `webdav` and `drive` are on by default and are what the apps link. `backends` says at run time which were built.
- **A run a guard stops changes nothing and waits.** A sync's first run is stopped only when it is risky or the sync's `review_first_run` is on (SPEC §6.10); otherwise `start_sync` straight after `add_sync` runs it to its end. `start_sync` returns a `SyncRun`; its `wait` gives a `RunOutcome` whose `needs_approval` is true and whose pairs carry the guards (`SyncGuard`, with a code, the numbers and a sentence; the codes are the table of SPEC §6.9, and `error_words` has a sentence for each). Show `preview_sync`, then call `approve_run` with the run's ID. The stopped run and its guards are kept in `sync-approvals.json` beside the database, so approval survives a restart and approves that plan only. `start_sync_approved` skips the question and is for the command-line tool's `--yes`.
- **Call `set_utc_offset_minutes` before the first sync call**, and again when the time zone changes: conflict copies, trash folders and daily schedules are in local time, and the engine is built on first use with the offset it is given.
- **Call `run_due(true)` at launch and when the app comes forward.** It starts every enabled sync whose triggers and conditions say now, and returns their handles. `due_syncs` is the same question without the runs.
- **A locked vault makes a sync wait.** The run's result is `Waiting` and the pair's detail starts `locked`; nothing is recorded as failed.
- **A vault unlocked to skip unreadable entries says so in four places** (SPEC §10.4): `VaultStatus.skipping_unreadable` for the vault, `location_skips_unreadable(location)` for its inside or a folder of it, `SyncOverview.skipping_unreadable` for a sync with a side there, and `ConflictRecord.skipping_unreadable` for an open conflict of such a sync. All four are answered from memory. While it holds, a run of that sync waits with `locked.skipping_unreadable:hub` or `:target`, and `resolve_conflict`, `empty_sync_trash`, `remove_sync` with `empty_trash`, and `exclude` with `remove_copies` answer `Locked`, code `sync.locked.skipping_unreadable`, having changed nothing: the app disables those controls from the records and says why. `exclude` without `remove_copies`, `include` and `restore_trash` are not refused. `VaultUnlocked` and `VaultLocked` are when to ask again.
- **A damaged row can only be deleted** (SPEC §10.4). `BrowseItem.is_damaged` (kind `Other`) is the answer to "what may be done with this row": `queue_copy`, `queue_move`, `queue_duplicate`, `queue_compress`, `download`, `copy` and `open_file` refuse it as `Corrupt`, code `store.corrupt.damaged`, for which `error_words` has a sentence; in a queued job it is that item's failure (`TransferReport.failures`) and the other items are done, and a `copy` of a folder holding one lists it in `FileReport.skipped` with the reason `damaged`. `queue_delete` and `delete` work.
- **A search hit is a row.** Each `SearchHit.item` carries the `mark`, `is_favourite`, `is_ferry_internal` and `is_damaged` that `browse` gives the same file in its folder; the app filters hits by the test it uses for a list. `BrowsePage.hidden_ferry_own` is how many of `hidden_count` are Ferry's own, for a count a person reads.
- **What is kept by an item's path follows it from one place** (SPEC §17.6): `Ops::item_moved` and `Ops::item_deleted`, which every rename, move and delete ends in, `ferry-ffi`'s own calls included. They write the database (`Db::places_follow`, `Db::forget_places`) and tell the owner of the stores, which announces the favourites and keeps what is remembered inside vaults. A new table keyed by path is added in `ferry-db/src/places.rs` and nowhere else.
- **A store's own thumbnail comes first, and never through a vault** (SPEC §9.6). `thumbnail` on a Drive location answers with Drive's picture and does not call the app's maker; when Drive has none it goes on as for any server. `store_thumbnail(location, path, large)` is the same question asked directly, uncached, answering `None` for "make one another way"; `store_has_thumbnails(location)` says whether it is worth asking. Both are always `None` and `false` for the inside of a vault, and `Locked` when it is locked or the app is.
- **iCloud Drive is a device location plus a service** (§7.2, SPEC §8.2). The app implements `CloudDrive` (`covers`, `items`, `item`, `begin_access`, `end_access`, `start_download`, `evict`, `keep_version`; every path absolute) and calls `set_cloud_drive` once after `start`, before any folder is shown or any sync runs: until then a folder in iCloud is read as a plain folder, in which a file that is not downloaded looks deleted. From then on `is_cloud_location` is true for a device location the service covers; its rows carry `BrowseItem.cloud` (`content`: `Downloaded`, `NotDownloaded` or `Downloading`; `uploaded`, `uploading`, `percent`, `error`); `cloud_download` and `cloud_evict` are Download Now and Remove Download, the second refused with `Conflict`, code `cloud.not-uploaded`, while iCloud lacks the file as it is; `cloud_status` asks about one item; and `cloud_changed(paths)` is what the app's watcher calls with the absolute paths iCloud changed, after which each folder showing one says `FolderChanged`. `end_access` is called exactly once for each `begin_access` that returned, possibly from another thread and long after, when the read's last byte has gone. A file in such a location is never opened in place: `open_file` fetches a working copy. Calls on a location iCloud does not keep answer `Unsupported`, code `cloud.not-a-cloud-folder`.
- **`browse` of a sync target shows the sync.** A conflict is marked `Conflict`; what the user chose to keep off this device and what has not arrived yet are placeholder rows (`NotOnThisDevice`, `WaitingToDownload`) whose `source` is the hub's copy. Every other row of a side, a hub's included, is marked from the last run's record with no call to a store: `Synced`, `WaitingToUpload`, in a mirror's target `WaitingToDownload`, and `Skipped` for what the filter leaves out (SPEC §17.2). Each row also says `is_favourite`. `merged_listing` is the same list for one pair, unpaged.
- **A run can be cancelled by a screen that did not start it.** Every handle names its sync and, once the engine has opened it, its run; `running_syncs` returns the handles of everything running now, whoever started it (`run_due` included), and `cancel` on any of them stops that run.
- **A run is off every list before its end is announced.** What the core keeps about a run (the approval it asks for, its notices, its place in `running_syncs` and `SyncOverview.running`) is brought up to date by the engine's last step, `RunOptions::before_finished`, after the run's row is closed and before `RunFinished` is sent. So one reading of `syncs` on `SyncRunFinished` is the truth, and an app needs no second. Until 2026-12-29 the event came first, and a run that nobody waited for could be shown as syncing until something else changed. **Every `SyncRunStarted` is followed by exactly one `SyncRunFinished`**, after the same step: a run that a database error or a panic ends is announced as failed, with its code, though its caller gets the error. Only a run whose process died says nothing, and the next start closes it.
- **Why a run is waiting for approval is a record, not a new run.** `pending_approval_detail` returns the stopped run with each target's guards and their numbers (`SyncGuard`: files to remove, out of how many, the percentage; bytes needed and free), read from `run_pair`. `sync_run_pairs` gives the same per-target outcome for any run in the history.
- **`SyncOverview.next_run_ms`** is when the sync's schedule next asks for a run, and `None` where nobody can know (SPEC §5.3). A time not in the future means the run is owed.
- **A side that is a folder is asked for, then used like a location.** `add_sync_folder(location, path, create)` returns a `LocationRecord` with `hidden` set, `parent_location_id` and `parent_path`; its `id` goes into the `SyncDraft`. `locations` returns hidden ones too: a list of places filters on `hidden`, and a sync's side that is hidden is shown as its parent's name and `parent_path` (§8).
- **An edited file of any size is saved with `begin_save`**: `write` pieces of at most `piece_limit`, then `commit`, which answers with the same `SaveResult` as `save_small`. `changed()` is known at once. It writes nothing to the device and is the way to save a file inside a vault (SPEC §9.3). `save_small` stays for small files; `save_working_copy` for files edited on disk.
- **`queue_import`** takes full paths the app can read for as long as the job may run, and is otherwise a queued copy: kind `Upload`, no source location.
- **A remote picture's thumbnail is made from what the core fetched.** For a file that is not on the device `ThumbnailRequest` carries a `local_path` to a temporary copy of the picture or of the preview inside it, or for a vault `source_bytes` in memory; both `None` means the core fetched nothing and the answer is a type icon (SPEC §9.6).
- **The engine has no restore from trash.** `restore_trash` is done here: the entry is renamed back to where it was, refused with `Conflict` when something is there now, and the next run sees it as a new file.
- **Google sign-in is two calls around a browser.** `begin_drive_sign_in` returns the address to open and, for `DriveRedirect::ReversedClientId`, the callback scheme to wait for; `complete_drive_sign_in` takes the address the browser came back to, checks it answers that request, and returns the account, named for its address. A Drive connection is then an ordinary connection with that `account_id`. V-03 is still open: this has met a stand-in for Google and not Google. A draft with `keep` set also puts the sign-in in the secret store for ten minutes, one at a time, so that `resume_drive_sign_in` can answer it after the process was ended behind the browser (Android). A debug build of the core talks to a stand-in on `127.0.0.1` instead of Google when `drive-stand-in` in its support folder names one (`cargo run -p ferry-store --example drive_stand_in`); a release build does not contain that code, which `make android-verify` checks.
- **The app's container can move.** At start the core compares its documents and support folders with where they were last time and rewrites the path of every device location that was inside them, so "On My iPhone" and a vault kept in it survive an update. A folder picked elsewhere is the app's to resolve: `location_bookmark` returns the handle it stored, `update_location_bookmark` replaces it, and the path with it, when the platform says it is stale.

### 9.8 Unattended sync in the iOS app

How the app keeps §9.1 while doing everything SPEC §15.1 lists: the core decides, the app carries. Each part is a plain type behind a protocol with the system on the far side, so a unit test drives the whole of it with no simulator.

| Part | Files (`apple/Ferry/…`) | The system behind a protocol | What it never does |
|---|---|---|---|
| One runtime | `App/AppRuntime.swift` | | It is made once per process, whether a window, a background task, a notification's button or a Shortcuts action started it, and holds the one core. A second core in one process would be a second opener of the database |
| A wake | `Services/Background/WakeSession.swift` | | Decide what is due. It reports the device, calls `run_due_until`, takes notices, files the share inbox, hands files over, asks for the next wake, writes the record. `expire()` is the system's expiration handler |
| Asking iOS | `Services/Background/BackgroundScheduler.swift`, `BackgroundTasks.swift` | `TaskScheduling` | Choose a time: the earliest begin date is the core's `next_wake_ms` |
| The record | `Services/Background/BackgroundRunLog.swift` | A file in Application Support | Hold a path, an address or a file name |
| The device's state | `Services/Background/EnvironmentMonitor.swift`, `Tailnet.swift`, `WifiAccess.swift` | `NWPathMonitor`, `getifaddrs`, `NEHotspotNetwork`, the battery | Decide whether a condition is met |
| Changes in folders | `Services/Background/FolderWatchers.swift` | `NSFilePresenter` | Run a sync: it calls `note_changed` and the core applies the delay |
| Notifications | `Services/Notifications/Notifier.swift`, `LocalNotice.swift`, `NotificationCentre.swift` | `NotificationCentre` | Decide that there is something to say, except the overdue notice set ahead (SPEC §21.4) |
| System transfers | `Services/Transfers/TransferCoordinator.swift`, `SystemTransferService.swift` | `TransferBackend`, `TransferSink` | Log or keep a request |
| Shortcuts | `Services/Intents/FerryIntents.swift`, `IntentActions.swift` | `IntentHost` gives the intents their core | Open a second core: an action run in the app's process uses the runtime's |
| The Live Activity | `Services/Activity/SyncActivityCentre.swift`, `ContinuedRuns.swift`; `apple/SharedActivity/`; `apple/FerryWidgets/` | `ActivityPresenting` | Link the core into the extension. `SharedActivity` is compiled into both targets and holds the attributes, the words and the Stop action, whose body runs in the app |

- **A background task's whole handler is callable.** `BackgroundTasks` only adapts `BGTask` to `WakeSession.run(source:)` and `expire()`; `-FerryWake <source>` in a debug build and the button in Background Activity (Test Background Sync) call the same function.
- **The stand-ins are debug-only** (`RecordingTaskScheduler`, `RecordingNotificationCentre`, `RecordingActivities`, `PreviewBackground`), and `make ios-release-check` fails a release binary that holds their names.
- **The transfer session in a test process** is of the default configuration, not the background one: a test process is not relaunched by the system and makes many cores. Everything above the `URLSession` is the same code (SPEC §15.5 says what that proves).

---

## 10. Platform storage

Which folders a sync can use, and whether it can run unattended, is decided by the platform. The rules for Ferry are SPEC §19.6; this section explains the ground they stand on.

### 10.1 iOS and iPadOS

An iPhone has no shared disk. Every app lives in its own sealed container, and the Files app is a window onto several separate stores owned by different apps and services, not a browser of one file system.

```mermaid
flowchart LR
    subgraph ferry["Ferry's own storage · always reachable, including in the background"]
        direction TB
        docs["<b>Documents</b><br/>shows in Files under On My iPhone<br/>backed up · never purged"]
        support["<b>Application Support</b><br/>database and settings · private<br/>backed up · never purged"]
        caches["<b>Caches</b><br/>thumbnails · private<br/>not backed up · may be purged"]
        tmp["<b>tmp</b><br/>partial transfers · private<br/>cleared while the app is closed"]
    end
    subgraph files[Shown together in the Files app]
        direction TB
        omi["<b>On My iPhone</b><br/>folders other apps share, plus loose<br/>folders the Files app keeps itself"]
        icloud["<b>iCloud Drive</b><br/>synced by Apple · a file can be a<br/>placeholder until downloaded"]
        providers["<b>Other apps' locations</b><br/>Drive, Dropbox, Working Copy:<br/>served on demand by that app"]
        external["<b>External drives and servers</b><br/>USB drives, SD cards, SMB shares<br/>mounted by the Files app"]
    end
    photos["<b>Photos library</b><br/>not files: a separate library<br/>with its own permission"]

    ferry -- "pick once, remembered" --> omi
    ferry -- "pick once, remembered" --> icloud
    ferry -- "pick once, remembered" --> providers
    ferry == "pick again after unplug" ==> external
    ferry -. "separate permission" .-> photos
```

**One rule explains almost everything.** An app can read and write its own storage at any time, including in the background. Anything outside it needs the user to pick the file or folder once in the system picker. The app can remember that grant with a bookmark, but the memory is less dependable, and for drives and network shares it often does not survive.

| Folder in an app's container | Meant for | Backed up | System may delete |
|---|---|---|---|
| `Documents` | The user's files | Yes | No |
| `Library/Application Support` | The app's own data, such as databases | Yes | No |
| `Library/Caches` | Anything that can be rebuilt | No | Yes, when space is very low |
| `tmp` | Scratch files | No | Yes, when the app is not running |

What follows for the code:

- **The database** lives in Application Support, never in the app group container (§8).
- **The app group container** is used only to pass small files between the app and its extensions.
- **Synced files never live in `Caches` or `tmp`.** Thumbnails do.
- **Working copies** of remote files go where the system does not purge them: `Working` in Application Support, excluded from the backup (`Config::work_dir`). A vault's are decrypted and stay in `Caches` (`Config::scratch_dir`), with what is unpacked from archives.
- **File protection** stays at the system default, readable after the first unlock following a restart, which is what a 02:00 sync on a locked phone needs.
- **Reaching an outside folder** is three steps: the user picks it, the app opens a window of access around each use, and the app saves a bookmark. The third step is where the trouble is; SPEC §19.6 lists each limit and what Ferry does about it.
- **Reading remote stores through Ferry's own network clients and writing into Ferry's own storage avoids every one of those limits.** That is why "In Ferry" is the recommended target.

iCloud Drive files download on demand, and a listed file may be a placeholder. An app reading an iCloud folder must ask the system to download each file and wait; writing is simpler, since the system uploads what the app writes. iCloud Drive is not iCloud Backup.

### 10.2 Android in contrast

Android has a real shared disk and lets a file manager ask for nearly all of it, so most iOS limits do not apply.

| Idea | iOS | Android |
|---|---|---|
| App-private storage | Data container | App-specific storage, removed on uninstall |
| Shared disk | None | Shared storage. With All Files Access an app reads nearly all of it, except other apps' `Android/data` |
| Store policy on broad access | Not offered | Google Play requires a declaration; file managers and backup apps are permitted uses. Ferry ships outside Play (D-07) |
| Pick a folder and keep access | Picker plus bookmark; fragile for drives and shares | Storage Access Framework tree picker. The grant survives restarts. It cannot grant the storage root, `Download` or `Android/data` |
| Show the app's files to other apps | File Provider extension | Documents provider |
| Unattended scheduled sync to any folder | Not possible for picked folders | Possible |

---

## 11. Toolchain and repository layout

### 11.1 Toolchain

Pinned and minimum versions are written once, in [`scripts/toolchain.env`](scripts/toolchain.env) and [`rust-toolchain.toml`](rust-toolchain.toml). `make doctor` checks every one and prints what is missing; `make setup` installs what can be installed without asking.

| Tool | Version | Note |
|---|---|---|
| Rust | 1.100.0, pinned in `rust-toolchain.toml`. The core must build with 1.95 or later | The floor is set by OpenDAL 0.60 |
| Rust targets, iOS | `aarch64-apple-ios`, `aarch64-apple-ios-sim` | Device and simulator on Apple silicon |
| Rust targets, Android | `aarch64-linux-android`, `x86_64-linux-android` | Phones and tablets; emulators. 32-bit devices are left out |
| UniFFI | 0.33.0, pinned exactly (`=0.33.0`) | The generator and the library must match, so the generator is a binary of `ferry-ffi` itself, built from the same crate |
| Xcode | 27 or later, with an iOS 27 simulator runtime: the deployment target is iOS 27.0 (SPEC §27). CI selects 27.3 | Apple has required Xcode 26 and the iOS 26 SDK for uploads since April 2026 |
| XcodeGen | 2.42 or later | Writes `apple/Ferry.xcodeproj` from `apple/project.yml` (§11.2) |
| librsvg | Current | `rsvg-convert` renders the app icon from `docs/design/icon.svg` |
| `swift-format` | The one in Xcode | `make ios-lint`, `make ios-fmt` |
| Gradle, Android Gradle Plugin, Kotlin, Compose | Exact versions in `android/gradle/libs.versions.toml` and the Gradle wrapper, which carries its checksum. The plugin is 8.5.1 or later | 8.5.1 is needed for 16 KB page alignment when packaging |
| Android SDK packages | Pinned: platform, build tools, emulator image. `make android-setup` installs them and prints the licences it accepts | Google's NDK, `aapt2` and emulator for Linux exist only for x86_64 |
| Android NDK | r28 or later, pinned | Aligns native libraries to 16 KB by default |
| JDK | 17 or later; `make android-setup` installs 21 | For Gradle. The make targets find it without `JAVA_HOME` |
| `cargo-ndk` | 4.1 | Builds the core for each Android architecture |
| JNA | 5.12 or later | Required by UniFFI's Kotlin bindings |
| `cargo-deny`, `cargo-audit` | Current | Licence and vulnerability checks |
| `git-cliff` | 2 | Writes the changelog from commit messages |
| `cargo-about` | 0.9 | Writes the licence notices of the core's crates for the app (§14). `make setup` builds it with cargo at this version; `make ios-notices` refuses any other |
| GitHub CLI | Current | Creates releases |
| `shellcheck`, `actionlint`, Python 3 | Current | Lint the scripts and workflows; check the documents |
| Docker | Current | The local test stores (§13.2) |

Costs: the Apple Developer Program is 99 USD a year and is required for TestFlight. Android has one possible fee (SPEC §20.4, D-18).

### 11.2 Layout

What exists today is marked ●. What arrives later is marked with its phase.

```
ferry/
  Makefile                  ● thin: includes mk/*.mk
  mk/                       ● every target, one file per area
  scripts/                  ● small helpers the make targets call; toolchain.env; stores/
  VERSION                   ● the one version number
  CHANGELOG.md              ● written by make changelog
  README.md  SPEC.md  ARCHITECTURE.md  ROADMAP.md  CONTRIBUTING.md  AGENTS.md  LICENSE   ●
  rust-toolchain.toml  rustfmt.toml  deny.toml  cliff.toml   ●
  .github/workflows/        ● ci.yml, release.yml, nightly.yml, testflight-refresh.yml
  core/
    Cargo.toml              ● workspace; every crate inherits the version
    crates/
      ferry-store/          ● storage interface and backends
      ferry-db/             ● database and migrations
      ferry-vault/          ● Cryptomator format
      ferry-engine/         ● sync planner, snapshots, trash
      ferry-ops/            ● file operations, queue, thumbnails, search
      ferry-git/            ● libgit2 wrapper, GitHub client
      ferry-serve/          ● web and WebDAV server, certificates
      ferry-ffi/            ● the UniFFI surface
      ferry-cli/            ● command-line build
    tests/                  ● architecture rules; scenario and store tests from phase 1
    fixtures/               ● test vaults and sample trees (phase 1)
  apple/                    ● the app shell; its features are phase 2
    project.yml             ● the Xcode project, as XcodeGen reads it
    Ferry.xcodeproj         generated from project.yml, not in git
    Config/                 ● Base, Debug and Release.xcconfig; ExportOptions.plist;
                              Signing.xcconfig.example;
                              Version.xcconfig (generated), Signing.xcconfig (not in git)
    Ferry/                  ● the app: App/ Core/ Services/ Features/ Shared/ Resources/
    FerryShare/             ● the share extension: one screen, no core (SPEC §21.6)
    Shared/                 ● what the app and the extension both compile: the share
                              inbox's format, Foundation only
    FerryWidgets/           phase 3: Live Activity; phase 6: widgets
    FerryCore/              generated, not in git: Swift package around the built core
    FerryTests/  FerryUITests/   ●
  android/                  ● the Android app's Gradle project
    settings.gradle.kts  build.gradle.kts  gradle/libs.versions.toml     ●
    version.properties      generated, not in git
    app/                    ● the Compose app: runtime/ words/ ui/, its unit tests
                              (test/) and the tests that need a device (androidTest/)
    core/                   ● a library module; the Kotlin bindings and jniLibs in it
                              are generated, not in git
  docs/                     ● setup guides, handoffs; the list of Help's pages
  dist/                     build outputs, not in git
```

**Generated files are never committed.** A clean checkout builds with `make setup` followed by `make build`.

**The Xcode project is one of them.** `apple/project.yml` names the targets and the folders their sources come from, and `make ios-project` has XcodeGen write `Ferry.xcodeproj` from it. A project file is the hardest thing in a repository to merge, and several people add files to the app at once; with a generated project, adding a Swift file to a folder is the whole change. Build settings live in `apple/Config/*.xcconfig`, never in the project. The presence of `project.yml` is what tells the Makefile and CI that the iOS app exists. `apple/README.md` describes how the app's sources are organised.

### 11.3 The Makefile

The Makefile is the only entry point (D-05). People and CI run the same targets, so a build that passes locally passes in CI for the same reason.

- Every target carries a one-line description, and `make help`, the default target, prints them all.
- The root `Makefile` is thin and is not edited day to day. Targets live in `mk/<area>.mk`. A new area is a new file.
- A target that needs a Mac says so and stops with a clear message on Linux.
- Targets take their options as variables: `CONFIG=debug` or `release`, `DEVICE=` for a simulator or device name, `SEED=` for randomised tests, `BUILD=` to override the build number.
- Targets depend on each other, so `make ios-build` builds the core and bindings first if they are stale.
- **A new script or build step is not finished until it has a target.**
- **A target that cannot work yet says so and fails**, naming the phase that brings it. The aggregates `build`, `test` and `lint` skip such parts and name each one they skip. Nothing is skipped silently, and nothing pretends to pass.
- It is written for GNU Make 3.81 and bash 3.2, the versions macOS ships (SPEC §27).

| Area | Targets |
|---|---|
| General | `help` `doctor` `setup` `setup-core` `build` `test` `lint` `fmt` `check` `clean` `version` `ci-plan` |
| Core | `core-build` `core-test` `core-lint` `core-deny` `core-audit` `core-bench` `core-doc` `cli-build` `cli-install` `test-scenarios` `stores-up` `stores-down` `test-stores` `test-drive` |
| Bindings | `bindings-swift` `bindings-kotlin` `xcframework` `android-libs` |
| iOS | `ios-assets` `ios-project` `ios-build` `ios-run` `ios-test` `ios-screenshot` `ios-lint` `ios-strings` `ios-strings-check` `ios-archive` `ios-export` `ios-validate` `ios-upload` `ios-release` |
| Android | `android-setup` `android-setup-build` `android-build` `android-run` `android-emulator` `android-emulator-stop` `android-screenshot` `android-test` `android-connected-test` `android-walk` `android-lint` `android-fmt` `android-key` `android-release` `android-verify` `android-publish` |
| Packages of the tool | `cli-package` `cli-package-sums` `cli-package-check` `cli-formula-check` |
| Release | `bump-patch` `bump-minor` `bump-major` `bump-pre` `version-sync` `version-check` `changelog` `release-notes` `release` `github-release` |
| Repository | `scripts-lint` `docs-lint` `secrets-check` `hooks` `icon` |

---

## 12. Build, release and CI

### 12.1 The pipeline

**Nothing is released from a laptop.** A release is a tag; CI builds, signs and publishes from that tag, so every release can be traced to a commit.

```mermaid
flowchart LR
    bump["<b>Bump the version</b><br/>make bump-minor"] --> tag["<b>Tag and push</b><br/>make release"]
    tag --> ci["<b>CI runs the checks</b><br/>make check"]
    ci --> apk["<b>Signed APK</b><br/>make android-release<br/><i>GitHub Release, attested</i>"]
    ci --> tf["<b>TestFlight build</b><br/>make ios-release<br/><i>internal testers, 90 days</i>"]
```

1. `make bump-minor` (or `bump-patch`, `bump-major`, `bump-pre PRE=beta.1`) raises the version in `VERSION`, syncs it everywhere, rewrites the changelog and commits.
2. `make release` checks the branch, the tree, the version, the changelog entry and that the commit is on the remote; runs `make check`; tags the commit and pushes the tag. `DRY_RUN=1` does every check and stops before tagging.
3. CI sees the tag, runs `make check` again on clean machines, then runs the release jobs side by side.

How version numbers behave is SPEC §24. Two mechanics worth knowing:

- Bumping a part that a pre-release was already for finishes it: `0.2.0-beta.3` and `make bump-minor` gives `0.2.0`.
- `make bump-pre` on a released version puts the label on the next minor version, since `0.2.0-beta.1` would sort before `0.2.0`. `PART=patch` or `PART=major` chooses another part.

**The Android app can also be released by itself, from a laptop**, for people who install the APK by hand: `make android-publish`. It builds a commit that is already on GitHub, in a git worktree of its own, runs the unit tests and lint, signs the APK, checks its signature, alignment and version, and makes a GitHub pre-release tagged `apk-v<version>`: a draft unless `PUBLISH=1`. The tag does not match `v[0-9]*`, so `release.yml` does not start. `DRY=1` stops before the tag, and `WALK=1` walks the signed file in an emulator first (§13). Gradle builds the release unsigned and `apksigner` signs it afterwards, so that the key's password is never in a build folder, a cache or an argument (`android/README.md`).

### 12.2 TestFlight

| Item | Specification |
|---|---|
| Account | Apple Developer Program, 99 USD a year |
| Testers | Internal testers only to begin with: up to 100 people who are members of the developer team in App Store Connect, 30 devices each. Internal builds need no review (⚠ V-06) |
| External testers | Up to 10,000 by email or public link. The first build needs Apple's beta review. Not planned yet |
| Expiry | A build stops working for testers 90 days after upload. A scheduled CI job re-uploads the latest release every 60 days so the installed app never expires |
| Build | `make ios-archive` runs `xcodebuild archive` on the release configuration, with the core built for the device at `opt-level = "s"` and full link-time optimisation. `make ios-export` runs `xcodebuild -exportArchive` with [`ExportOptions.plist`](apple/Config/ExportOptions.plist): method `app-store-connect`, and Xcode's rewriting of the build number switched off. The team ID is added to a copy of that file for the run; the committed file carries none |
| Upload | `make ios-upload` runs `xcrun altool --upload-package <ipa> --api-key <id> --api-issuer <id> --p8-file-path <key>`, the form Xcode 27's `altool` documents. `make ios-validate` asks the same service whether it would accept the package and uploads nothing. Apple's Transporter app is the manual fallback (⚠ V-06) |
| Signing | Xcode's automatic signing, the same in CI and on a laptop, authorised by an App Store Connect API key with the Admin role: `-allowProvisioningUpdates` with `-authenticationKeyPath`, `-authenticationKeyID` and `-authenticationKeyIssuerID`, on the archive and on the export. Xcode registers the App ID's capabilities, signs the export with a distribution certificate that Apple holds ("cloud signing"), and creates the provisioning profile. There is no certificate or profile to store, renew or leak. `IOS_SIGNING=account` uses the account signed in to Xcode instead, for a laptop with no key. Proven on a Mac, where it produced a package that App Store Connect validated; not yet run on a CI runner, which starts with an empty keychain (⚠ V-06) |
| The team ID | `APPLE_TEAM_ID`; or, on a laptop, `Signing.xcconfig`, which is not in git; or, failing both, looked up with the key: it is the prefix of the App ID (`scripts/ios/asc.py`). Never in a committed file: `make ios-lint` refuses one |
| Without credentials | `UNSIGNED=1 make ios-archive` builds the release archive unsigned, which proves the build. `make ios-build DEVICE=generic` proves the device slice links. Every release target stops with the name of the variable or file it lacks |
| Capabilities on the app ID | Today: App Groups, iCloud with iCloud Documents, and Keychain Sharing, which are the three in [`Ferry.entitlements`](apple/Ferry/Resources/Ferry.entitlements) and what automatic signing registers. Background modes are not among them: they are an `Info.plist` key, `UIBackgroundModes`, with `fetch` and `processing` for scheduled sync and `audio` for Read Aloud alone (SPEC §19.2). The audio session is active only while something is spoken, `PlaybackSession` pauses when Ferry is left as if `audio` were not declared, and `make ios-release-check` fails a build that declares a mode nothing uses. Access Wi-Fi Information joins in phase 3 with the condition that needs it (SPEC §19.3). The list is read from the entitlements file; what Apple holds for the app ID was not read again for this row (`scripts/ios/asc.py capabilities` prints it, with the key) |

**Two targets, one archive.** The app embeds the share extension (`FerryShare`, bundle identifier `com.roadwaffle.ferry.share`), and each is signed by the same automatic signing in the same `xcodebuild archive`: nothing in the scripts names a target's profile. What the first signed archive after the extension's arrival asks of the account, once: an App ID for `com.roadwaffle.ferry.share` with the App Groups capability, the existing group `group.com.roadwaffle.ferry` assigned to it, and a provisioning profile for it. With an Admin API key, `-allowProvisioningUpdates` makes the App ID and the profile; whether it also assigns the group without a visit to the developer site has not been run (a question for ROADMAP §3). `make ios-export` ends in `scripts/ios/inspect-ipa.sh`, which fails a package whose extension is missing, unsigned, signed differently from the app, at another version or build, or outside the app group; `make ios-release-check` checks the same of the unsigned build, short of signatures (SPEC §19.8). The extension's version and build come from the same `Version.xcconfig` as the app's.

Export compliance is SPEC §19.7. The Android APK, its signing and Google's developer verification are SPEC §20.4.

### 12.3 Continuous integration

CI is GitHub Actions. Standard runners are free for public repositories, the Mac ones included.

| Workflow | Runs on | Jobs |
|---|---|---|
| `ci.yml` | Every pull request and every push to the main branch | Repository on Linux: `make lint` without the Rust parts. Core on Linux: `make core-lint core-test core-deny core-audit core-doc`. Android on Linux: `make android-build android-test android-lint`. iOS on the `xcode-27` runner image with Xcode 27.3 selected: `make ios-build ios-test ios-lint`, then `make ios-build DEVICE=generic` |
| `release.yml` | A pushed tag starting with `v` | `make check`; then `make android-release android-verify`, the attestation step and `make github-release`; `make ios-release`; and, once `RELEASE_CLI` is set (§12.5), `make cli-package` on a Mac and on Linux |
| `nightly.yml` | Every night | `make core-audit`; `make test-scenarios` with a fresh seed; `make stores-up test-stores`. A failure opens an issue with the seed |
| `testflight-refresh.yml` | Every 60 days | Rebuilds the latest tag with a new build number and runs `make ios-release` |

**Every step is a Makefile target**, with four exceptions that only the CI service can do: checking out the code, installing the pinned toolchains, restoring caches, and creating the attestation.

**Jobs for parts that do not exist yet do not run.** Each workflow starts with a `plan` job that runs `make ci-plan`, which reports which parts of the tree exist (`ios`, `android`, `scenarios`, `stores`). The platform jobs are conditional on its output. The iOS job runs because `apple/project.yml` exists; the Android job starts the day `android/settings.gradle.kts` appears, with no edit to a workflow.

**The iOS jobs need Xcode 27**, because the deployment target is iOS 27.0, and GitHub's `macos-latest` is macOS 26 with Xcode 26. They run on the image labelled `xcode-27` and select the version in `scripts/toolchain.env` (`IOS_CI_XCODE`); if the image does not carry it, the job fails saying so and lists what is installed. The label is too new for `actionlint` and is declared in `.github/actionlint.yaml`.

### 12.4 Secrets

| Secret | Used by |
|---|---|
| `APP_STORE_CONNECT_API_KEY_BASE64` (the `.p8` file, base64), `APP_STORE_CONNECT_KEY_ID`, `APP_STORE_CONNECT_ISSUER_ID` | `ios-archive`, `ios-export` (signing) and `ios-upload` |
| `APPLE_TEAM_ID`, optional | `ios-archive`, `ios-export`. Looked up with the key when absent. Not a credential, but it identifies the account, so it is not committed (SPEC §25) |
| Android keystore, its password, key alias and key password | `android-release` |

- Release jobs run in a protected environment, `release`, that only tags pushed by the owner can use. Pull requests from forks never see a secret.
- No Google or GitHub client secret exists to store. The Google client ID is entered by each user. The GitHub client ID is public by design.
- A full clone is fetched in release jobs, because the build number is the commit count.
- There is no iOS certificate or provisioning profile among the secrets: signing is automatic and Apple holds the distribution certificate (§12.2).
- On a laptop the same values may sit in `~/.config/ferry/dev.env` and the key in `~/.appstoreconnect/private_keys/`; `scripts/ios/release.sh` reads both and prints neither.

### 12.5 Packages of the command-line tool

What they are is SPEC §28.15. `mk/package.mk` and `scripts/cli/` make and try them, and no target publishes. **The jobs of `release.yml` are written, switched off and have never run** (below).

| Target | Does |
|---|---|
| `make cli-package` | The four packages, the checksums, the install script and the formula, into `dist/cli/`. `ONLY="linux-arm64"` makes some |
| `make cli-package-check` | Gets each from a web server with the install script, in an empty account: on this Mac, and in containers of Ubuntu 20.04, Debian 12 and 13 for both processors (the other one emulated), and of Fedora for this machine's own. Installs, updates while the daemon runs, refuses a damaged download, removes. Then `check-package.sh`, below. `STORES=1` also syncs a folder to the SSH, SMB, WebDAV and S3 servers of `make stores-up` |
| `make cli-formula-check` | Style, install, test and removal of the formula, in Homebrew's own container |

- **Built the way it is shipped:** `-p ferry-cli` alone, with its own features. `check-package.sh` names the five kinds of storage itself, so that one left out of the program's list is missed too, and has each go as far as the network or Google's page.
- **Linux** is built in a container of Ubuntu 20.04 for its old C library; either processor builds for both. musl would run everywhere, but does not find names such as `nas.local`, which the system's resolver knows.
- **Mac:** both processors on one Mac, for macOS 13. It needs `rustup target add x86_64-apple-darwin`.
- **No path of the computer it was built on** is in a program; the check looks for it.

**In a release:** `cli-mac` and `cli-linux` run `make cli-package ONLY=…` and attest what they made; `github-release` gets all four, runs `make cli-package-sums`, and `scripts/release.sh github` adds the files of `dist/cli` to the release's, all or none, after checking them against their checksums and the version. Both jobs run only when the repository's variable `RELEASE_CLI` is `true`; it is not set, so a tag publishes no package. With the first release that has them, the words "not available yet" leave `README.md` and `docs/guides/command-line.md`, and the formula goes into a repository `homebrew-ferry`, by hand. The Mac's certificate would be one more secret (§12.4).

---

## 13. Testing

| Layer | What it proves | Target |
|---|---|---|
| Architecture rules | The crate graph matches §4 | `core-test` ● |
| Unit tests | Each crate's parts in isolation | `core-test` |
| Property tests of the planner | The engine's promises hold for thousands of generated folder trees and edit sequences | `core-test`, `test-scenarios` |
| A simulated store | An in-memory backend whose abilities can be switched, and which fails on command (§7.7) | `core-test` |
| Real protocols | S3, SMB, WebDAV and SSH servers in containers on the build machine | `test-stores` |
| Google Drive | A test account, run by hand because it needs a sign-in | `test-drive` |
| Vault fixtures | Vaults made by the official apps read correctly; vaults Ferry writes are read by a second implementation | `core-test` |
| Git | Local bare repositories stand in for remotes. A test or a script that runs git gives it `-c gc.auto=0 -c maintenance.auto=false` and checks how every command ended, also in its setup (SPEC §27) | `core-test` |
| Server | Requests against the server in-process: ranges, access rules, path escapes, uploads; the standard WebDAV conformance suite | `core-test` |
| Bindings | Swift and Kotlin call the real core | `ios-test`, `android-test` |
| Apps | View logic, and interface tests of the main flows. On iOS against the simulated store; on Android `android-walk` drives any APK from outside, the signed release too, from a fresh install to a sync over the real core with the Samba container, and through a restart | `ios-test`, `android-connected-test`, `android-walk` |
| Performance | The planner at 100,000 files against the targets in SPEC §23 | `core-bench` |

● exists today. The rest arrive with the code they test.

### 13.1 The promises as tests

The nine promises of SPEC §7 are the properties the generated tests assert after every run. A scenario is one to three targets around a hub, each store with its own randomly chosen abilities, a sync's settings, and several rounds of edits on every side, all generated from a seed. A failure prints its seed; `make test-scenarios ONLY=<n>` replays that one history, printing every run. The nightly workflow runs `make test-scenarios SEED=<n>` with a fresh seed and opens an issue carrying it when it fails; the same `SEED` and `COUNT` play the same histories. A history that once failed is kept, with the cut that broke it, in `ONCE_FAILED` in `scenarios.rs`: every `cargo test` replays each at that cut, and `make test-scenarios` at every cut.

Because planning is pure (§1), most of this runs without touching a disk. The simulated store covers the rest. All of it lives in `core/crates/ferry-engine/tests`:

| File | What it holds |
|---|---|
| `plan_tables.rs` | One test for each row of each table and each rule of SPEC §6, named for its section (`spec_6_2_row_07_…`). The planner alone |
| `engine.rs` | Whole runs against simulated stores, one behaviour each, named the same way |
| `scenarios.rs` | The generated histories. After every run: P1 (every content that was there is in place, in a conflict copy or in trash), P5, P6, P7 and P8 against the stores themselves; P9 by running unapproved first (a stopped run changed nothing; a run that went ahead stayed under the threshold; a first run that went ahead raised no conflict and moved, replaced and trashed nothing that was there, and in every fifth history the sync reviews its first run and none may go ahead, SPEC §6.10); then runs until one has nothing to do, for P3 and P2. One run in each history is cut short, by an outage of one store or by killing the engine at a store call, and the end state is compared with the same history uninterrupted (P4). For short histories this is done at **every** store call of the run, three ways: killed before the call, killed after it took effect, and an outage from it on. Twice more in each history a store does what it was asked and says that it did not: silence, "not found" or "already there" (its own second request met the first), or damage, for a write, a rename, a delete, a copy or a new folder, once or from there on. Every file in a trash must be one that a list has, on its own side |
| `model.rs` | SPEC §6.2's table written a second time as a plain model over file contents, sharing no code with the planner. After every run the stores and each side's trash must hold exactly what the model says. And symmetry: a two-way sync ends the same whichever folder is called the hub |
| `bench.rs` | The measures of SPEC §23 at 100,000 files (`make core-bench`), ignored in a normal test run |

`cargo test` plays a bounded subset in seconds (60 histories, 3 cut everywhere, 400 against the model). `make test-scenarios` plays 2,000 by default in a release build; `COUNT=` or `SECONDS=` sets the length.

The engine is killed in these tests by a wrapper around the simulated store that stops answering at a chosen call, after which the engine's future is dropped and a new engine is opened over the same database and stores: what a process death leaves.

### 13.2 Local test stores

`make stores-up` starts its servers in containers (`scripts/stores/compose.yml`) on the loopback address, on high ports, with throwaway credentials that are published in that file on purpose. It needs a running Docker; data lives in named volumes and `make stores-down` deletes it.

| Server | Image | Address | What it offers |
|---|---|---|---|
| S3 | rclone `serve s3` | `http://127.0.0.1:19000` | One bucket, `ferry-test` |
| WebDAV | rclone `serve webdav` | `http://127.0.0.1:18080` | Basic sign-in |
| SMB | Samba | `127.0.0.1`, port 11445 | The share `ferry`; the same folder again read-only (`ferry-ro`) and with encryption required (`ferry-enc`); and `ferry-guest`, which admits guests |
| SMB, old | Samba held to SMB 2.1 | `127.0.0.1`, port 11446 | The `ferry` share with no encryption and the older signing, as an old NAS serves it |
| SSH | OpenSSH on Alpine, built from `scripts/stores/ssh/` | `127.0.0.1`, port 11022 | One account for each of five login shells (bash, zsh, fish, tcsh, dash), and `mosh-server`. `disks/usb` in the home folder is a second disk. |
| SSH, plain | The same, with every OpenSSH addition to SFTP switched off | port 11023 | What a server of another make may lack: no replacing in one step, no copying, no free space |
| SSH, files only | The same, with `internal-sftp` forced | port 11024 | No shell |
| SSH, full | The same, its home folder a disk of 8 MB | port 11025 | A disk that fills |
| SSH, asking | The same, asking for the password in its own words only | port 11026 | Keyboard-interactive |
| SSH, Dropbear | Dropbear in place of OpenSSH, with OpenSSH's `sftp-server` and `mosh-server` | port 11027 | What small systems use. Every SSH test runs a second time with it in the place of 11022 |
| SSH, no files | Dropbear and BusyBox from `scripts/stores/ssh-files/`, without `ls`, `stat`, `find` and `mv` | port 11028 | A terminal and no way to the files |
| SSH, file server not offered | OpenSSH on Debian with no SFTP subsystem, its `sftp-server` installed | port 11050 | The second way |
| SSH, no SFTP | The same without `sftp-server` | port 11051 | GNU's commands and `scp` |
| SSH, BusyBox | Dropbear and BusyBox with `scp` | port 11052 | The commands of a small system |
| SSH, BusyBox, bare | The same without `scp`, `stat` and `cksum` | port 11053 | No more than OpenWrt has |
| SSH, tmux | OpenSSH on Alpine with ten tmux from 2.3 to 3.6, built from `scripts/stores/ssh-tmux/` | port 11041 | An account for each tmux, and for shells and start-up files that matter to it (`accounts.sh`) |
| SSH, tmux elsewhere | Debian, tmux only in `/opt/homebrew/bin` | port 11042 | What a shell that is no login shell does not find |
| SSH, tmux without UTF-8 | The same with no UTF-8 locale | port 11043 | tmux cannot be used |

`scripts/stores/env.sh` prints their settings as `FERRY_TEST_*` exports, and the test scripts read them from it, so nothing has to be set by hand.

**The tests live with the backend**, one file for each in `core/crates/ferry-store/tests/`: `s3.rs`, `webdav.rs`, `smb.rs`, `ssh.rs`, `drive.rs`. Each backend is a cargo feature of `ferry-store` that the workspace build leaves off. Every test that needs a server is ignored in a plain `cargo test`, so `make core-test` passes with no container; the targets below switch the feature on and run them.

| Target | Runs | Needs |
|---|---|---|
| `test-stores` | `s3.rs`, `webdav.rs`, `smb.rs` and `ssh.rs` against the containers, one test at a time, and with SSH a sync through the engine and the boundary's own calls. `BACKENDS="s3 webdav"` runs some of them. A server that does not answer fails the run, naming itself, before any test starts | `make stores-up` |
| `test-smb` | `smb.rs` alone: against the two Samba containers, or against a server of your own named by `FERRY_TEST_SMB_HOST` and `FERRY_TEST_SMB_SHARE`. With a server of your own, the tests that want a read-only, encrypted or guest share or an SMB 2 server run only if their own variable is set, and say so when it is not | `make stores-up`, or a server |
| `smb-test` | The SMB backend's unit and documentation tests | Nothing |
| `test-ssh` | The same for SSH alone | `make stores-up` |
| `ssh-test` | The SSH backend's unit tests, and `ssh_faults.rs`: a computer made for the test, in the same process, that writes down everything it is told and dies before or after each single request in turn. `core-test` runs them too | Nothing |
| `drive-test` | The Drive backend against a fake Drive written for the purpose (`tests/drive/`): no account and no network | Nothing |
| `test-drive` | `drive.rs` against a real test account, by hand, after `make drive-login`. With no client or no sign-in it tests nothing and says so loudly, naming what is missing (§13.4) | A Desktop-type Google client and a sign-in (SPEC §8.5) |
| `test-git` | `ferry-git` against Gitea over HTTPS, in a container with a certificate it signed itself: the pinned and the untrusted certificate, a wrong token, sync, conflict and the way out, a push in pieces, shallow and deepened | `make git-stores-up` |
| `test-git-scenarios` | Two devices with random edits, syncs and killed processes, checked with the real `git`: nothing committed or edited is lost and no history on the server is replaced. `core-test` runs four; `SCENARIOS=20` runs more and `SEED=` repeats one | `git` |
| `test-git-live` | One anonymous clone of a small public repository from GitHub | The internet |

No container stands in for Google Drive: none exists. Its fake is in the test suite, and the real service is `make test-drive`.

They are conveniences, not the measure of compatibility. rclone's S3 server is a small subset of S3, its WebDAV server offers Basic sign-in and not Digest, and Samba is one SMB server among several. ROADMAP §2 lists the real services each backend must also be proven against, starting with the home NAS for SMB.

### 13.3 Vault tests

- **Published vectors** for every primitive as Ferry uses it: RFC 3394 (key wrap), RFC 7914 (scrypt), RFC 5297 and the 147 Wycheproof AES-SIV vectors (names), RFC 7515 and RFC 4231 (the settings token), NIST SP 800-38A (AES-CTR).
- **Fixture vaults made by the official Cryptomator command-line tool** are checked into `core/fixtures/vaults/` with a published test password, one per cipher. They cover long names, deep trees, an empty file, files of one byte, one chunk less one, exactly one chunk, one chunk and one, two chunks and several, an empty folder, and names in several scripts. Each has a note saying which tool and version made it and when, and a manifest of sizes and SHA-256 hashes. `core/fixtures/vaults/make-official.sh` makes them (`make vault-fixtures`). The tool has no option for the older cipher, so for that fixture the script re-signs the settings with OpenSSL, never with Ferry, and the official tool then writes every file; the fixture's note says so. Fixtures from the desktop, iOS and Android apps are still to be added by a person.
- **Each fixture is read and compared** with its manifest: every path, every size as listed and as read, every hash, and ranged reads against slices.
- **The official tool reads what Ferry writes** (`make vault-official`, ignored without the tool): Ferry creates a vault with each cipher and fills it; the official tool opens it with the password, lists exactly those names in every folder and returns exactly those bytes; it then adds, overwrites and deletes; and Ferry reads the result. This is the half of V-10 a machine can run.
- **A second implementation written by someone else is not in place.** The plan was the `oxcrypt` crate as a test-only dependency. It is not on crates.io and `deny.toml` refuses git sources (SPEC §27), so using it is a decision for `deny.toml`, not something a test may arrange around.
- **The store layer passes the store conformance suite** (§7.7) over the simulated store, with both ciphers, over a store without empty folders, and over a store with no abilities but writing. A model test applies random runs of writes, folder creations, deletes and renames to a vault and to a plain store and requires the same answers and the same tree, with no encrypted file left over.
- **Damage is typed.** A flipped bit anywhere in a header or chunk, swapped or repeated chunks, a chunk or header from another file, a cut inside a chunk, appended bytes, a changed or moved encrypted name, a wrong `name.c9s`, a damaged folder pointer, settings signed with other keys: each is `Corrupt`, and no byte that failed to authenticate is ever returned. A wrong password is `Auth`; another format is `Unsupported`.
- **Interruptions.** Each multi-step change (create a folder, rename or delete a long name, delete a folder) is run with every one of its inner calls failed in turn; after each, the entry is whole or invisible, and the change can be done again.
- The manual gate before phase 3 ships: the official desktop, iOS and Android apps open and modify a vault Ferry wrote, and Ferry reads the result (⚠ V-10).

### 13.4 Tests that cannot run

A test that needs something absent (a container, a sign-in, a device) **skips loudly**, naming what is missing. It never passes quietly. Fixtures in git are synthetic or made for the purpose; nothing from a user's real data is ever committed (SPEC §25).

### 13.5 The iOS tests, divided

One simulator runs the whole iOS suite in over an hour, a hosted runner in over two. So the suite can be divided into **shards**, each a simulator of its own running at the same time as the others, over one build (`scripts/ios/shards.sh`, `shards.py`).

| Where | How |
|---|---|
| One Mac | `make ios-test SHARDS=2`. The default is 1, one simulator, as before. Two is the most the script allows, and it waits while its simulators would make more than three booted on the Mac. Three shards were tried on 2026-12-28 on 14 cores and 24 GB with other work going on: the load average passed 400 and 5 GB of swap was in use |
| CI | `ios-test-plan` builds, divides and packs on one runner; `ios-test-shard SHARD=<k>` runs on a runner for each shard; `ios-test-merge` adds up. ⚠ Not yet run in CI |

- **The list of tests is the build's own** (`xcodebuild -enumerate-tests`), never kept by hand. A new class is in a shard without anyone adding it.
- **The unit is a class**, longest first, each to the shard with the least to do, by the seconds in `scripts/ios/test-durations.tsv` (`make ios-test-durations` renews it from the last whole sharded run). A class with no time there is given a guess, never left out.
- **What passes is the list, not a number.** The run fails unless every listed test ran exactly once: a test that never ran, a shard that ran nothing or left no report, and a name in `ONLY` that matches nothing are each failures, by name.
- **Classes that use the test stores (§13.2) stay in one shard**, because those servers are the Mac's and not the simulator's. They are found by reading the test sources for the stores' ports.
- **Every shard's simulator is made for it and deleted when it ends**, also when it fails or is interrupted. No other simulator is touched.

---

## 14. Dependencies

The chosen parts. Versions were checked on 2026-12-22 (git2 on 2026-12-28), and the rows for what is built were read against `core/Cargo.toml` on 2026-12-24. A dependency is added to `core/Cargo.toml` when the code that needs it lands, not before, and every addition must pass `make core-deny` and `make core-audit`. So the rows for what is not built yet are choices and not dependencies: `rcgen` and `dav-server` (phase 6) are in no manifest today, and neither is `oxcrypt` (§13.3).

| Concern | Choice | Licence |
|---|---|---|
| Bindings | UniFFI 0.33 | MPL-2.0 |
| Async runtime | Tokio | MIT |
| S3 | Apache OpenDAL 0.60, taken as its parts (`opendal-core`, the S3 service, the `reqwest` transport, the Tokio executor) and not through the `opendal` facade (§7.4) | Apache-2.0 |
| WebDAV and Google Drive clients | Ferry's own (§7.6, §7.5) on `reqwest` 0.13, with `quick-xml` 0.42 for WebDAV | MIT or Apache-2.0; `quick-xml` MIT |
| Zip archives | `zip` 9 with DEFLATE only, through `flate2`'s pure-Rust backend (SPEC §9.1) | MIT; `flate2` MIT or Apache-2.0 |
| SMB | `smb2` 0.44 | MIT or Apache-2.0 |
| SSH | `russh` 0.67, with `aws-lc-rs`, and `russh-sftp` 4 for SFTP version 3 (§7.10) | Apache-2.0 |
| Vault primitives | RustCrypto crates | MIT or Apache-2.0 |
| Vault second opinion (tests only) | `oxcrypt` | MPL-2.0 |
| Git | `git2` 0.22 over libgit2, vendored, without TLS or SSH (§7.9) | MIT or Apache-2.0; libgit2 GPLv2 with linking exception |
| GitHub | None: plain REST over the client of §7.8, which is why (§7.9). `octocrab` was the plan | |
| Web server | `hyper` 1 with `hyper-util`, `http` and `http-body`, used directly: the loopback player (SPEC §9.5) speaks HTTP/1.1 through them. They are the versions `reqwest` already brings, so the core carries one HTTP stack. No router framework: `axum` was the first plan and was not taken, because the addresses of SPEC §12.2 are a handful of fixed prefixes | MIT; `http` MIT or Apache-2.0 |
| TLS and certificates | `rustls` 0.23, `rcgen` 0.14 | Apache-2.0, MIT or ISC |
| WebDAV server | `dav-server` 0.12 | Apache-2.0 |
| Configuration backup | `age` 0.13 without its default features, in `ferry-backup` alone. It brings 45 crates, most of them for the languages of its error messages, which Ferry does not show. Taken all the same: SPEC §14.5 has the cryptography come from a maintained library, and this is the one for the format | MIT or Apache-2.0 |
| Database | SQLite | Public domain |
| iOS editor | Runestone 0.5.2, pinned exactly in `apple/project.yml`; it brings tree-sitter 0.20.9 | MIT |
| iOS editor's grammars | TreeSitterLanguages 0.1.10, pinned exactly: Bash, C, C++, CSS, Go, HTML, Java, JavaScript, JSON, Markdown, Python, Rust, Swift, TOML, TypeScript, YAML. SQL and Ruby are left out for their size (25 MB and 14 MB of generated source) | MIT, each grammar checked; some highlighting queries come from nvim-treesitter, Apache-2.0 |
| iOS terminal | SwiftTerm 1.99.8, pinned exactly | MIT |
| Android background work | WorkManager 2.12.0 | Apache-2.0 |
| Android sound and video | Media3 1.11.2, `exoplayer` and `ui`, over the core's loopback player | Apache-2.0 |
| Android editor, not in the app yet | Sora Editor | LGPL 2.1 (SPEC §22.2) |

**Swift packages** are the same kind of decision as crates: a name, an exact version (`exactVersion` in `apple/project.yml`, never a range), a licence and a reason, in the table above. The three there are the only ones. Runestone was chosen over writing an editor because line numbers, a gutter, structural colouring and a find bar over a five-megabyte file are a year of work that already exists under MIT; it is used through one file (`Features/Editor/CodeTextView.swift`), and the languages through another (`EditorLanguages.swift`), so replacing it touches two files. SwiftTerm was chosen for the same reason: escape sequences, wide letters, selection, input methods and hardware keyboards are years of work. Tried on 2027-01-01 before it was taken, in a small app built for release: 3.4 MB without symbols, 1.3 MB compressed; 64 MB of colored text taken in at 440 MB a second in the simulator, 306 with a second terminal open beside it, the main thread held up 7 ms at most, 44 with two; memory 32 MB before and 44 after with 10,000 lines kept; it links public frameworks only, and nothing in its source reaches for a private one. It is used through two files (`Features/Terminal/TerminalSurface.swift`, `TerminalModel.swift`). Its package runs a build plug-in, which reads its own git state and writes two Swift files; `scripts/ios/common.sh` allows plug-ins, and Xcode asks once. Its clipboard protocols (OSC 52 and kitty's) are refused or asked about by Ferry (SPEC §16.2). Their notices ship in the app (`Resources/Acknowledgements.txt`, shown in About), and `make ios-release-check` fails if they are missing: a package added to `project.yml` adds its notice there. The crates' notices do not ship yet.

**The notices ship in the app.** Most of these licences ask that their text go wherever the binary goes, and the app links some 250 crates. `make ios-notices` (`scripts/ios/notices.sh`, run before every build of the app) has cargo-about read `core/Cargo.lock` for exactly what `ferry-ffi` links on the two iOS targets, without build or development dependencies, and writes `apple/Ferry/Resources/CoreAcknowledgements.json`: each crate with its version, the licence chosen where it offered several, where its source is, and its licence's text, each distinct text once. The file is generated and not in git. [`core/about.toml`](core/about.toml) says which licences may appear, MIT first where a crate offers a choice; it must list exactly what `deny.toml` allows, and the script fails when the two differ, so a licence is still decided in one place. The script also fails on a crate with no text, an empty text, a licence of the GPL family, or an MPL-2.0 crate with no source address: MPL-2.0 (UniFFI's runtime) asks that whoever receives the binary be told where the source is, and the screen says so beside the link. Settings, About, Acknowledgements shows them, one row a crate, searchable by name or licence, after the hand-written notices of the two Swift packages. `make ios-release-check` refuses a bundle without the file or with a half-made one (SPEC §19.8). The Android app will need the same file from the same script.

**On Android** `scripts/android/notices.sh` does the same before every build, into `android/build/notices`, which Gradle packs. The crates come from the same generator and `core/about.toml`, with Android's targets instead of iOS's, because the two apps link different ones. The Kotlin and Java libraries come from Gradle's own list of what the release build holds (`:app:libraryList`) and each one's POM: Apache-2.0 is taken where it is offered, a notice inside the library is passed on, and any other licence stops the build. Two things no list mentions are named in `scripts/android/notices.py`: libffi, which JNA's native part contains, and the Material Symbols.

Nothing in the list is GPL without an exception, so the project can take any licence; it takes Apache-2.0 (D-11). The policy is in SPEC §14.5 and is enforced by [`deny.toml`](deny.toml): a licence is allowed by being listed, so a new one is a decision someone makes on purpose.

**Build risks carried by dependencies**

| Risk | Mitigation |
|---|---|
| Pure-Rust SMB is unproven on phones | `smb2` builds for iOS and passes every test against Samba (§7.3); it has still to run on a phone against the NAS (⚠ V-01). The `smb` crate was tried and ruled out, so the fallback is libsmb2, behind the same interface |
| One young library carries SMB | Everything Ferry needs of it is pinned by tests that run against a real server (`make test-smb`), so an upgrade that changes behaviour fails loudly |
| `russh` changes its interface between releases, and its answers blur a refusal and a broken line | One folder touches it (`backend/ssh/`), and `make ssh-test` and `make test-ssh` pin what Ferry needs of it |
| libgit2 with TLS is awkward to cross-compile | HTTPS only at first; solved: libgit2 is built without TLS and its HTTP goes over the core's client (§7.9) |
| UniFFI changes between releases | Pin the version; keep the boundary small |

---

## 15. The daemon and the terminal screen

What they do is SPEC §28. This is how they are built. Nothing here blocks the phone apps, and **nothing in the core knows that it runs in a daemon**. The crates below join the table of §4, and its test, in the commit that creates each.

### 15.1 The shape

```mermaid
flowchart LR
    subgraph one["ferry, as the daemon"]
        cmds[commands] --> core[ferry-ffi: Core]
        sched[schedule, watchers, sleep] --> core
        conf[setup file] <--> core
    end
    term["ferry <command>"] <-->|socket| cmds
    tui["ferry: the screen"] <-->|socket| cmds
```

| Crate | Responsibility | May depend on |
|---|---|---|
| `ferry-wire` | The messages on the socket, their framing, the socket itself, the calling side. No core types | (nothing in the workspace) |
| `ferry-config` | `ferry.toml`: reading, checking, changing single lines, and turning it into calls on the core | `ferry-ffi` |
| `ferry-daemon` | The lock, the socket's server, watchers, the clock, services, running syncs by themselves, the state that the screen shows | `ferry-ffi`, `ferry-wire` |
| `ferry-tui` | The screen. It sees the daemon and nothing else | `ferry-wire` |
| `ferry-cli` | The program: its commands, and which of the above runs | All four, and `ferry-ffi` |

**`ferry-tui` cannot depend on `ferry-ffi`.** That is the same rule as for the phone apps, made stricter: the screen cannot decide anything, because it cannot reach anything that decides.

### 15.2 A command in the daemon is the same code

A command today is a function over `App`, which has the core, the output and the way to ask for a password. In the daemon it is *the same function* with an `App` whose core is the daemon's and whose output and questions go over the socket. What differs is behind one trait, `Caller` (`ferry-cli/src/caller.rs`): this process's terminal, or one at the other end of the socket. So there is no second list of operations to keep up to date, and a new command works through the daemon on the day it is written.

What that asks of the commands, and a test holds them to:

- they write only through `Out`, ask only through `prompt`, and read standard input, the environment and the folder only through `App`; never `println!`, `std::env::current_dir`, `std::env::var` or `std::process::exit`. `ferry-cli/tests/command_rules.rs` reads their files and refuses these;
- a relative path is resolved against the caller's folder by `App::at`, and is still shown as it was typed;
- they can be dropped at any `await`. That is how Ctrl-C, a caller that has gone and a daemon that stops end a command, alone and in the daemon alike. Dropping a handle of the core does not cancel its work, so a command waits for work with `App::ended`, which does, and the command ends once the work has wound down. The same test refuses a bare `.wait().await`;
- a sync run is let go on when its terminal closes: `App::goes_on`.

Each command has a thread of its own in the daemon, with the stack that a main thread has: commands are not `Send`, and they may block on a question. At most 64 run at once and the next wait.

**Finding the daemon.** The lock file, `ferry.lock`, is never deleted. The lock is the system's, on the open file; what is written in the file only tells others who has it, and where its socket is. So a command finds the daemon whatever its own `XDG_RUNTIME_DIR` says, and believes nothing until the daemon has answered: a name left behind by one that was killed costs one refused connection. A command that is about to work alone and finds that a daemon got the lock first is given to that daemon, unless it has already read some of its input.

### 15.3 The messages

Frames with a length in front and JSON inside, over a Unix socket in `$XDG_RUNTIME_DIR/ferry/`, or in `run/` of the data folder where there is none, or in `/tmp/ferry-<user>/` when that path is too long for a socket (macOS allows 103 bytes). The folder is 0700, the socket 0600, and both ends ask the system which user is at the other: the daemon so that nobody else gives it commands, `ferry` so that nobody else is told a password.

| From `ferry` | From the daemon |
|---|---|
| `hello` version, and which protocol | `hello` the same, or `other_version`; `refused` and why |
| `run` arguments, folder, whether it is a terminal, the `FERRY_…` variables with `HOME`, `XDG_CONFIG_HOME` and `XDG_DATA_HOME` | `started`, then `out` and `err` bytes, and at the end `exit` with the status |
| `input` bytes | `want` so many bytes of standard input |
| `answer` | `ask` a question whose answer is not shown |
| `opened` | `open` an address in the browser of whoever asked |
| `stop`: Ctrl-C | |
| `watch` | `state` all of it once, and then each part that changed |
| `shutdown` | `stopping`; the connection closes when the process has ended |
| `browse` a folder, for choosing one (step 4) | `entries` |

- **The screen does things with `run`**, as a shell would, and learns with `watch`. It has no message of its own for changing anything. That is what makes SPEC §28.1's second rule true by construction.
- `state` is small, whole, and made from the core's events and the same records that `--json` prints. A screen that falls behind is sent the newest state, not every one between: a slow terminal never slows the daemon.
- A frame is at most 1 MiB, and a longer one is refused by its length alone. Output is cut into frames of 256 KiB and waits for the reader, except a line of progress, which is dropped when it cannot go at once.
- **Standard input is asked for and never sent ahead.** `while read line; do ferry …; done` gives its input to the loop, and a `ferry` that had read ahead would end it after one line.
- **`started` is said before anything is done.** A command whose daemon goes away before that can be given again without harm.
- **`hello`, `other_version` and `shutdown` keep their form for ever**, so that any `ferry` can stop any daemon. Everything else may change with every version, because both ends are then the same one.

### 15.4 The setup file and the database

The database stays what the core works from. `ferry-config` compares the file with it and makes the difference true through the same calls the apps use (`add_sync`, `update_sync`, `add_sync_target`, …), in an order that never leaves a sync with a connection that has gone.

- **One `Keeper` for a process** has the file, and one change of the setup happens at a time. `follow` makes a changed file true. A command that changes the setup calls `App::changes_setup` before its first change and `App::record` after the last; what differs between the two looks at the database is written into the file, and nothing else. So a command needs no code for the file, and a new setting needs a line in `ferry-config` alone.
- **Nothing in `ferry-config` removes** a sync, a connection or a vault: no such call is in it. What the file no longer has is set aside. Therefore no damage to the file can, either. It does call two that let go of something, and neither touches a file: `remove_sync_target` for a folder that a right file no longer lists in a sync (what was remembered of that pair goes, so that it would begin again with a first run), and `remove_location` for a folder without a name of its own that nothing uses any more.
- **Mistakes before the first call.** Everything that reading can find is checked first, and then nothing is applied. What only doing can find (a server that is away) holds up that entry alone. A process that ends part-way leaves a mark, and the same comparison finishes the job at the next start: making a difference true is the kind of work that can be repeated.
- **`setup.json` in the data folder** has the last good text, that mark, what is set aside and what waits. If it is lost, the file counts as one this computer has never seen, and waits for a yes.
- **Identity.** Each table in the database has its name in the file. A rename is recognised as SPEC §28.4 says. Anything in doubt is set aside and added, because that is safe: a first run deletes nothing.
- **A folder in the file is a location of its own**, here (`~/x`) and in a connection (`name:path`), so that the checks on a location's top folder (SPEC §6.9, SPEC §6.19) apply to exactly that folder. Its name is what the file writes, which no name of a person's can be. A folder in a vault or in a named location is a folder of a sync (SPEC §6.21).
- **`toml_edit` keeps comments and order.** After each edit the new text is read again and must say exactly what was meant, or it is not written.
- **Export and import** (SPEC §13): `ferry-backup` has one field for the text of the file, `setup_file`, which the apps pass over; `Core::write_backup_of_computer` and `BackupFile::setup_file` are for this tool alone and not exported to them. `ferry-config/src/carry.rs` says which entries the core's half does not have, and writes the chosen ones here through the same comparison as any other change. A folder that is not picked yet stays out of the file, and nothing tidies away one that something inside it uses.
- **Watching.** `notify` watches the file's folder and is a hint; the daemon looks at the file once a minute anyway.

### 15.5 Parts that differ by system

Each is a trait in `ferry-daemon` with one file for each system, and a stand-in for tests:

| | Mac | Linux, WSL2 | Windows, later |
|---|---|---|---|
| Starting by itself | launchd | systemd | A service |
| Watching | FSEvents | inotify; a timer on network and Windows folders | `ReadDirectoryChangesW` |
| Secrets | Keychain | Secret Service, systemd credentials, a file | Credential Manager |
| Socket | Unix | Unix | A named pipe |
| Power, network, sleep | IOKit, SystemConfiguration | `/sys/class/power_supply`, netlink; a jump of the clock for sleep | |

`unsafe` stays forbidden in all of these crates; what needs it comes from a library.

Built so far is `ferry-daemon/src/system.rs`, with two traits. `Watching` watches folders, and knows beforehand which it cannot: by the kind of drive, from Linux's list of mounts or the Mac's "local" flag. `Circumstances` asks the system's own programs for power and the Wi-Fi name (`pmset`, `ipconfig`, `iwgetid`, `/sys/class/power_supply`), once a minute and only while a sync has a condition that needs the answer.

**Starting by itself** is `ferry-daemon/src/service.rs`: one file of the user's (a plist, or a unit) and a few calls of `launchctl`, or of `systemctl` and `loginctl`, found through `PATH`. In the tests scripts with those names stand in `PATH`'s only folder, so that no test touches the system's own. The file holds the data folder it is for, and whether `install` turned lingering on; nothing else remembers that Ferry is installed. A daemon learns who started it from `FERRY_DAEMON_STARTED_BY`. Only one that systemd started puts its socket into `XDG_RUNTIME_DIR`: the system deletes that folder when the user has logged out, and a daemon started by hand lives on.

**Secrets** are `Secrets` in `ferry-cli/src/secrets.rs`, the one store the core is given. Behind it is the place, which `ferry secrets move` changes while the core runs. `systemd-creds` is called by the daemon itself and not through the unit (`LoadCredentialEncrypted=`), which Debian 13's systemd refuses for a user's service.

### 15.6 Libraries

| | For | Licence |
|---|---|---|
| `ratatui` with `crossterm` | The screen | MIT |
| `notify` 9 | Watching folders. Version 8 cannot leave out openings on Linux (SPEC §27) | CC0-1.0, already allowed in `deny.toml` |
| `toml_edit` | The setup file | MIT or Apache-2.0 |
| `secret-service` 6, with `zbus` 6 | The Linux keyring, on Linux only. Its own cryptography, so no C library | MIT or Apache-2.0; `zbus` MIT |

ptyro, another program by Ferry's owner, is the model for how this should feel: a daemon that owns the work, a screen that attaches to it, a command for everything. Its behaviour is the example; the code here is Ferry's own.

### 15.7 Testing

- **The daemon** is run for real, in a folder of its own, against the simulated store and the containers of §13.2. A test kills it at random moments and starts it again: the end state is the same (P4).
- **Two at once:** many commands from many processes at the same moment, with a daemon and without. Never two holders of the lock, never a lost command.
- **The setup file:** generated files and generated edits. After each, the database says what the file says; a file with a mistake changes nothing; comments stay byte for byte. Random damage never removes a sync.
- **Every command, both ways:** the tool's own test suite runs twice, once alone and once through a daemon, and must print the same.
- **The screen** is drawn into memory and compared with saved pictures in text, at 80×24 and 200×60, in colour and without. Another set drives the real program through a pseudo-terminal.
- **Services** are tested where they exist: launchd on the Mac; systemd in a container; WSL2 by hand and by script on the Windows PC.
- **Clock and sleep** come from a stand-in; no test waits for a real minute.

### 15.8 Syncs that run by themselves

The core decides what is due, and the daemon only when to ask. Three parts of `ferry-daemon`, and one of the core:

- **`by_itself.rs`** is one loop. It looks when an event of the core says that something changed, when the next run or the end of a pause is due, and at least once a minute. A look asks `due_syncs` and starts up to three, none with a folder that a run under way has. The engine holds to the last rule by itself too, also for a folder within another.
- **Sleep and a clock that is set** are seen the same way: the clock and the time that the computer was awake (`Instant` stands still while it sleeps) no longer differ by the same amount. Then the folders and the distance from UTC are looked at, and what waited for a server is tried at once.
- **`folders.rs`** has the watched folders. It owns the watcher on a thread of its own, because a drive may hang, and gathers what it is told for 200 ms. Lost events, and more than 20,000 names at once, become "anything may have changed", which starts a run. The limit was 400 until a first run of 400 files was seen to start a second one. Once a minute it looks whether each folder is there and still the same one, by device and inode: a watch on a disk that was pulled out tells nothing of the one that came in its place. A folder that is not there is reported to the core (`Core::note_away`), and its syncs rest.
- **`ferry-ffi/src/by_itself.rs`** is what only a computer needs of the core: reports by path, pauses, and `why`. Nothing in it is exported to the apps. `Core::note_reported` waits until the sync's own run has ended and then asks the engine whether each path is as that run left it (`Engine::is_as_left`). That is why a run does not start the next one, without a list of its own writes and without a time in which changes are ignored.
- **The setup file is read before the first run.** What it no longer has does not run once more.
- **Vaults.** A vault that a command opened is locked when the last command ends, unless a sync is running; then when that has ended. One that `ferry vault unlock` opened is *held* (`Vaults` in `ferry-cli/src/within.rs`): it is left open, and its password stays in memory, wiped when dropped, for a command that must open it another way (`--skip-unreadable`) and to open it again afterwards. The event that a vault was locked drops it, whoever locked it. A sync that waits for a vault is started once when that vault can be opened.
- **Repositories** use the same loop and the same watched folders. `Core::note_reported` also tells the repository at that location, which waits until it has been quiet and then asks git whether there is work; that question, not a list of paths, is what keeps git's own writes from starting a run. A look at every repository costs a `git status` each, so the daemon asks for one only at the start, after a change of the setup, after sleep and when a disk comes back. In the database `schedule` holds one trigger when an app wrote it and a list when a computer did; the apps are shown the first.

### 15.9 The screen

`ferry-tui` is a library of one call, `open(host)`. `Host` is what it needs of the program around it: where a daemon listens, a command as the daemon wants it, starting a daemon, a browser.

- **It knows how the syncs are from `Watch`**, and everything else from what a command prints with `--json`, asked for when a tab needs it, after something was done, and every ten seconds. There is no message for the screen alone, so a script can see and do all that the screen can. Where the screen needed something that no command gave, the command was added (`ferry config set`, `ferry sync stop`, `ferry ls ~/folder`).
- **`app.rs` is the whole behaviour and does nothing.** Keys and news go in; what is to be done (`Do`) comes out, and `lib.rs` does it. So the tests press keys and read pictures without a terminal, a clock or a daemon. `view.rs` draws and decides nothing.
- **One list of actions for each place** feeds the keys, the foot, the page of keys and the list of all commands, which therefore cannot disagree. A test holds that no key has two meanings and that none is one that moves.
- **A form is a list of fields and one function that makes a command from them.** It sends only what differs from what was there. What the setup file would say, and what is wrong with it, is the daemon's answer to the same command with `--check`. The defaults in the forms are compared with the real ones by a test in `ferry-cli`, the only place that may know both.
- **Names of files are untrusted text:** `words::clean` takes out what would move the cursor or turn the direction of writing.

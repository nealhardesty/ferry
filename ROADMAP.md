# Ferry: roadmap

The source of truth for what does not exist yet. Read it before proposing new work.

[SPEC.md](SPEC.md) says what Ferry does and [ARCHITECTURE.md](ARCHITECTURE.md) how it is built. This document says in what order, what proves each step is finished, what is still unknown, and what is parked. Section numbers are stable and cited as `ROADMAP §3`.

No dates are attached. This is a personal project and the order matters more than the calendar.

## Contents

1. [Where things stand](#1-where-things-stand) · 2. [The phases](#2-the-phases) · 3. [Open questions](#3-open-questions) · 4. [Requested for later](#4-requested-for-later) · 5. [Ideas](#5-ideas) · 6. [Deferred from 1.0](#6-deferred-from-10) · 7. [Not planned](#7-not-planned) · 8. [How the backlog is kept](#8-how-the-backlog-is-kept) · 9. [Loose ends](#9-loose-ends)

---

## 1. Where things stand

**Phase 0 is done. Phases 1 and 2 are built on the `phase-1` branch, and three builds are on TestFlight: 0.1.0 (135) of 2026-12-23, 0.2.0 (171) of 2026-12-24 and 0.3.0 (203) of 2026-12-24, the first with every phase 2 item built. CI passed on the whole tree for the first time on 2026-12-25. Phase 3 is built on the `phase-3` branch and is on TestFlight as 0.4.0 (256) of 2026-12-26: the version numbers beside the phases below were plans, and releases have run one ahead of them since 0.3.0 completed phase 2. Its gate, a week of nightly syncs on a real phone, is not yet met. The work since, a simpler setup, is on `master` and on TestFlight as 0.6.0 (332) of 2026-12-28. Phase 4 has begun: see `android/` below.** The core (stores, database, vault layer, sync engine, file operations, loopback player, API, command-line tool) and the app's screens (setup, Browse, viewers, editor, Transfers, Syncs, Conflicts, sync trash) exist and pass their tests on a Mac and in the simulator. Nothing has run on a physical phone, and no backend has met a real service: each handoff in `docs/handoff/` says exactly what was and was not proven. The unticked lines of phase 2 below are what is still being finished.

| Exists | State |
|---|---|
| The four documents, CONTRIBUTING.md and AGENTS.md | Written from the design proposal of 2026-12-22 |
| The Makefile and every target named in ARCHITECTURE §11.3 | Real where the tree allows; the rest fail, naming their phase |
| `make setup`, `make doctor` | Working on macOS. Written for Linux, not yet run there outside CI |
| The Rust workspace: nine crates with the dependency graph of ARCHITECTURE §4 | `ferry-store` (device folders, SMB, S3, WebDAV, Google Drive, the simulated store), `ferry-db`, `ferry-vault`, `ferry-ops`, `ferry-serve` (loopback player), `ferry-ffi` and `ferry-cli` are built and tested. `ferry-engine` is built and tested (planner, apply, conflicts, guards, filters, several targets); `ferry-git` is empty |
| The `ferry` command (SPEC §24.6) | Connections, locations, vaults (create, unlock, write), file commands, `play-url`. `ferry sync` plans, runs, approves, resolves conflicts and restores from trash; `save`, `import`, `errors` |
| Versioning: `VERSION`, `bump-*`, `version-sync`, `changelog`, `release` | Working. No release has been tagged |
| CI: lint, test, licence and vulnerability checks; release, nightly and TestFlight-refresh workflows | The core jobs run. Platform jobs switch on when their project appears |
| Local test stores (`make stores-up`) | Running: rclone S3, rclone WebDAV and two Samba servers. `make test-stores` passes against them |
| `apple/` | An XcodeGen project, the app shell, `ios-*` targets. The app, with 457 unit and interface tests passing in the simulator. `make ios-release` archives, exports and uploads with the App Store Connect key; `make ios-status` shows what Apple holds |
| `android/` | An app over the real core, since 2026-12-28: browsing and file operations, SMB, WebDAV and S3 connections, New Sync, syncing while Ferry is closed, review, conflicts, trash, skipped folders, vaults, viewers for images, PDF, text, sound and video, and a sidebar on wide windows (0.9.0). Google Drive, Git and GitHub are written and in no release yet. Proven in emulators with Android 12 and 17 only (`make android-walk`). `docs/handoff/android.md` says what does not exist |

```mermaid
flowchart LR
    p0["<b>0 · Scaffolding</b><br/>build, documents<br/><i>done</i>"]:::done --> p1["<b>1 · Engine on the desk</b><br/>0.1.0"]
    p1 --> p2["<b>2 · iPhone and iPad app</b><br/>0.2.0"]
    p2 --> p3["<b>3 · Unattended sync</b><br/>0.3.0"]:::key
    p3 --> p4["<b>4 · Android app</b><br/>0.4.0"]
    p4 --> p5["<b>5 · Git and GitHub</b><br/>0.5.0"]
    p5 --> p6["<b>6 · Version 1.0</b><br/>1.0.0"]
    classDef done fill:#e8f5e9,stroke:#2e7d32,color:#1b5e20
    classDef key stroke-width:3px
```

---

## 2. The phases

Six phases, and version 1.0 is the end of phase 6. **Each phase ends at a gate. The next phase does not start until the gate is met.** Anything learned during a phase that is not needed for its gate goes to the backlog (§8), not into the phase.

A phase is finished when its gate is met, its open questions (§3) are settled and recorded in SPEC §27, `make check` passes, and its version is tagged.

### Phase 1 · Engine on the desk · 0.1.0

> **Gate: sync tests pass on all stores, and Ferry opens a real vault.**

Phase 1 builds no app, on purpose. The engine, the SMB client and vault reading are the three riskiest parts, and all three can be proven from a laptop with fast tests before any interface exists. Ships as source only.

**It opens with two short spikes on a real iPhone**, because their answers could change the design:

- [x] **Spike: the Rust core called from Swift.** A UniFFI async function over Tokio, inside a minimal iOS app. Measure memory. Brings `make bindings-swift` to life. Settles V-02. *Done in the simulator, 2026-12-22: 25 MB footprint with the core running. Not measured on a device.*
- [x] **Spike: each SMB client talking to the home NAS**, locally and over Tailscale, from the phone. `smb2` first, then `smb`. Try guest sign-in. Read stable IDs. Settles V-01 and V-17. *Done against Samba in a container, 2026-12-22: `smb2` chosen, `smb` ruled out (ARCHITECTURE §7.3). The NAS, the phone and Tailscale are still to do: `make test-smb`.*

Then, roughly in this order:

- [x] `ferry-store`: the interface, the `Entry` record, abilities, and the **simulated store** with switchable abilities and failure injection (ARCHITECTURE §7.7)
- [x] The four layers: name rules, concurrency limit, retry, timeout (ARCHITECTURE §6.4)
- [x] `ferry-db`: the schema for syncs, pairs, snapshots, runs, conflicts, trash and exclusions, with migrations
- [x] **The planner**, as a pure function, with property tests asserting P1 to P9 (SPEC §7). `make test-scenarios` and `make core-bench` come to life
- [x] Applying a plan: temporary names, verification, the journal, resumption (SPEC §6.6)
- [x] Conflicts with keep-both and the standing rules; per-sync trash with 30-day retention
- [x] Guards, preview, first-run behaviour, identity markers, the space check
- [x] Filters (`.gitignore` syntax, `.ferryignore`) and exclusions, engine side
- [x] Several targets per sync: hub and spokes, with the one extra pass
- [x] Backend: device folders
- [x] Backend: S3 through OpenDAL. Settles V-04
- [x] Backend: SMB, on whichever client the spike chose
- [x] Backend: Google Drive, written against Drive's API, listing in full. Needs a Google client ID first (D-10). Settles V-03. `make test-drive` comes to life *Built and tested against a fake Drive only; `make test-drive` has never met Google, so V-03 stays open.*
- [x] `ferry-vault`: unlock, list, read, read a range, write, rename, delete and create, both ciphers, long names. Fixture vaults from the official command-line tool in `core/fixtures/`; fixtures from the official apps need a person
- [x] `ferry-cli`: `sync plan`, `sync run`, `ls`, `connection`, `vault create`, `vault unlock` and every file command through an unlocked vault; secrets from the desktop keyring or environment variables
- [x] `make test-stores` against the containers; `make stores-up` proven on a running Docker

**Each backend must also be proven against a real service**, not only a container:

| Backend | Container (`make stores-up`) | Real service |
|---|---|---|
| SMB | Samba | The home NAS, on the local network and over Tailscale |
| S3 | rclone `serve s3` (a small subset of S3) | At least one of Backblaze B2, Cloudflare R2, Wasabi or AWS |
| Google Drive | None exists | A test Google account, by hand |

Open questions to settle: V-01, V-02, V-03, V-04, V-17.

### Phase 2 · iPhone and iPad app · 0.2.0

> **Gate: it replaces Documents for everyday use.**

The first TestFlight build. The app is useful to its owner at the end of this phase.

- [x] The Xcode project, `make xcframework`, and the `ios-*` targets; the TestFlight pipeline end to end
- [x] Browse: Favourites, Locations, recent folders; the folder screen with its path bar
- [x] Views: list and icons. View and sort remembered per folder
- [x] Hidden files: one switch per location, on by default
- [x] Add Connection, with servers found by Bonjour offered first *The system's local-network prompt has not been seen (V-25).*
- [x] Viewers through the registry: Quick Look, rendered Markdown, sandboxed HTML, highlighted source
- [x] The editor (Runestone): text, Markdown, HTML and code
- [x] `ferry-ops`: the transfer queue, copy, move, delete, zip browse, extract and compress, name search
- [x] The loopback player in `ferry-serve`, so remote video and audio seek without downloading *No real player has used it yet.*
- [x] Favourites and recents; settings; the configurable interface (theme, accent, default view)
- [x] **iCloud Drive** as a Swift backend: Ferry's own folder, the picked rest, placeholders, Download Now and Remove Download *Built on both sides: the core's cloud store and the app's service (coordinated access, change notices, download, evict, kept-back versions). Proven only against a pretend drive; it has never met a signed-in account, so V-24 stays open. iCloud's conflict versions come out as conflict copies beside the file, not in the Conflicts inbox.*
- [x] Syncs screen, New Sync with its three questions, sync detail, plan preview, run detail
- [x] One-tap **Keep on This Device** and **Keep in Sync**; **Don't Sync This** with placeholders that open the source
- [x] Triggers: manual and on open
- [x] The target picker's three choices, with "Syncs in background" and "Syncs when open" labels (SPEC §19.6)
- [x] Local thumbnails from the system service; Drive's own thumbnails *Drive's own were tried against the fake Drive only; the size suffix on its thumbnail address is from documentation (V-03).*
- [x] Welcome; the handbook's first pages; string catalogues from the first commit
- [x] The states every list handles (SPEC §16.4), and wording by SPEC §22.4

Before this phase: an Apple Developer Program membership, and Xcode with the iOS 27 SDK (SPEC §27).

Open questions to settle: V-05, V-06, V-18.

### Phase 3 · Unattended sync · 0.3.0

> **Gate: a week of nightly syncs with no manual run.**
>
> *Not yet met: it needs a real phone and a real week. Diagnostics › Background Runs is where to look each morning; docs/handoff/ios-unattended.md has the checklist.*

This is the phase the product exists for.

- [x] Background processing and refresh tasks; "what is due, run it until the deadline" in the core *Built; run only in simulators and from tests. No background task has been granted by iOS on a phone (V-07).*
- [x] System transfer sessions for S3 and Drive (ARCHITECTURE §9.4) *Built for plain files; proven against the local S3 server with an ordinary session only (V-32). Files inside a vault are not handed over.*
- [x] Continued processing for Sync Now, with a Live Activity *Built; the Live Activity was seen in the simulator. Whether a run continues after leaving the app is unproven (V-33).*
- [x] **Shortcuts actions** (SPEC §21.1), with Run Sync as a long-running action; the nightly sync guide *Built, with the guide at docs/guides/nightly-sync-ios.md; never run from the Shortcuts app on a phone.*
- [x] Scheduled and on-change triggers; conditions: named Wi-Fi, charging, Tailscale, Low Power Mode *Built.*
- [x] Honest status: Waiting with the named condition, Overdue with Run Now, notifications (SPEC §21.4) *Built.*
- [x] The Conflicts inbox with side-by-side versions and a line comparison; the Trash screen; Issues *Built.*
- [x] Drive's change feed, so a no-change run is nearly free *Built against the fake Drive only (V-31).*
- [x] ~~Vault writing and creating~~ moved forward to phases 1 and 2 at the owner's request (2026-12-22). What stays here is the round trip with the official apps (V-10)
- [x] ~~WebDAV as a remote~~ built early, in phase 1, as a direct client (ARCHITECTURE §7.6)
- [x] Tailscale awareness: detection, the mark in Browse, home and away addresses, "Tailscale is off" *Built, except the mark for which of two addresses is in use.*
- [x] App lock: biometrics, passcode fallback, the Ferry PIN *Built; Face ID on hardware unproven (V-28).*
- [x] The share extension, through the inbox in the app group container *Built; never opened from another app's share sheet (V-29).*
- [x] Tree and slideshow views *Built.*

Open questions to settle: V-07, V-08, V-09, V-10.

### Phase 4 · Android app · 0.4.0

> **Gate: both phones run the same syncs from one configuration.**

The first APK on GitHub Releases. Designs are already settled by the iOS app.

- [x] The Gradle project, `make bindings-kotlin`, `make android-libs`, and the `android-*` targets
- [ ] The Compose app at feature parity with the iOS app, differing only where SPEC §20.5 says
- [x] All Files Access; scheduled sync to any folder through WorkManager; the foreground sync service. In deep sleep a schedule waits for Android's next maintenance window
- [x] Battery-optimisation exemption, asked once and explained
- [x] Ferry's own viewers: images, PDF, text, sound and video
- [ ] The editor (Sora Editor), and viewers for Markdown, HTML and archives
- [ ] Two panes on Android tablets **and** on iPad
- [ ] **Configuration export**: built for iPhone, iPad and the command line (§4.8); Android is left. QR import from another phone (SPEC §13) is not built
- [ ] The automation receiver for Tasker and similar apps
- [ ] The release key, generated once and stored offline and in CI; `make android-release` and `android-verify`
- [ ] Registration with Google's limited-distribution account (D-18)
- [x] The APK's certificate fingerprint published in the README

Before this phase: a JDK, the Android NDK r28 or later (`make doctor` lists both).

Open questions to settle: V-11, V-12.

### Phase 5 · Git and GitHub · 0.5.0

> **Gate: clone, edit, push and open a pull request from a phone.**

- [x] **First: libgit2 built with HTTPS for both platforms.** Before any feature work
- [x] Clone (with a shallow option), fetch, pull, push; branches; stage, commit, history, diffs
- [x] The one-button Sync, which never forces (SPEC §11.2)
- [x] Auto-sync per repository, on the sync trigger system
- [x] A working copy as the hub or target of an ordinary sync
- [x] GitHub: device sign-in, list and clone repositories, list, read and create pull requests
- [x] Git marks in Browse, in the same slots as sync marks

Built on 2026-12-29 in the core and the iPhone and iPad app, for 0.8.0; Android has its Git and GitHub screens since the same day, in no release yet (`docs/handoff/android.md`). Tested against local Git servers and a stand-in for GitHub: **the gate is not met until it has been used with GitHub itself on a phone.** `docs/handoff/git-core.md` has the known limits. The OAuth app exists; its client ID is compiled in.

Open question left from V-13: the same build on Linux, which GitHub's checks will show.

### Phase 6 · Version 1.0 · 1.0.0

> **Gate: a tagged release, installed on all four device types** (iPhone, iPad, Android phone, Android tablet).

- [ ] Web shares over HTTPS: listings, sites, the entry page, zip download, the upload drop area
- [ ] The WebDAV server over the same shares
- [ ] Ferry's certificate authority, its export as a profile, an imported certificate
- [ ] The Sharing screen; the Serving screen on iOS; the server service on Android
- [ ] Remote thumbnails from the preview stored inside JPEG and HEIC files
- [ ] Widgets: small, medium, Lock Screen
- [ ] The handbook complete; embellishments, with their one switch
- [ ] Polish, documentation, and the decision whether to list publicly on either store. If so: revisit export compliance (SPEC §19.7) and the full Google developer account (D-18)

Open questions to settle: V-14, V-15, V-16.

### Where every requested feature lands

| Feature | Phase |
|---|---|
| Sync to configurable targets, several per sync | 1 |
| Two-way sync with conflict handling | 1 engine, 3 inbox |
| Leave folders and files out of a sync, with placeholders | 1 engine, 2 interface |
| SMB · S3 push and pull · Google Drive | 1 |
| Cryptomator vaults | 1 read, write and create in the core and the command-line tool; 2 in the app |
| Per-sync trash · preview before a run · command-line build | 1 |
| iPhone and iPad app · file viewing · text, HTML, Markdown and code editing | 2 |
| Hidden files · favourites and recents · list and icon views | 2 |
| iCloud Drive · zip · search by name · finding servers on the network | 2 |
| One-tap Keep on This Device | 2 |
| Fast thumbnails | 2 local, 6 remote |
| Configurable interface · in-app handbook | 2 onwards |
| Unattended and nightly sync · Shortcuts actions | 3 |
| WebDAV as a remote · Tailscale awareness · home and away addresses | 3 |
| App lock · tree and slideshow views · on-change trigger · share extension | 3 |
| Android phone and tablet app · two-pane view | 4 |
| Configuration export and QR import | 4 |
| Git: clone, branch, edit, push · one-button up and down · GitHub pull requests | 5 |
| WebDAV server · web shares · zip download and upload drop area | 6 |
| Widgets | 6 |
| SMB server · Ferry on a computer (§4.4) · Files app location · Photos | Later (§4, §5) |

---

## 3. Open questions

The design was checked against documentation. These points can only be settled by running code on a device, or were not found in a primary source. Each is marked `⚠ V-nn` where it appears in SPEC.md and ARCHITECTURE.md, and is assigned to the phase that needs the answer first.

**When one is settled:** tick it here with the date, remove its mark where it appears, and write what was learned in SPEC §27. If the answer changes the design, change SPEC.md in the same commit.

| | Question | Why it matters | Phase | Settled |
|---|---|---|---|---|
| **V-01** | Does `smb2` build and run on iOS and Android, against the home server, on the local network and over Tailscale? Does guest sign-in work? | Neither SMB library reports phone use. This is the first spike | 1 | **Partly**, 2026-12-22. Yes: it builds for iOS and the simulator and checks for Android; against Samba in a container it passes the conformance suite and guest sign-in works. Not yet: running on a phone, the home server, Tailscale, an Android build with the NDK. Checklist in `docs/handoff/smb.md` |
| **V-02** | Does a UniFFI async core with Tokio behave inside an iOS app, and how much memory does it use? | Extensions have small limits; Apple engineers cite 20 MB for a File Provider extension | 1 | **Partly**, 2026-12-22. It runs in the simulator at 25 MB with the core started. Not measured on a device or inside an extension |
| **V-03** | Does Google sign-in work with a user-supplied iOS-type client and a callback scheme set at run time? With an Android-type client and the custom scheme enabled? Does Drive's thumbnail address take the `=s<N>` size suffix as documented? | One open-source app's guide and Google's own post disagree about the Android step | 1 | |
| **V-04** | What key does rclone use for modified time in S3 metadata? | Ferry should write the same one | 1 | 2026-12-22. `mtime`, as decimal seconds; proven both ways against rclone (SPEC §8.4) |
| **V-05** | Do bookmarks for picked folders, external drives and the iCloud Drive root survive restarts and background runs? | Decides which folders can sync unattended | 2 | |
| **V-06** | Can an individual developer account add other people as internal testers? Does upload with only an API key work? | Affects who can receive TestFlight builds, and CI | 2 | |
| **V-07** | How often does iOS actually grant the background processing task? | Sets honest expectations for nightly sync | 3 | |
| **V-08** | What can a Shortcuts-triggered run finish? A background App Intent gets about 30 seconds on iOS 26; the long-running form needs iOS 27 | Shortcuts is the dependable nightly route only if this works | 3 | |
| **V-09** | Can the Wi-Fi name be read during a background run on each platform? | The named-network condition depends on it | 3 | |
| **V-10** | Do the official Cryptomator apps open and modify a vault Ferry wrote? | Vault writing ships in phase 2 with the unaudited notice; this confirms it. The command-line half passes (SPEC §10.7); the apps need a person | 2 | |
| **V-11** | Do file-change notices work on Android shared storage with All Files Access? | On-change sync on Android | 4 | |
| **V-12** | Are the Rust libraries 16 KB aligned in the final APK? | Required by newer devices | 4 | |
| **V-13** | Does libgit2 build with HTTPS for both platforms? | First task of the git phase | 5 | Yes, 2026-12-29: built without TLS, its HTTP carried by the core's own client (ARCHITECTURE §7.9), for iPhone, the simulator, both Android architectures and the Mac. Not yet built on Linux |
| **V-14** | Is the server reachable over Tailscale on iOS? Does an iPhone answer to a `.local` name? Are the standard ports usable? | Addresses shown on the Sharing screen | 6 | |
| **V-15** | Do Windows and macOS mount a WebDAV share using Ferry's certificate authority? | The advice given for mounting | 6 | |
| **V-16** | Can the preview image be pulled from JPEG and HEIC files with a short ranged read, using the chosen library? | Remote thumbnails | 6 | |
| **V-17** | Is an SMB file's index number plus the volume serial number a stable ID on the servers Ferry meets? | Rename detection and exclusions that follow a rename on SMB | 1 | **Partly**, 2026-12-22. On Samba, yes: it holds across rename, move, overwrite, reconnection and a second client, and IDs are reused after a delete (SPEC §27). Not yet read from the home server or any other |
| **V-18** | Are dotfiles listed inside picked folders owned by other apps on iOS? | Show Hidden Files outside Ferry's own storage | 2 | |
| **V-19** | Does the loopback player recover after iOS suspends its socket, and does AVPlayer seek through it against a slow store? | Remote video on the phone (SPEC §9.5) | 2 | |
| **V-20** | Does the "already copied" rule of the transfer queue hold against a real S3 bucket's clock, and is browsing a zip in place over SMB or S3 fast enough to offer? | Resuming a copy to S3; remote zips (SPEC §9.7) | 2 | |
| **V-21** | Does key-driven automatic signing work on a CI runner with an empty keychain, and do GitHub's runners carry Xcode 27? | Releases from CI rather than from the owner's Mac (ARCHITECTURE §12) | 2 | |
| **V-22** | Does a vault answer every one of several listings asked at once just after it is unlocked? The app serialises listings per vault because the core did not (2 failures in 6 runs without, 0 in 8 with) | Browsing a vault on iPad's two panes (SPEC §10) | 2 | 2026-12-23. Yes, after a fix: a vault listing held one of the connection's request slots while asking the same connection about each entry. 300 rounds pass without the app's gate, which is removed (ARCHITECTURE §6.4) |
| **V-23** | Can the Runestone editor be used with VoiceOver, and does dragging several rows onto another app deliver every file on a device? | The editor and drag-out for people who rely on them (SPEC §22.2) | 2 | |
| **V-24** | Does Ferry's iCloud folder behave on a signed-in account: placeholders (stand-in files or dataless ones), Download Now, Remove Download, a coordinated read waiting for a download, both change watchers firing, kept-back versions, and a sync whose side is in it? Nothing in the core or the app has met a real account | iCloud Drive as a location (SPEC §8) | 2 | |
| **V-25** | Does the local-network prompt appear once, with Ferry's words, when Add Connection looks for servers, and does discovery work after Allow? | Servers offered first in Add Connection | 2 | |
| **V-26** | Why could simulator processes not open files on the external disk from 2026-12-23, so that the test runner hung until the package frameworks were moved to the internal disk? | `make ios-test` on a checkout kept on an external disk (SPEC §27) | 2 | |
| **V-27** | Why did the app stop answering once, on 2026-12-24, after a text file inside a vault was opened at the end of a full simulator run (`testAVaultIsASyncTarget`)? It did not recur in two further full runs nor in 16 repetitions of the vault flows; no sample of the process was taken | Opening a file through a vault after a sync (SPEC §10) | 2 | |
| **V-28** | Is a Ferry PIN checked by the app (a scrypt record in the Keychain), not the core, strong enough: is the record unreadable while the device is locked, and does the system's biometric prompt fall back to the PIN as built? | App lock (SPEC §14.3) | 3 | |
| **V-29** | Does Save to Ferry work as an extension: opened from another app's share sheet, loading large items within the extension's memory, and filed by the app on its next activation? Filing on a background wake is not built | The share extension (SPEC §21.6) | 3 | |
| **V-30** | Does automatic signing register the extension's App ID and assign the app group to it, so that a signed build of both targets shares the container? | The first signed archive with the extension | 3 | Half settled 2026-12-26: signing through the account in Xcode registered both extensions and Apple validated 0.4.0 (256); the API key was refused for the two new targets ("Authentication failed"), so CI's release has not been shown to sign them. The shared container on a device is unseen |
| **V-31** | Does Drive's change feed, against Google itself, report every change promptly and completely enough for the rules of SPEC §6.23? | A no-change run that is nearly free | 3 | |
| **V-32** | Does a background transfer session carry the core's prepared requests as given (headers, a 412 on a taken name, Drive's session upload), and does a Drive download token outlive the system's delay? | System transfers (SPEC §15.5) | 3 | |
| **V-33** | Does a continued processing task keep a Sync Now going after the app is left, does iOS show its own progress beside the Live Activity, and does an activity started by a Shortcuts action in the background appear? | Sync Now that finishes (SPEC §19) | 3 | |
| **V-34** | Do file presenters report changes made by Files and other apps promptly enough for on-change triggers, and does a notification's Run Now get the 25 seconds asked for? | On-change triggers and notification actions | 3 | |
| **V-35** | Does `tailscale://` open the Tailscale app with no query declaration? | The "Tailscale is off" button (SPEC §8.8) | 3 | |
| **V-36** | Do the Google setup wizard's steps and console addresses match what Google shows a real account, in both paths (only my own Drive; more than one account), and does sign-in with the resulting client work? | The Set Up Google Drive wizard (SPEC §8) | 3 | |
| **V-37** | Does `shareddocuments://` open the Files app at Ferry's folder on a device as it does in the simulator, and does On My iPhone › Ferry show there and in other apps' pickers? | Show in Files; where synced files are (SPEC §19.6) | 3 | |
| **V-38** | Is a hidden SMB share (`C$`) that the account can open listed at the top of all shares, marked hidden, on a real server? Proven against simulated shares only | All of a server's shares (SPEC §8.11) | 3 | |
| **V-39** | When a share is removed from a server while in use, is it reopened by itself while the other shares carry on over the one connection? Only the status mapping is tested | All of a server's shares (SPEC §8.11) | 3 | |
| **V-40** | Does a server that will not list its shares answer `store.permission.shares_not_listed`, with a named share still working? Proven against simulated shares only | One share on a server that hides its list (SPEC §8.11) | 3 | |
| **V-41** | Does a NAS keep SMB file numbers and the volume serial across a restart and a firmware update? If not, a sync asks whether its folder is the same after each | A sync's folders are known by their ID (SPEC §6.19) | 3 | |
| **V-42** | Does iCloud Drive keep a folder's file number when it is evicted and fetched again, and does a device folder's hold on iOS across an app update or a restore? | A sync's folders are known by their ID (SPEC §6.19) | 3 | |
| **V-43** | What does the system answer, on a device, when another app's folder is picked: the app's name, its folder's, or nothing useful? Never seen, not even on the simulator, where no simulated touch opened such a folder | Picked folders are named for their app (SPEC §19.6) | 3 | |
| **V-44** | Can the top of On My iPhone (or iPad) be chosen in the system's picker on a device, and what does it hold? On the simulator it can, and it does not hold the apps' folders shown there | Use All of On My iPhone (SPEC §19.6) | 3 | |
| **V-45** | Can the top of iCloud Drive be chosen in the system's picker on a device, and does the picker open where Ferry points it? | Use All of iCloud Drive (SPEC §19.6) | 3 | |
| **V-46** | Does Ferry work on a real Android phone, on a tablet, and on Android 12 to 16? It has run only in an emulator with Android 17 | The Android app | 4 | |
| **V-47** | Does the Android sign-in work against Google: an Android-type client with "Enable custom URI scheme" on, coming back to `com.roadwaffle.ferry:/oauth2redirect`? Can a project in Personal mode hold a second client beside the iPhone's? Do the wizard's Android steps match the console? Everything so far met only a stand-in for Google | Google Drive on Android (SPEC §8.5) | 4 | |
| **V-48** | How do *other people's* Android phones get Google Drive, when Google registers Ferry's package name and certificate in one project only? The ways, with sources: `docs/handoff/android-drive.md` | Google Drive on Android for anyone but the first to register (SPEC §8.5) | 4 | |
| **V-49** | Why did shared storage on Android once say that a repository was not there? Seen once, in a unit test on `/sdcard`. Not seen again in three runs of that test, nor by probes of `HEAD`, `refs/`, `objects/` and `config` while each was replaced and while real git worked beside them. The probes used `stat` and `read`; libgit2 may ask in another way. The log now says which part was missing | Unattended syncs of repositories (SPEC §11.2) | 4 | |
| **V-50** | Do SSH, mosh and tmux work from a real phone: on a mobile network, over IPv6, through sleep and a change of network? Is a terminal over tmux back by itself after iOS stopped Ferry for an hour, and how soon? And with servers other than the two tried in containers, OpenSSH 10.0 on Alpine and Dropbear 2025.88: a Raspberry Pi, a NAS, OpenWrt, a Mac, Windows? | Files and terminals over SSH (§4.7, SPEC §8.12) | §4.7 | |
| **V-51** | Can a launch agent on macOS read Desktop, Documents, iCloud Drive and other disks once the person has allowed it, does that outlast an update of the program, and can Ferry tell "not allowed" from "empty"? What does reading a file do that iCloud has not downloaded? | The daemon on a Mac (SPEC §28.3) | §4.4, step 5 | |
| **V-52** | Does a daemon keep a WSL2 system running after the last terminal closes, and come back after Windows restarts, with systemd and without? | The daemon in WSL2 (SPEC §28.3) | §4.4, step 5 | |
| **V-53** | From which systemd on can a user's service encrypt and decrypt credentials without root, and do Ubuntu LTS and Debian stable have it? | Secrets on a server (SPEC §28.5) | §4.4, step 5 | |
| **V-54** | Does Google's sign-in for a Desktop-type client work when the browser is on another computer and the address it ends at is pasted back? | Google Drive on a server (SPEC §28.5) | §4.4, step 6 | |
| **V-55** | Can a computer go on using a Google sign-in made on an iPhone, with the iPhone's client ID? | Copying a setup from the phone (SPEC §28.11) | After §4.4 | |
| **V-56** | Can an app on iOS or Android learn which computers a tailnet has: from the Tailscale app, or from Tailscale's web interface with a key that can only read? | Finding Tailscale computers on a phone (§4.9) | §4.9 | |
| **V-57** | Is a backup written and restored on a real iPhone and a real Android phone, with the Keychain and the Keystore: how long does a passphrase take there, and does the system allow the 128 MB it needs in the background? Measured on a Mac only | Backups (SPEC §13) | §4.8 | |
| **V-58** | Can another kind of device go on using a Google sign-in restored from a backup, with the client ID it was made with? | Restoring accounts (SPEC §13) | §4.8 | |

Lower-stakes claims that block nothing are listed in SPEC §26.

---

## 4. Requested for later

Asked for by the owner, after 1.0.

| Item | Size | Depends on |
|---|---|---|
| Skip single files while making a sync, and show folder sizes there | Small | New Sync switches whole folders off (SPEC §6.15). A file can be skipped once the sync exists, or by a pattern in `.syncignore` |
| Photos, basic support | Medium on iOS; nothing on Android | The Swift backend pattern used for iCloud Drive (ARCHITECTURE §7.2) |
| SMB server | Large | A foreground-only experiment; the Rust server library maturing |
| Integrations: secrets from a password manager, S3 presets, instant SMB changes, Git over SSH, finding Tailscale computers (§4.9) | Small to medium each | In §4.9, for each |
| Ferry on a computer: a daemon and a terminal screen for Mac, Linux and WSL2 (§4.4) | Large | Nothing. Begun on 2027-01-01, not after 1.0 |
| Vault passwords from a password manager (§4.3) | Small | A website domain the owner controls |
| A PDF reader for reading, not only for a look (§4.6) | Medium on iOS, large on Android | On iPhone and iPad built: the reader in 0.11.0, Continue Reading, Show as Text, Read Aloud, Recognize Text and the rest in 0.12.0 (SPEC §22.10). On Android the reader is built, the second part is not (`docs/handoff/parity.md`) |
| A computer over SSH: files, syncs, a terminal, mosh (§4.7) | Large | Nothing. Built in 0.13.0 for iPhone and iPad; Android has the core and owes its screens |
| A backup of Ferry's configuration, kept in a folder (§4.8) | Small | **Built for iPhone and iPad**, for the version after 0.13.1. Joined with the setup file of the command line (§4.4). Android is left |
| No marker file on a sync's folders (§4.5) | Medium | Nothing. Decided by the owner on 2026-12-28; high priority, being built now, not after 1.0 |

### 4.1 Photos: outline

"Basic" is taken to mean four things.

1. **Browse** the photo library as a read-only location: albums as folders, items as files under their original names.
2. **Back up**: an add-only sync from the library, or one album, to any location.
3. **Save** an image or video from Ferry into Photos.
4. **Import** chosen photos into a folder.

| Platform | How |
|---|---|
| iOS and iPadOS | The photo library is not a folder. It is reached through the system's photo framework with the user's permission, which the user may limit to chosen photos. This is a second Swift backend behind the storage interface, like iCloud Drive. Items 3 and 4 are small and need no access to the library: saving needs only add permission, and the system's photo picker runs outside the app |
| Android | Photos are ordinary files in the camera folder. With All Files Access, an add-only sync of that folder works from version 0.4 with nothing extra |

Questions to settle when it is scheduled: whether a backup takes the original, the edited version or both; how a Live Photo's two files are named; whether photos held only in iCloud are downloaded for backup. Editing, people and shared albums are out of scope.

### 4.2 SMB server: outline

Feasible only as a foreground experiment. Two apps ship one on iOS today. A young Rust crate, [smb-server](https://github.com/paltaio/rust-smb-server), exists with pluggable storage. The evidence on using the standard port 445 on iOS conflicts: Apple engineers say the restriction does not apply on devices, while a shipping app says the port is unavailable and uses 4455. Nothing else in the design depends on it.

### 4.3 Vault passwords from a password manager: outline

Asked for on 2026-12-28. Today a vault's password saved by hand in 1Password or Apple Passwords is not offered on Ferry's unlock screen: on iPhone and iPad a password manager matches an item to an app through a website domain the app declares, and Ferry declares none.

1. **A domain for Ferry.** The app declares it (the associated-domains entitlement, `webcredentials:`), and the website publishes the small file that names the app. That file holds the Apple team ID; it lives on the website, never in this repository (SPEC §25).
2. **The vault's name as the user name.** A read-only user-name field beside the password on the unlock screen, so each vault is its own item and the right one is offered.
3. **New-password marks on the screen that makes a vault**, so the manager offers to generate the password and save it.
4. Unlocking with Face ID stays the everyday way; the manager is the backup and the way onto a second device.

Steps 2 and 3 can be built without the domain and help a little alone; the suggestions become automatic only with it. Waits for the owner to have a domain.

### 4.4 Ferry on a computer: the daemon and the terminal screen: outline

Asked for on 2026-12-28 as an app for each desktop. **Changed by the owner on 2027-01-01** (SPEC D-21): no desktop apps. Instead one terminal program for Mac, Linux and WSL2, with a daemon that syncs by itself and a screen to set it up. What it does is SPEC §28, how it is built ARCHITECTURE §15. Work on it began the same day, beside 0.13.0.

| Step | Result | Done when |
|---|---|---|
| **1 · One owner** ✓ | The lock on the data folder; the daemon in the foreground; every command carried out by it, the same as alone | The tool's tests pass both ways; the test with many processes finds no second holder |
| **2 · The setup file** ✓ | `ferry.toml`, read, checked, changed by commands, followed when it changes | The generated edits pass; no damage to the file removes a sync |
| **3 · By itself**: built, the owner's day is to come | Watching, schedules, sleep, pause, `ferry status`, `ferry why` | A folder's change reaches a server in under ten seconds; a day on the owner's Mac with no attention |
| **4 · The screen**: built, to be tried by the owner | All six tabs, the forms, the first five minutes | Everything of SPEC §28.9 without leaving it, at 80×24 |
| **5 · Keeps running**: built, Mac and WSL2 to be tried | `ferry daemon install` on Mac, Linux and WSL2; the places for secrets | It is there again after a restart on each of the three (V-51 to V-53) |
| **6 · Vaults and Git**: built, Google to be tried | `unlock`, `[repository]`, Drive without a browser | A server keeps an encrypted copy in a bucket through a restart (V-54) |
| **7 · To install**: built, nothing published | Homebrew, an install script, downloads for Mac and Linux on both processors, with checksums | A new computer syncs five minutes after the first command |

Steps 1 and 2 were finished on 2027-01-01 on branch `daemon` (`docs/handoff/daemon.md`), tried on a Mac and in a Linux container, not yet in WSL2. Step 3 was built the same day and tried on a Mac and in a Linux container: WSL2 and the owner's day are to come. Step 4 followed, tried on a Mac only. Step 5 was built on 2027-01-02 and tried with a real systemd in a container (Debian 13), a restart and a keyring included; on a Mac only with a stand-in for `launchctl`, in WSL2 not at all. Steps 1 to 5 are the first version that can be used. Step 6 was built the same day and tried on a Mac against git's own server and a stand-in for Google; V-54 needs a real sign-in. Everything is built on the Mac; WSL2 is tried on the Windows PC (`docs/handoff/two-machines.md`).

**Afterwards, in this order if at all:** the export from and to the phone on the screen's first page (the commands are built, SPEC §28.11; V-55 is open); the integrations of §4.9; native Windows.

### 4.5 No marker file on a sync's folders: outline

Decided by the owner on 2026-12-28: Ferry writes no file of its own at the top of a sync's folders, and the code keeps no trace of ever having done so.

1. **Where the store gives a folder a reliable stable ID** (SMB, Google Drive, a folder on the device, iCloud Drive), the database keeps that ID and compares it before each run.
2. **Where it does not** (WebDAV, S3), a side has no identity mark; a missing top folder still stops the run, and the guard against mass deletion carries the rest.
3. A marker left on a folder by an earlier build is an ordinary hidden file from then on: Ferry neither reads nor removes it.

The cost, accepted: an ID belongs to the disk, so after a server is moved to new disks or a share is restored from a backup, Ferry asks once whether this is the same folder. This changes the engine's guard against data loss: the scenario suite is extended before it ships.

---

### 4.6 PDF reader: outline

Asked for on 2026-12-29: "I intend to use this to read PDFs on the fly." Until then iOS showed a PDF in one scroll (PDFKit, not
Quick Look as this page said), and
Android draws its pages in one long list, without zoom, search or links. Both act the same afterwards (SPEC §16.1).

1. **Layouts**, asked for by the owner: continuous scroll as now; one page at a time, turned by a swipe; two pages side
   by side; two pages with the title page alone, so that a book's left and right pages stand as printed. Chosen from
   the viewer's menu. An upright phone may show one page where two would be too small to read, and two again on its side.
2. **Remembered for each file**: the layout and the page, so that a book opens where it was left. In the app's own
   database, never in a file beside the PDF (SPEC §17.5).
   The owner welcomed the additions 2 to 6 on 2026-12-29.
3. **Getting about**: search in the text, the table of contents, a strip of page pictures, go to a page, links inside
   the document, "Page 12 of 240".
4. **Reading comfort**: zoom kept from page to page, a tap that hides the bars, dark pages, margins cut off, the screen
   kept awake, right-to-left page order.
5. **A PDF with a password** asks for it. Android cannot open one today.
6. **Bookmarks**, kept by Ferry. The file is never changed: editing and annotating PDFs stays out (§7).

| Platform | How |
|---|---|
| iOS and iPadOS | Built, in 0.11.0 and 0.12.0; the behavior is SPEC §22.10. The system's PDFKit. `PDFView` has all four layouts (`displayMode`, `displaysAsBook`, `usePageViewController`), search, outline, thumbnails and passwords. Turning two pages by a swipe works, with care (SPEC §27, 2026-12-30) |
| Android | The system's renderer draws pages only. Layouts and page pictures can be built on it. Text search, links and passwords need newer system interfaces or Google's `androidx.pdf`, which was in alpha in July 2026. First a trial: what works on Android 12 |

Order: layouts and the remembered page first, on both; then search and contents; then the rest.

### 4.7 A computer over SSH (SFTP): outline

Asked for on 2026-12-30: "if we can ssh to something, we should be able to view its files as a local location. And sync
from SSH basically (like rsync)."

**Built on 2027-01-01 for 0.13.0: the core, and iPhone and iPad.** Files, syncs, keys, the terminal and mosh, as in
SPEC §8.12. On Android the core is there and the code knows the new cases; the form and the terminal are owed (`docs/handoff/parity.md`).
Proven against OpenSSH and Dropbear in containers and in simulators only, not with a real phone or a real server at home (V-50).
Left for later: points 5 and 6, jump hosts, agent forwarding, hardware keys, saved commands. How it was done:
`docs/handoff/ssh.md`, `ssh-mosh.md` and `ios-ssh.md`. What follows is the outline it was built from.

One more store behind the interface every other server uses (ARCHITECTURE §5). Browse, viewers, copying, syncs, vaults and
both apps then have it without work of their own; what is new is the store, the sign-in and one form in Add Location.

1. **Signing in:** a password; a private key, imported or made by Ferry, whose public half the person copies to the
   server; a key with a passphrase. Keys are kept as passwords are (SPEC §25).
2. **Whose computer it is:** the server's fingerprint is shown and confirmed once, and a changed one stops everything
   until the person has decided, as with a certificate of one's own (SPEC §8.7).
3. **Files:** listing, reading from any place in a file, writing beside the file and renaming into place, times, free
   room. What the server offers beyond the common part (a rename that replaces, copying on the server) is asked for,
   never assumed.
4. **Syncs** like those with any other server, with the same guards. SFTP gives a file no lasting number, so a rename
   made on the server is recognized by content or is a deletion and a new file; and it tells of no changes, so Ferry looks.
5. **Later, by itself: only the changed parts of a large file,** which is what rsync is known for. The first version sends
   a changed file whole. rsync's own program is GPL and is not linked; a way of our own needs a program on the server.
6. **Perhaps with it:** Git over SSH (below) on the same connection and keys, without more C libraries.

It uses `russh` and `russh-sftp` (both Apache-2.0). Not tried: speed on a slow line. OpenDAL, which ARCHITECTURE §7 names for SFTP, has no sign-in by password there according to its documents. Out of the first version: jump hosts, agent forwarding, hardware keys.
Tests: an OpenSSH server in a container, with a changed host key, a cut line and a full disk.

**A terminal on that computer,** asked for on the same day: "the ability to truly ssh (terminal) into a remote ssh host if
we already have it set up as a location. Can be simple for now." After files work, since it uses the same connection,
key and fingerprint: Open Terminal in the location's menu, and Open Terminal Here in a folder's.

- **Not written by us.** iPhone and iPad: SwiftTerm (MIT), which SSH apps for iOS use. Android: ConnectBot's `termlib`
  (Apache-2.0, a Compose view over libvterm). Termux's app is GPL and is not used. Neither has been tried in Ferry;
  each new dependency passes the licence rule first. The core carries the bytes; each app draws them.
- **Simple at first:** one session in a pane, with a row of keys a phone's keyboard lacks (Esc, Tab, Control, arrows),
  copy and paste, text size, light and dark.
- **iOS ends the connection** soon after Ferry is left; the screen says so and offers to connect again. What must go on
  belongs in `tmux` on the server. Android can keep it with a notification.
- **What is typed or shown is never logged or kept.** A server that allows files only says no to a terminal, in words.
- Later: several sessions, saved commands.
- **Then mosh,** asked for with it: the session lives on while the phone sleeps or changes from Wi-Fi to mobile data, which
  is just what iOS breaks in plain SSH. The server needs `mosh-server` and an open UDP port; without them Ferry uses SSH.
  **Written by us, in the core, for both platforms:** the owner's word of 2026-12-30. mosh and the Rust clients looked at
  are GPL-3, which Ferry does not link.
  - *Nobody who writes it reads the source of mosh or of a client made from it,* agents included. Allowed: the published
    paper, the RFCs (AES-OCB is RFC 7253), and what a real `mosh-server` in a container sends to a session of our own,
    whose key we have. What was learned, and from where, is written down as it is learned.
  - *First a study, before any screen:* connect to an unchanged `mosh-server`, type a line, read the answer. The paper
    gives the ideas and may not give the exact bytes; if watching a server does not give them either, we stop there.
  - *Then* sleep and a change of network, lost and doubled packets, a resized window. Showing what is typed before the
    server answers comes last: it is the subtle part, and mosh is useful without it.

### 4.8 A backup of the configuration in a folder: outline

Asked for by the owner on 2026-12-31: what took work to set up, the Google client ID first of all, is to outlast a lost
phone or a deleted app.

- **What it holds:** the export of SPEC §13, one file: connections, locations, syncs, favorites, settings, and the Google
  client ID by name, which the list there does not mention yet.
- **Where:** a folder the person picks once: in iCloud Drive, on a server, or any other location of Ferry's.
- **When:** by itself after a change, at most once a day, and Back Up Now. The last few copies stay. Settings says when the
  last one was made, and when one failed.
- **Passwords, sign-ins and SSH keys** are the person's choice, and so is the passphrase: two switches, *Include Passwords*
  and *Protect with a Passphrase*, both on to begin with. **The passphrase can be skipped with the passwords still in the
  file** (the owner, 2027-01-01). Then one line by the switch says what that means: anyone who can open the file can use
  them. It is said there, and not asked again. Without the passwords, the file names what will be asked for, each SSH key
  included, so that nobody counts on a copy that is not there. The client ID is not a secret and is always in it.
- **Back again:** Restore from a Backup on the welcome screens and in Settings: pick the file, see what it holds, choose.
  Syncs come back switched off, and their first run is a first run, which deletes nothing (SPEC §7).
- **Order:** the client ID, connections and settings first; it is the smallest part that saves the most work.
- **The passphrase** is typed twice when the backup is set up. With one, the whole file is encrypted (SPEC §13). The device
  keeps it with its other secrets, so that the copies made by themselves can be encrypted. Ferry says plainly that without
  it nobody can open the file, and that it belongs in a password manager too.
- **Built:** the core's half, and `ferry config export` and `import` (SPEC §13, `docs/handoff/config-backup.md`), and on
  iPhone and iPad the screens, the folder and the copies made by themselves (`docs/handoff/ios-backup.md`). Not built: the same on
  Android, and the QR code of SPEC §13.1.
- **A client ID belongs to one kind of device.** The file keeps each under its kind (iPhone and iPad, Android, computer).
  Restoring uses the one that fits, and passes the others on in the next backup, so that none is lost on the way.
- **When it is built:** first after 0.13.0, beside the daemon (§4.4), decided by the owner on 2027-01-01. The core's half,
  writing and reading the export, comes first; the daemon uses the same for copying a setup (SPEC §28.11).

### 4.9 Integrations: outline

Asked for by the owner on 2027-01-01. In the order they are to be built.

| | What | How | Where | Size |
|---|---|---|---|---|
| 1 | **Secrets from a password manager** | The setup file names a command (`op read …`, `bw get …`, `pass show …`) for a connection's secret or a vault's password. Ferry runs it when it needs the secret, and keeps nothing. Not the same as §4.3, which is about filling in passwords on a phone | Computers only: a phone app cannot run a command | Small |
| 2 | **S3 presets** | New Connection offers Amazon S3, Backblaze B2, Cloudflare R2, Wasabi, MinIO and Other, and asks only what that service needs. The address and the way buckets are addressed follow from it. Each is tried against the real service before its name is listed as tested | Phones and computers | Small |
| 3 | **Instant changes from SMB servers** | The server tells Ferry when a folder changes (SMB2 CHANGE_NOTIFY), and the sync runs after its usual quiet time. A notice is a hint: every run still compares everything, and the timer stays for servers that send none | The daemon; on a phone only while Ferry is open | Small to medium |
| 4 | **Git over SSH** | A second transport for libgit2 beside Ferry's own HTTPS one, over the SSH library and the keys that Ferry has since 0.13.0. No more C libraries. The host's key is checked as for any SSH connection | Phones and computers | Medium |
| 5 | **Finding Tailscale computers** | Adding a connection lists the computers of the tailnet by name | On a computer, from the Tailscale program there. On a phone, if at all, only with an access key of the person's own: ⚠ V-56 | Small; medium on a phone |

1 and 3 need the daemon (§4.4); 2 and 4 do not wait for it.

### 4.10 SSH on computers without SFTP, and sessions that last: next

Required by the owner on 2027-01-02, ahead of everything else for SSH: "most of these machines have no SFTP, but scp and the
other shell commands should almost always be available."

**Files without SFTP.** Ferry takes the first way that works, by itself, and says in the connection's details which one it is:

1. SFTP, as now.
2. The computer's `sftp-server` program started directly, where it is installed and only not switched on.
3. The computer's own commands: listing, moving and deleting with what every shell has, and copying with `scp`, or with `cat`
   where there is no `scp`. GNU, BusyBox, BSD and macOS; nothing is installed there, and no Python or Perl is needed.

Browsing, viewing, copying, renaming, deleting and syncing. The promises of SPEC §7 hold as everywhere: a file is written beside the
old one, checked and moved into place. What a computer's commands cannot do safely is refused in words, never guessed.

**Sessions that last.** A terminal tries, in this order, without a question: mosh; `tmux`, going on with the session that was
left or starting one; a plain shell. Coming back to Ferry after iOS ended the connection connects again and is in the same
`tmux` session. One setting for each connection: Automatic, mosh, tmux, or Plain.

Both in the core, then iPhone and iPad, then Android on the PC.

## 5. Ideas

Proposed and not committed.

| Item | Why | Size |
|---|---|---|
| Files app location on iOS; document provider on Android | Ferry's locations and unlocked vaults inside other apps' pickers. Apple engineers cite a 20 MB memory limit for the extension, so the core must be proven to fit (V-02) | Large |
| Automatic trusted certificates through Let's Encrypt | No browser warning on any device, for users with their own domain. DNS challenge, so the phone need not be reachable from the internet | Medium |
| OneDrive | The largest cloud Ferry lacks, and part of Windows. Possible later (owner, 2027-01-01). Needs its own sign-in work | Medium |
| Dropbox | As OneDrive. Possible later (owner, 2027-01-01) | Medium |
| Immich | Photos from the phone to a photo server of one's own. Possible later (owner, 2027-01-01). Comes after Photos (§4.1) | Medium |
| Google Drive: shared drives, Shared with Me, exporting Google Docs | Completes Drive | Medium |
| Google Drive: moving Google documents and shortcuts within one Drive | They can be renamed and deleted, not moved (SPEC §8.5). The queue must try a rename before it asks whether an item has content, and settle a name that is already taken | Small |
| Google Drive without a client ID | A no-setup mode on the `drive.file` scope that sees only files Ferry created. Suits backup and nothing else | Small |
| Git: stash; submodules; large-file storage; a merge-conflict editor | Completes git. Git over SSH: §4.9 | Medium each |
| The UVF vault format; changing a vault password; recovery keys | Keeps pace with Cryptomator. UVF was declared final in December 2026; no date was found for apps creating it by default | Medium |
| Remote and password-protected zips; other archive formats | | Small each |
| Searching file contents, with an index | | Large |
| Resumable uploads | Large files on poor connections | Medium |
| Nested `.ferryignore` files | Matches `.gitignore` behaviour | Small |
| Wake-on-LAN | Wake a sleeping server. On iOS it needs an entitlement Apple grants on request. It cannot cross a tailnet | Small |
| Version history | Keep several past versions in a sync's trash and browse them | Medium |
| Verify on a schedule | A periodic content comparison of both sides | Small |
| Bandwidth limits and time windows | | Small |
| A call to a web address after a run | Lets other tools react to a sync | Small |
| More viewers: EPUB, tables for CSV, a tree for JSON | The viewer registry makes each a small addition (SPEC §22.1) | Small each |
| Control Center control on iOS; Quick Settings tile on Android | Run a sync without opening the app | Small |
| An encrypted thumbnail cache for vaults | Vault thumbnails currently live in memory only | Small |
| Translations | The text is already separated | Per language |
| Store listings; external TestFlight testers | Wider distribution. The App Store needs the French encryption declaration (SPEC §19.7) | Medium |
| A password-protected admin page for web shares | Manage shares from the laptop's browser. **Decided against on 2026-12-22** (D-17): shares are managed in the app only. Kept here in case that changes | Medium |

---

## 6. Deferred from 1.0

Considered for 1.0 and moved out for a stated reason.

| Item | Reason |
|---|---|
| Embedding Tailscale in the app | Adds a second runtime (Go) and makes Ferry a second device on the tailnet. The system app is used |
| Android folders reachable only through another app's document provider | All Files Access covers ordinary storage |
| 32-bit Android devices | Halves the build work; rare on Android 12 and later |
| Kerberos sign-in for SMB | The library supports it; a home server does not need it |
| System transfer hand-off for SMB and WebDAV on iOS | The system session carries HTTP only, and WebDAV servers at home are rarely worth the second code path |

---

## 7. Not planned

| Item | Reason |
|---|---|
| Desktop apps with windows; mounting a vault or a location as a drive | Ferry on a computer is a daemon and a terminal screen (SPEC D-21) |
| iCloud Drive on Android | Apple offers no interface for it |
| SMB 1 | Insecure and absent from the library |
| Editing PDFs, images or video | The brief asks for hand-off to another app |
| Accounts, analytics, advertising, a built-in browser, a VPN | The reasons the reference apps feel overbuilt |
| Cryptomator Hub | A team product |
| Document scanning, a music library, AI features | The same reasons; see SPEC §1.2 |

---

## 8. How the backlog is kept

- There is one list. It lives in this file, and each entry is also a GitHub issue labelled `backlog`.
- Each entry says what it is, why it is wanted, its size, and what it depends on.
- Each entry has a status: **Requested** (§4), asked for by the owner; **Idea** (§5), proposed and not committed; **Deferred** (§6), considered for 1.0 and moved out for a stated reason; **Not planned** (§7), with the reason.
- An entry enters a phase only by a deliberate decision, and gets a version number when it does.
- The list is reviewed at every phase gate. Anything learned during a phase that is not needed for its gate goes here and not into the phase.
- Finished items are ticked in §2 by whoever owns the phase. In a multi-agent session that is the supervisor (AGENTS.md).

---

## 9. Loose ends

Small things that are nobody's phase and would otherwise be forgotten.

| Item | Needed by |
|---|---|
| **The name.** Store and trademark availability of "Ferry" is unchecked (D-12) | Before any public listing |
| **A Desktop-type Google client** beside the iOS-type one that now exists: Google allows the command line's loopback sign-in only for that type (`docs/guides/google-client-id.md`). The consent screen is in Testing, so tokens last seven days | `make test-drive` |
| **A person with the official Cryptomator apps** to open a vault Ferry wrote (V-10), **the home NAS** for `make test-smb` (V-01), and **an iPhone on a cable** for the device measurements (V-02, V-19) | Before 0.2.0 is called done |
| **A JDK and the Android NDK** on the build machine | Phase 4 |
| **The Android release key**: generate once, store offline. Losing it is unrecoverable (SPEC §20.4) | Phase 4 |
| **A GitHub OAuth app** for the device flow's public client ID | Phase 5 |
| **Issue labels**: `backlog`, and one per phase | When the first backlog issue is filed |
| The design proposal says "the main branch"; this repository's is `master`. The scripts read the default branch from the remote and assume nothing | Nothing; noted so it does not surprise |
| The proposal lists `ferry config export` among the tool's commands and places configuration export in phase 4. This roadmap follows the phase: the command arrives in phase 4 | Phase 4 |

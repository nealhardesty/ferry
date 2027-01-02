# Handoff: one repository, two machines

Written by the supervising session on the Mac, 2026-12-28, for whoever continues the Android app on
the Windows machine; brought up to date on 2026-12-29. Read this first, then `android.md`: it is the one
entry for Android, with the first commands, where the code stands and what is next, in order. Everything needed is in the repository; nothing in a chat or on the Mac is.

## Who does what

| | Mac | Windows machine |
|---|---|---|
| Works on | `apple/`, `core/`, `mk/ios.mk`, `scripts/ios/`, TestFlight, versions, `ROADMAP.md` | `android/`, `mk/android.mk`, `scripts/android/`, `scripts/bindings/kotlin.sh`, the Android parts of SPEC §20 and ARCHITECTURE |
| Tries | | `ferry`, the program for a computer, on Linux and in WSL2: [linux-jobs.md](linux-jobs.md) |
| Cannot do | | Build or test anything of Apple's |
| Branch | Its own, from `master` | Its own, from `master`, such as `android` |
| Reaches `master` | By pull request | By pull request, with `make android-build android-test android-lint` passing |

- Merge `master` into the Android branch often: the core's interface to the apps (`ferry-ffi`) grows
  every few days.
- Both machines edit shared documents only in the sections their work belongs to.
- The rules in AGENTS.md about a shared checkout apply on each machine among its own agents. The two
  machines share nothing but GitHub.

## When the iPhone and iPad app needs something Android has

**Two panes.** The owner wants on all three what Android has since 2026-12-29: two whole Ferrys, side by side or one above
the other, on phones too, with the arrangement chosen by the person. The behavior is in SPEC §16.1, "Two panes", and what
is missing is in `android-parity.md`, "iPhone and iPad: two panes". It is built on the Mac.

## When one app has something the other lacks

[parity.md](parity.md) holds what each platform owes the other. Read it, from the newest `master`, at the start of a
session; add a row in the commit that builds something on one side only. What is owed usually comes before new features.

## When Android needs something from the core

The core is shared, and the iPhone app breaks when its interface changes shape. So:

1. Add a row to the table below, in the Android branch, and say it in the pull request.
2. The Mac side makes the change, with its tests, and merges it to `master`.
3. A small fix that Android cannot wait for may be made on the Windows machine: in a pull request of
   its own, additive only, with `make core-test core-lint` passing. The Mac side builds the iPhone app
   on it before it is merged.

| Wanted | Why | State |
|---|---|---|
| **A fault that can lose data: merge pull request 17** (branch `fix-replaced-version`) | On a store that replaces a file in one step and can copy (S3, a computer over SSH), the engine copies the old version to the trash, overwrites, and deleted that copy after *any* error, though the overwrite can have happened. Lost answer, a retry that meets its own first write, or an arrival that proves damaged: the old version is nowhere (SPEC §7, P1). In every release through 0.13.0 | **Mended on the PC, 2027-01-02**, with a test that fails without it. Android 0.14.0 will have it. To do on the Mac: build the iPhone app on it, merge, take it into `ssh-shell-files` and `daemon`, and put out a release |
| A debug core that can be pointed at a stand-in for GitHub, and a stand-in that keeps running | The GitHub screens on Android have never run (`android.md`, "What is next", 5) | Not begun. Additive, so it may be made on the Windows machine |
| Where a PDF was left, kept for each file: the layout (continuous, one page, two pages, two with the title page alone) and the page, read and written by location and path | Both apps' PDF reader (ROADMAP §4.6, 2) keeps it in Ferry's own database. As `folder_view` does for a folder: it has to follow a rename and go with the file. Android builds the layouts meanwhile | **Done, 2026-12-30**, with bookmarks: `readingPlace`, `setReadingPlace`, `readingBookmarks`, `setReadingBookmark` (SPEC §17.6, §22.10; database schema 10). It follows a rename and a move, and goes with the file. In a vault it is kept in memory only. On `master` with 0.11.0; until then on the branch `mac-next`. Android uses it since 2026-12-30 |
| `a_search_streams_hits_and_can_be_cancelled` (`ferry-ffi/src/ops/tests.rs:316`) fails now and then | It failed the core job of CI on Ubuntu for d54ae71 on 2026-12-30 (run 52794213576): `next_batch()` after `cancel()` still gave a batch. Either the test must allow the one already found, or `cancel` must drop it. No app is affected: both leave the search | **Mended, 2026-12-30**: a cancelled search brings nothing more. The core chose by chance between the two; the test now asks 24 times, with hits waiting. On `mac-next`, and on `master` with 0.11.0 |
| A connection to one named share is not refused because the *list* of shares failed | `examine` in `ferry-ffi/src/connections.rs` goes on only when the list is refused with `Permission`. Any other failure of the list ends the test, though the share itself opens. Samba's list fails now and then (SPEC §27, 2026-12-29), and then no server can be added | **Done, 2026-12-29.** Any failure of the list but a refused sign-in goes on to the share, and the share decides. Tested against a Samba whose list helper ends at once (`smb-nolist` in the test stores) |
| A file whose name has letters beyond ASCII is not shown as changed when it is not | Seen on the x86_64 emulator on 2026-12-29: right after a clone, `Folder/deep/Ünïcode.txt` is listed twice, Deleted and New. The bytes of the name are the same on disk, in the index and in the commit, and git itself says nothing changed. The repository has `core.ignorecase = true`. The same walk passed on the Mac's arm64 emulator, so begin with how libgit2 compares such names there: C's `char` is signed on x86_64 and not on arm64 (a guess, not tested). What a commit does in that state was not tried | **Mended in the core, 2026-12-29.** The cause: Android's `strcasecmp` for x86_64 compares bytes as signed, and libgit2 uses it beside a rule of its own (ARCHITECTURE §7.9). Only x86_64 Android had it, not arm64 and not Apple. In the trials nothing was lost: a commit did not take the deletion in; Discard failed and a switch was refused. Proven in an x86_64 container, and in the x86_64 emulator on 2026-12-30: the Git walk passes with its accented name. `android-verify` refuses an APK whose x86_64 core takes Android's function |
| A clone that is whole is always listed | `clone_now` in `ferry-ffi/src/git/run.rs` moves the finished clone into its place and writes the repository down afterwards. Ended in between (seen on Android, 2026-12-29), all the files are there and Ferry does not list them; cloning again says "Something with that name is already there". Nothing is lost: Add, in that folder, takes it in. Better: note the clone before the move, and finish it at the next start | Done in the core, for every platform, nothing to do in the apps. The start does it by itself, and so does the next clone (SPEC §11.1). Tested with a cut at each point, on a Mac. A clone cut off by an older build is not noted: Add takes it in, as before |
| Reading a repository first finishes a branch switch that was cut off | Its screen shows the unfinished state until the next Sync | **Done in the core, 2026-12-30**, for every platform: `repo_status` finishes it first, but not while another git is at work there (SPEC §11.2). Nothing to do in the apps. Tested on a Mac with a note of a move and half of its files, and on Android with Ferry ended in the middle: `git_killed` passes whole, 2026-12-30 |
| The reference model in `ferry-engine/tests/model.rs` knows what a version tag says | The Nightly of 2026-12-31 failed (issue 16; `make test-scenarios ONLY=1798717051 CONFIG=release`, and it fails the same way on the PC). **The engine kept its rule, the model does not know it; nothing was lost.** Add-only, the target's version wins: on the target `d1/a.txt` was moved away, Ferry copied it there again, that copy was moved away too, and the first one was moved back. Its bytes, size and time are those of the snapshot, its version tag is not. SPEC §6.20, 1 lets the tag decide, so the engine takes the file for changed, and with the hub's changed too it is a conflict and the target's stays. The model compares bytes only and expects the hub's file there | **Done, 2026-12-31**, with this row: the model knows a file by its identity too, that seed is a test of its own, and 21,000 histories pass. SPEC §6.1 now says what §6.20 says. The engine is unchanged |
| A folder on an SD card or a USB drive can be synced without a pulled card reading as deletions | Android shows cards and drives since 2027-01-01, and keeps every sync off them: pulled out in the middle of a scan, one can give a shorter list with no error, which looks like files the person deleted (SPEC §7). Needed: (1) the app gives each location on the device the ID of its volume, and can say whether the same one is still mounted; the ID stands for the identity of the top folder (SPEC §6.19). (2) That is asked before and after each scan; without the volume the run waits and makes no plan. (3) Before anything is removed or replaced because a volume that can be taken out does not list it, scan once more after about 2 s with the volume still there, as §6.23 does. (4) `keeps_file_numbers` is false for FAT and exFAT. In the Android app `PlacesState.isOnCard` is then the one thing to take out | Not begun |
| An S3 server's own certificate can be trusted, as a WebDAV server's can | `S3Settings` has no pinned certificate. Add one, optional, and give it to `S3Config.with_tls(TlsOptions::new().with_pinned(..))` in `ferry-ffi/src/backends.rs`. It changes a record that Swift makes too, so it is for the Mac to add. Android's form says meanwhile that it cannot trust one | Not begun. Both apps then ask the same question as for WebDAV |
| A copy that is cancelled while its card is out leaves nothing behind | `.name.~tmp-jobN` stayed on the card and nothing was seen to take it away (Android, 2027-01-01). The Android app pauses such a copy instead, so it is met only when a person cancels it meanwhile | Not begun. Small |
| The configuration can be exported | SPEC §13, and nothing of it is built: `exportConfiguration` in `LiveCore+Setup.swift` throws `NotBuilt`, so the button in the iPhone's Diagnostics fails today (read in the code on the PC, 2027-01-01). Wanted: one call, such as `export_configuration(destination, passphrase: Option<String>)`; passwords only with a passphrase, sealed with `age`; without one the file says what was left out. Android shows no button until then | **Built, on branch `config-backup`** (2027-01-02), not on `master` yet: see below the table |
| The setting `reading.dark_pages` can go | Android reads `reading.paper` since 2027-01-01, and nothing in `apple/` names the old one. It is declared in `ferry-db/src/settings.rs`; the migration `0011_reading_on.sql`, which carries an old value over, stays | Not begun. Small |
| A person's Stop holds for a sync that runs when files change | Stopped at 1,703 of 6,000 files, it ran again within a minute, and again after each Stop (Android, 2027-01-02). `run_ended` in `ferry-ffi/src/background.rs` forgets a noted change only when the run settled. Steps, causes and a proposal: [app-catch-up.md](app-catch-up.md) | Not begun. iPhone shares the first of two causes, as the code reads. Android offers Turn Off beside Stop until then |
| **A fault that can lose data: merge pull request 17** (branch `fix-replaced-version`) | On a store that replaces a file in one step and can copy (S3, a computer over SSH), the engine copies the old version to the trash, overwrites, and deleted that copy after *any* error, though the overwrite can have happened. Lost answer, a retry that meets its own first write, or an arrival that proves damaged: the old version is nowhere (SPEC §7, P1). In every release through 0.13.0 | **Mended on the PC, 2027-01-02**, with a test that fails without it. Android 0.14.0 has it. To do on the Mac: build the iPhone app on it, merge, take it into `ssh-shell-files` and `daemon`, and put out a release |
| Who asks for a vault comes along to `unlocked_vault` | `ferry-ffi/src/registry.rs` opens a vault whose password is kept for syncs for any call, a person's look too, and leaves it open. Android puts a guard of its own over the core (`GuardedCore.kt`, `OpenedVaults.kt`), which has to name every new call that reaches into a place | Not begun. iPhone and iPad have the fault, as the code reads |
| A folder that Ferry itself moved is known to be the same | After Hide from or Show to Other Apps the sync asks for approval once, with an empty plan, since its folder has another path (SPEC §6.19). Wanted: the app can say that it is the same folder | Not begun. Small |

**For the Windows machine, 2027-01-02: the configuration backup.** The core's half is on the branch `config-backup`, and Android can begin.
- Merge `config-backup` into your own branch. The calls, in order, with every error code, are in `docs/handoff/config-backup.md` there; what the iPhone does and
  what Android owes is in `ios-backup.md` and `parity.md` there.
- Its core passed 1,855 tests on `c2e5c56c`; one small core commit after that (`fdc57bfd`) has run only its own tests. The iPhone screens are being tested.
- **Do not bring it to `master`:** the Mac does that when the iPhone app has passed. Android's half comes after it, or together with it.
- The owner's word: the passphrase is offered and on to begin with, and may be skipped with passwords in the file. Never refuse that, never ask twice; one plain line says what it means.
- To be learned on a real phone (the last two open questions of `ROADMAP.md` there): time and memory of the encryption in the background, and whether a Google sign-in from an iPhone's file works on Android.

**Also for the Windows machine, 2027-01-02:** thank you for the round on Linux. Findings 2 to 5 and 7, and the tests that wait for fixed times, are being mended on `daemon`.
The screen can be tried now (L-11): `docs/handoff/daemon.md` on `daemon`. Finding 1 stands: no `cifs` mount and no privileged container on a computer in use.

**For the Mac, 2027-01-01: the version is 0.13.0 since the Android release of that name.** The owner asked for it from the PC. Nothing under
`core/` changed but the number. Take the next number from `VERSION` as always.

**For the Windows machine, 2027-01-01: connections over SSH are in `master` with 0.13.0,** with your cases for `ConnectionKind.SSH` merged as you
wrote them. What Android owes, with the calls, is in `parity.md`; the design is `ssh.md`, and what the iPhone app does is `ios-ssh.md`.
- Run `make stores-up` again: the SSH tests need new containers, on ports 11022 to 11028.
- The terminal view has to be in application cursor mode for mosh (`ssh-mosh.md`).
- A program for a computer's terminal (ROADMAP §4.4, a daemon and a text screen) is being built on the branch `daemon`. It
  needs nothing from Android. **Its trials on Linux and in WSL2 are the Windows
  machine's since 2027-01-02, by the owner's word: [linux-jobs.md](linux-jobs.md).**

**Seen in CI by the Windows machine, 2026-12-31:** on `157f555` the second iOS test group failed in two unit tests,
`PDFReaderTests/restless(act:layout:)` and `PDFReaderTests/forgotten`. Everything else passed. Not looked into here. On `ccfcf33` (run 52997097538) the first group
failed in one: `AllSharesFlowTests/testAFileIsCopiedIntoAShareAndNotBesideThem`, "Application 'com.roadwaffle.ferry' does not
have a process ID". It took 181 minutes, and the second group was cancelled, so nothing is known of that one.

**The linked-folder fix in Git is on `master`** since 2026-12-29 (0e72177). On `/sdcard` of the arm64 emulator (Android 17) the race with kills passed on it: 400 rounds, 300 ended in the middle of a switch, nothing lost.

**Answer, the Windows machine, 2027-01-01:** the cases are on the branch `ssh-android` (`ssh` at 9e5c2c5 with `master` merged in). It builds and
its unit tests pass. It is not on `master`, since `apple/` has no case for SSH there yet: **the Mac merges `ssh-android` together with its own.**
Android offers SSH nowhere until the form and the terminal are built. They come after the ranks of `android-parity.md`, as soon as the core connects.

**For the Mac, 2027-01-01, mended the same day:** the core tests of `master` failed at d0492a7, found by the Windows machine.
`histories_that_once_failed_still_hold` wanted a compared end state for every history, and the one added that day has several
targets in conflict, where only the promises are checked. It now asks that each history's cut run was checked in one of the two
ways. No promise was broken. The list had not been run after the addition, only that one history.

## What the owner has decided

These hold for Android as they do for the iPhone app.

- **It must not get in the way.** New Sync in three taps; Sync Now in one; at most one confirmation;
  success is quiet; an action that is offered is done. A first run starts without asking unless it is
  risky (SPEC D-19).
- **Plain words only**, from README's "Words Ferry uses". `make words-check` refuses retired ones.
- **Favorites keeps its heading when it is empty**, over a line that says how to add one.
- **An SMB connection is to all shares (the default) or to one.** Both are first-class
  (`core-allshares.md`).
- **Skipping a folder puts a `.syncignore` file in it**; deleting the file, from anywhere, resumes the
  sync. Setting up a sync offers the same. The core has the rule, and both apps use it
  (`skip-folders.md`).
- **Functionality stays the same on every platform**, wide screens too. The apps need not look the same,
  but they act the same where they can. `android-parity.md` lists the differences.
- **No file on a store names Ferry**, and no file says that a folder is a sync's (SPEC §17.5, §6.19).
- **No backward compatibility is needed** while the owner is the only user. This never loosens the
  engine's nine promises (SPEC §7).
- **A new build ships when its tests pass**, and work is merged to `master` once it is good.

## The Windows machine

It is an ordinary Intel or AMD PC, so:

- The recommended way is Ubuntu under WSL2. The scripts are bash and GNU Make; Windows itself is not
  supported by them. Clone inside the Linux file system, not under `/mnt/c`.
- The emulator image is `x86_64`; the Mac's is `arm64-v8a`. `make android-libs` builds the core for both.
- Setting up, the emulator and a real phone: `docs/guides/android-on-windows.md`.

Not in the repository, to be made on the machine: sign-in to GitHub, `local.properties` (generated),
and the release key. **The release key was made once, by the owner, on the Mac, and is kept offline**
(`android/README.md`). Since 2026-12-29 it is on both machines, and a copy away from both is still wanted. No release was signed on the Windows machine yet. It is never committed, and losing it means the app can never be updated.

## What nobody has proven, 2026-12-29

The core, the unit tests, lint and the debug APK build on Linux: CI does it on GitHub's Ubuntu for every change to
Android. What is left:

- That an emulator or a phone on the Windows side can be reached from WSL as the guide describes. It was not needed: the
  emulator runs inside WSL2, and the build, the tests and the walks pass there.
- A release build under WSL.
- That Ferry works on a real Android phone for longer than a first look, on a tablet, or on Android 13 to 16. The
  emulators had Android 12 and 17.
- Google Drive, Git and GitHub on Android: `android.md` says step by step what was seen and what was not.

Correct this list as soon as one of them is resolved.

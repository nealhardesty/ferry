# Handoff: android

The one place to start for the Android app: where it stands, the first commands, and what is next, in order. Nothing
is needed that is not in this repository. Who works on what, and how core changes are asked for: `two-machines.md`.

| Behind this page | Holds |
|---|---|
| `docs/guides/android-on-windows.md` | Setting up a Windows computer: WSL2, an emulator, a phone |
| `android-wide.md` | The sidebar, cards and folding; how to add a screen; Git beside the sidebar; editing a connection; sorting; two panes |
| `android-drive.md` | Google Drive on Android, and what only the owner can try |
| `android-parity.md` | Every feature of the iPhone and iPad app against Android's, with ranks and sizes |
| `git-api.md`, `git-core.md` | What the core does for Git and GitHub |

## The first evening on a new computer

```
make android-setup                  tools, SDK, NDK, an emulator. It stops and says what a person must do; run it again
make android-lint android-test      passes on Ubuntu in CI
make android-build                  the debug APK. The first build of the core takes many minutes
make android-emulator               Android 17. On Windows it may have to run outside WSL: the guide, step 5
make stores-up git-stores-up        Samba, WebDAV, S3 and a Git server, in containers
make android-walk                   Ferry from a fresh install, by itself. It stops at the first thing that is wrong
```

Then branch from `master` and begin with "What is next". `make doctor` says what is missing. Correct the guide's ⚠
marks as you pass them. All of the above but `git-stores-up` has been done under WSL2, with the emulator inside it.

## Where it stands, 2027-01-01

**Ferry 0.13.0 for Android is on GitHub** (`apk-v0.13.0`), signed with the owner's key. New in it: ranks 16 to 23 and the PDF reader's second
part. New in 0.12.0: rank 15. New in 0.11.0: thumbnails, the Icons view,
the swipe to the next file, the question before a large copy on mobile data, the PDF reader, everyday file work, zips,
one-tap sync, every option of a sync, App Lock, and pages of Markdown and HTML. Being built since 2027-01-01, each on a branch of its
own: the text editor (rank 24) and the gaps in [android-catch-up.md](android-catch-up.md) (rank 25).

**0.9.0 to 0.12.0 have a fault of privacy, mended in 0.13.0:** the name of the folder last open stayed in Ferry's own storage, a
vault's folder too. 0.13.0 removes it when it is opened.

**0.10.0 has two faults of privacy, mended in 0.11.0:** an open file stayed readable after its vault locked, and a vault whose
password was kept opened by an empty field. Whoever has 0.10.0 should update.

| Area | State |
|---|---|
| Browse, SMB, file work, viewers | Works in the emulator, with thumbnails, icons, zips and the PDF reader. No editor |
| Syncs, also while Ferry is closed; review, conflicts, trash, problems, options, skipped folders | Works in the emulator, with Ferry's process gone too |
| Vaults | Works in the emulator. A kept password opens it by fingerprint, tried with the emulator's sensor |
| App Lock, and a PIN of Ferry's own | Works in the emulator with Android 17, by screen lock, by PIN and by the emulator's finger, and with Android 12. **Not tried with a face or on a real phone** |
| Named Wi-Fi networks, Tailscale and Battery Saver as conditions | Can be set. Not tried against a real network |
| Sidebar on wide windows; folding and turning | Works in the emulator. A real Galaxy Fold ran 0.7.0, which was before the sidebar |
| WebDAV and S3 | Work in the emulator against the test servers: added, browsed, synced both ways, a deletion to the trash |
| Changing a connection, signing in again, also from the notification | Works in the emulator against Samba |
| Google Drive | Unit tests, against an imitation of Google. **No screen of it has been seen running**, unless the table of walks below says otherwise |
| Git | Steps of the walk passed on a phone's width (below). Not seen beside the sidebar |
| GitHub | **Never run.** The part in the core is tested against a stand-in |
| Two panes, on phones and wide windows; dragging between them | Works in the emulator. What was not tried is in `android-wide.md`, "Two panes" |
| Configuration export and QR, automation, sharing over the web | Not built |

No sync, vault or server was ever tried from a real phone by a test of ours. TalkBack was never switched on.

## The walks: Ferry driven through its screen

Each uninstalls Ferry's debug copy first, refuses a real phone, and leaves a picture where it stopped. With several
devices, name one: `DEVICE=<serial>`. `APK=<file>` walks a file that is already built.

| Command | Needs | Last passed |
|---|---|---|
| `make android-walk` | `make android-emulator stores-up`; for its Git steps `git-stores-up` | 2026-12-29 with two panes, under WSL2: every step but Git's and the restart of the phone, in three parts on three emulators. On 0.9.0, 20 steps in one go, before Git. Git's steps: see below the table |
| `make android-walk LONG=1` | A quarter of an hour more | Before 0.9.0, not on it |
| `make android-walk-wide` | `make android-foldable`, no server | 2026-12-29 with two panes, under WSL2, every step in one go. Pictures in `android/build/wide/` |
| `make android-walk-panes` | `make android-emulator`, no server | 2026-12-29 under WSL2, every step. Pictures in `android/build/panes/` |
| `make android-walk-pdf` | An emulator, no server | See below the table |
| `make android-walk-files` | An emulator, no server | See below the table |
| `make android-walk-syncs` | An emulator; the last step `stores-up` | See below the table |
| `make android-walk-lock` | An emulator with no screen lock, which it sets and clears; no server | See below the table |
| `make android-drive-walk` | A debug APK, an emulator with Chrome, no release copy of Ferry beside it | 2026-12-30 under WSL2, at phone size and with `FORM=unfolded`, beside the sidebar |
| `make android-git-storage` | An emulator. All of it takes hours; `ONLY="unit kills"` is a beginning | Never run whole. Four tests are known to fail; its script names them |
| `make android-connected-test` | A device or an emulator | 2026-12-28 |

`ONLY=vault,options` does what is needed first and then those steps. `KEEP=1` leaves everything as it was at a stop, and
`RESUME=<name>:<step>` goes on there; `<name>` is the `walk1234…` in the names of its folders.

**On 0.10.0 with `android-drive-fixes` merged, 2026-12-30, under WSL2** (a debug build, Android 17, x86_64): every step
of `make android-walk` but `LONG`, Git's among them with `git_killed` whole and the accented name, in two parts on one
emulator; `android-walk-wide`; `android-walk-panes`; and `android-drive-walk` in both forms. All passed. A file that
another app writes over in place is not reported by Android and waits for the regular wake (SPEC §27).

**After 0.10.0, 2026-12-30, under WSL2** (debug builds, Android 17, x86_64), with the folder's list turned into a grid
that is one cell wide as a list: the new steps `pictures`, `pictures_on_phone`, `next_file`, `picture_in_vault`,
`late_press` and `mobile_data`; browsing, sharing in, a vault, the viewers, leaving out, WebDAV and S3; Git's clone,
commit and branch; the panes; and folding. All passed. Not tried: a photo from a real camera, HEIC, a film or a photo on Google
Drive, and hundreds of large photos in one folder.

**The PDF reader, file work, syncs, App Lock and the panes, 2026-12-31, under WSL2** (debug builds, x86_64). Every step
of these passed: `android-walk-pdf` on Android 12 in one go and on Android 17 in two parts; `android-walk-files` in one
go on Android 17, and on Android 12 up to its last step, which passed by itself after a fault was mended (below); `android-walk-syncs` in three parts; `android-walk-lock` on Android 17 in two parts, with fingers of the emulator's
own, and on Android 12 in one go; `android-walk-panes` in one go. Files dragged out to another app were tried by
hand on Android 12, from the phone's own files: a small app made for it read each whole, by name and type, and could not
write. Not tried: dragging out a file that is on a server, a face, a real network's name, Tailscale,
and any of it on a real phone. A PDF with a password, and search and links in one, on Android 12 to 14 with Google's
update of the system: not tried either, since the emulator has no such update.

**What was there before, 2026-12-31**, on `f3a6764` or, the later parts, on `ca5ad68`, which changed only the page viewer: the standard walk with Git, WebDAV, S3, closed-app syncing, the
sign-in steps and a restart of the phone, in parts, on Android 17; the folding walk in two parts; and Google Drive against
the stand-in on Android 12. Every step passed. For a part of the standard walk with `ONLY`: `told_to_sign_in` needs
`schedule` before it, and `phone_restarts` needs `schedule,change_while_closed`. `change_connection` ends with a wrong
password on purpose: always `sign_in_again` right after it. Android 12 writes the address a browser
comes back to in its own log, with Google's one-time code; the code is of no use without what Ferry keeps to itself (PKCE).

**The release build of 0.11.0, 2026-12-31, under WSL2** (build 740, 561c78b, signed, `make android-publish`; Android
17, x86_64), that one file on up to five emulators at once: every step of the standard walk but `LONG`, with all of Git and a
restart of the phone; folding; the panes; the PDF reader; file work; one-tap sync; App Lock; and 0.10.0 updated to it with
a server, a sync and a schedule, which stayed and synced a change before Ferry was opened. All passed; `late_press` and a
part of `picture_in_vault` skip themselves on a release. Four stops on the way were the walk's own: steps run without
the ones they lean on, cuts that all missed the middle of a switch, and Android's `uiautomator` hanging once. The
scripts are mended where they could be. **Right after a branch is switched, its screen can say for two to five seconds that
many files have changed;** it puts that right by itself (seen in 3 of 6 switches of 400 files). Not on that file: Google
Drive, GitHub, Android 12 to 16, a real phone.
**The standard walk then passed on it in one go**, from the fresh install to the phone's restart, and only then was it
published. Two tries before had stopped: a command of Android's shell hung when the emulator's kernel failed (`WARNING … maple_tree.h`
in logcat, in the process `cmd`; start the emulator anew), and `git_clone` began where `s3` had left the Browse tab, which is
mended. `phone_restarts` needs `change_while_closed` before it, so name both in `ONLY`.

**Rank 15, 2027-01-01, under WSL2** (a debug build, Android 17, x86_64), with the steps `path_bar`, `under_the_list`,
`empty_folder` and `server_away` (airplane mode) new in the standard walk, and the divider measured in the panes' walk:
the standard walk but `LONG`, in three parts; folding; the panes; the PDF reader; file work; one-tap sync; App Lock. All
passed. A share that cannot be written to (`ferry-ro` of `make stores-up`) was tried by hand: it says *Read-only* and offers
no New Folder, New File or Add Files. Not tried: a bucket's empty folder, the banner with Sign In in it, Android 12 to 16, a real phone. The stops on the way were the walks' own: two begun in the same second took the
same name and one cleaned up the other's folder on the server (names now hold the emulator's number), and `late_press`
took the parent's name leaving the screen for a folder opened, but the path bar keeps it there. `mobile_data` needs
`ask_while_closed` before it, which opens Ferry again.

**The release build of 0.13.0, 2027-01-01** (build 911, 1bba519, signed, `make android-publish`; Android 17, x86_64). On the very file
that was published, all passed: 0.12.0 updated to it with a server and a sync, which synced a change before Ferry was opened; the
standard walk but `LONG`; files; views; App Lock with a finger; the PDF reader. On debug builds only: syncs,
places, settings, touches, panes, wide windows, Drive, help, the words and pages of a PDF. The PDF walk stopped once: it counted the kept pictures with
`run-as`, which a released build refuses; it now says so and goes on. Not on it: GitHub and Google themselves, Android 12 to 16, a real phone.

**The release build of 0.12.0, 2027-01-01** (build 798, 12eae24, signed, `make android-publish`; Android 17, x86_64): the
standard walk but `LONG` in one go; folding; the panes; the PDF reader; file work; one-tap sync; App Lock; and 0.11.0
updated to it with a server and a sync, which synced a change before Ferry was opened. All passed on the very file that was
published. Two stops before were a mix-up of devices: **emulators started at the same moment get their numbers in any order**, so
ask `adb -s <serial> emu avd name`. Not on it: Google Drive, GitHub, Android 12 to 16, a real phone.

**A fault found so, and mended:** a script in an HTML file could send by WebRTC with the internet switched off (SPEC §27,
2026-12-31). No release had that viewer before 0.11.0, which has it mended. **The emulator's fault, not Ferry's:** films recorded on the emulator with
Android 17 say "Ferry cannot show this file" there, because its decoder fails; the same files play on Android 12.

## What is next, in this order

**First, prove what is written.** Mend what is found, and say here what passed, on which commit.

1. **The walk with Git, in one go**, and `make android-walk-wide`: done 2026-12-30.
2. **Git beside the sidebar.** Nobody has seen a Git screen on a wide window, in the dark, or folded in the middle of a
   commit message. What to look at is in `android-wide.md`, "Git beside the sidebar"; then add it to `walk_wide.py`.
3. **Changing a connection and signing in again**, against Samba, and WebDAV and S3: done 2026-12-29 under WSL2, as steps of `make android-walk`
   (`change_connection`, `sign_in_again`, `told_to_sign_in`, `web_dav`, `s3`). Two faults were found and mended: a folder went
   on saying that the sign-in was refused after it was accepted, and a new folder on S3 was nowhere to be seen.
4. **Google Drive:** `make android-drive-walk`, in both forms: done 2026-12-30. It talks to a stand-in, not to Google.
5. **The GitHub screens against a stand-in:** signing in with a code and with a token, the list of repositories, pull
   requests, signing out. Never with somebody's real account. Two things have to be made first:
   - *A stand-in that keeps running.* The one in `core/crates/ferry-git/tests/support/github.rs` ends with its test and
     takes any free port. Make it an example with a fixed port, as `ferry-store`'s `drive_stand_in` is, reached through
     `adb reverse`. Its client ID is `stand-in-client`: build with `FERRY_GITHUB_CLIENT_ID=stand-in-client`.
   - *A way to point a debug build at it.* `set_endpoints` in `core/crates/ferry-ffi/src/git/state.rs` is for tests only.
     Do as Drive does in `ferry-ffi/src/drive.rs`: a debug core reads the address from a file in the app's storage,
     `files/support/github-stand-in`; a release does not contain that code, and `make android-verify` fails if it does.
     This is a change to the core: see `two-machines.md`.
6. **The release build with all of it:** `make android-publish DRY=1 WALK=1`. A release is shrunk, which has broken things
   that no debug build shows.
   **Tried 2026-12-29** under WSL2 on 8c04eef (build 567, signed, `DRY=1`, nothing published): the walk in parts on two
   emulators with Android 17, Git with a plain file name and without `git_killed`; the two panes; and 0.9.0 updated to it
   with a server, a sync and a schedule, which all stayed. All passed. Not walked on it: the sidebar and folding, Google
   Drive, GitHub, Android 12, a real phone.
   **0.10.0 was published** on 2026-12-30 (`apk-v0.10.0`, build 667, 06f884c), Git, GitHub and Google Drive in it for the
   first time. On that very file: every step of the walk but `LONG`, in parts; the panes; folding; and the update from
   0.9.0. Not on it: Google Drive, GitHub, Android 12 to 16, a real phone.

   **0.11.0 was published** on 2026-12-31 (`apk-v0.11.0`, build 740, 561c78b) with `make android-publish COMMIT=561c78b
   WALK=1 PUBLISH=1`; what was walked is above. The same commit built four times gave the same file, byte for byte.

**Then build**, by the ranks of `android-parity.md`:

7. **Sorting** (rank 4): done 2026-12-29.
8. **Two panes** (rank 1), and dragging between them (14): done 2026-12-29; out to other apps 2026-12-30, **not tried**.
9. Thumbnails and icons (5), the next file in a viewer (6), the PDF reader, Get Info, Duplicate and archives (7), a sync
   from a folder in one tap (8), looking into a sync before and after it runs (9): done 2026-12-30.
10. **App Lock, and a fingerprint for vaults** (13): done 2026-12-30.
11. Sync options (11) and Markdown (12): done 2026-12-30.
12. **The path bar, contents from last time, and what a folder adds up to** (15): done 2027-01-01, with the steps of
    `walk_folder.py` in the standard walk. Then 16 to 23, and the PDF reader's second part (`parity.md`).

**Open faults:** paths in lower case in Review Changes
(`android-parity.md`, "Faults"); shared storage that once said a repository was not there (V-49, ROADMAP §3: a log
that holds `not-a-repository` now says which part was missing).

**Waits for the owner:** signing in to Google itself (`android-drive.md` has the steps) and to GitHub; a real phone for a
day with a schedule, since makers change when background work runs; how other people's phones get Drive (V-48); a
second copy of the release key; and the word to begin the text editor. Its first draft was taken out, because text
typed and not saved was lost when Android ended Ferry: an unsaved text has to be kept, and for a file in a vault
never in the clear.

## What has been run before 0.9.0

On the Mac, 2026-12-28 and 29, in emulators, on signed and shrunk release builds:

- With Ferry open, on Android 17 and on Android 12 (dark, three buttons): a first sync, a second, the trash and putting
  back, a conflict, skipping a folder, transfers with a taken name, search, sharing in, a vault, options, and a picture,
  a sound, a PDF and a text read from the server.
- **Closed:** a file written on the phone reached the server within half a minute. 40 of 52 files deleted: the run
  changed nothing, a notification asked, and the files went only after Approve and Sync. After a restart of the
  phone, with Ferry never opened, a new file reached the server.
- **Closed, in deep sleep:** a sync set to every 15 minutes was ready on time and Android held it until a maintenance
  window, let come by hand 16 minutes in. So a schedule works in deep sleep, but not on time.

On Linux: CI runs `make setup-core android-setup-build`, then `make android-lint android-test android-build`, on GitHub's
Ubuntu, and passes (2026-12-29). `make android-setup` with its emulator, and every walk, have run on the Mac only.

**Not run by anybody:** Android 13 to 16; a tablet; a sync that waits for Wi-Fi or power and then runs; a run longer than
nine minutes without the foreground service; an app update with syncs in place; anything under WSL.

## Commands

```
make android-setup          everything needed; safe to repeat
make android-test           unit tests on this computer, over the real core
make android-build          the debug APK, both architectures
make android-lint           ktlint and Android lint. make android-fmt mends the format
make android-emulator       starts the emulator, without a window; android-emulator-stop
make android-run            installs and opens the app on a phone or emulator
make android-screenshot     the device's screen as a picture
make android-connected-test the tests that need a device
make android-foldable       a folding phone in an emulator of its own; android-foldable-stop
make android-verify UNSIGNED=1   alignment and contents of a release build
make android-publish DRY=1 WALK=1   everything a release does, except the tag and GitHub
```

`CARGO_JOBS=4` limits how much the core's build does at once. `CARGO_TARGET_DIR`, `GRADLE_USER_HOME` and `ANDROID_AVD_HOME` move the
three big folders to another disk. The first build of the core takes minutes; later ones seconds.

## Releasing an APK for testers

**Walk the release build before anybody gets it** (`WALK=1`). It is shrunk, and that breaks things no
debug build shows. On its first walk no screen heard of any change: `Ferry.subscription` is only ever
written, so R8 left the field out, and the subscription was collected as garbage and ended. Whatever is
held only to keep it alive needs `@Keep`.

`make android-publish`; how, and the owner's key, are in `android/README.md`. What to know when it is
changed:

- **Gradle never has the key.** It builds the release unsigned, and `app.sh release` signs it with
  `apksigner`. Gradle's own signing would put the password in its caches or its build folder.
- It builds a commit in a git worktree (`dist/android-publish/src`), so what others have half written in
  the checkout is never in a release. The next run removes what an interrupted one left.
- The version comes from `VERSION`. A tag is used once; `TAG_SUFFIX=2` makes another build of the version.
- `android/RELEASE-NOTES.md` is what testers read first. Change it in the commit that makes it untrue.
- `FERRY_KEY_DIR=<folder> make android-key` makes a key for a trial, and `DRY=1` with the same variable
  uses it. The real release refuses that variable.

## How the app is put together

| Folder in `android/app/src/main/kotlin/com/roadwaffle/ferry/` | Holds |
|---|---|
| `runtime/` | One of each for the process: `FerryRuntime` starts the core, `Ferry` holds it, `Places` the locations, `Syncs` every sync's state, `KeystoreSecretStore` the passwords, `DeviceMonitor` network and power |
| `words/` | Errors, sync states and safety checks as people read them. Same meaning as the iPhone app's `FerryError+Words.swift` and `SyncWords.swift` |
| `ui/` | Screens by area. `ui/common` has the rows, dialogs and permission questions every screen uses, `ui/wide` the sidebar, cards and folding |

- **`android/core`** holds only the generated bindings. They and `jniLibs` are never committed.
- **The unit tests start the real core**, built for the computer they run on. There is no imitation of
  it: `CoreTest` makes a sync with `NewSyncModel` and looks at the files.
- **`strings.xml` holds every word.** Look in README, "Words Ferry uses", before adding one.

## What Android must match, and what differs

Matches the iPhone app: three-tap New Sync with the same defaults, one-tap Sync Now, a first run that
asks only when it is risky, one confirmation at most, quiet success, "Favorites" with its heading when
empty, a waiting sync never called failed.

Differs (SPEC §20.5):

- With All Files Access the phone's whole storage is one location, "This Phone". New folders for syncs
  go in `Ferry/` there; "Hidden from Other Apps" is the exception.
- Android 17 asks before an app may reach the local network. Ferry asks at the first server
  (`ui/common/Permissions.kt`). Without it connections time out, and look like a server that is off.
- Android can keep a schedule, so Ferry promises one, to the nearest quarter of an hour or so.

## How Ferry syncs while it is closed

The core decides what is due (`runDueUntil`, `dueReport`), Android gives time. `Background.kt` asks
WorkManager for the next moment, `SyncWorker` is that moment, `SyncService` keeps the process while a run
lasts, `Notices.kt` says what a person must know, `ChangeWatcher.kt` finds what other apps changed.

- **A change counts as seen only once its wait is over**, and while nobody looks at Ferry only a wake may
  take it. Android freezes a process nobody looks at, and the core's timer with it.
- **The media index says that something changed, never what** (SPEC §27). Folders are read themselves.
- WorkManager may cancel the very job that started the process. Whatever must not be missed is checked
  again when the process starts.
- **In deep sleep WorkManager waits for Android's next maintenance window**, also for an exempt app.
  An inexact alarm (`setAndAllowWhileIdle`) that asked for the work was tried and taken out: after 25 minutes
  no run had started. Look first whether it rang at all; an exact alarm needs a permission of its own.
- WorkManager refuses to be hurried (`cmd jobscheduler run` does nothing for it), so the schedule can only
  be proven by waiting for it.

## Surprises

- Compose 2026.12 refuses to build against platform 37.0; it needs 37.1 or later. The app compiles
  against 37.2, and `targetSdk` is still 37.
- Google's Linux NDK, `aapt2` and emulator exist only for x86_64.
- Google's download page lists no checksum for the command-line tools. The pinned SHA-256 is of a file
  whose SHA-1 matched Google's SDK repository list.
- `runCatching` also swallows `CancellationException`. Use `quietly` (`runtime/Quietly.kt`).
- Homebrew's `avdmanager` finds no system image: it looks only in the SDK it is part of. So
  `emulator.sh` writes the virtual device's two files itself.
- **Compose tells accessibility services the password itself.** `OutlinedSecureTextField` (foundation
  1.13.1) draws bullets and declares the field a password, but its `editableText` is what was typed, and
  any accessibility service the person has switched on could read it. `PasswordField` in
  `ui/connections` overrides `editableText` and `inputText` with bullets, one for each character;
  `PasswordFieldTest` reads the tree as a screen reader does. What such a service still learns is the
  length. Use `PasswordField` for every secret.
- Ubuntu 24.04's `shellcheck` refuses `A && B || die`, which the Mac's newer one lets pass. Write an `if`.
  With no UTF-8 locale it also stops at the first "§" it wants to print: set `LANG=C.UTF-8`.
- `android/settings.gradle.kts` turns Gradle on in `make lint`, `make test` and CI for everyone.

## Decisions for the owner

| Question | Recommendation |
|---|---|
| Is the release key backed up? It exists, on the Mac only (`android/README.md`, "The release key") | Both files, in two places away from the Mac, now: without them no installed Ferry can be updated |
| "This Phone" is one location holding all shared storage | Yes: it is what every Android file manager shows |
| New folders for syncs go in `Ferry/` in shared storage | Yes: other apps can open them, and they are in one spot |

## Risks

- Phone makers that stop background work whatever Android says. Hence the battery exemption, and an
  overdue sync that says so.
- Some people will refuse All Files Access. Then only servers and hidden folders work.
- Registering as a developer for apps outside Google Play (D-18) is the owner's, and takes time.

# Handoff: android

Where the Android app stands, and how to go on with it from nothing but this repository. Who works on
what, and how core changes are asked for: `two-machines.md`. Setting up a Windows computer:
`docs/guides/android-on-windows.md`. ROADMAP §2 phase 4 is the full list; this is the order.

## Where each milestone stands

| # | Milestone | State |
|---|---|---|
| 1 | Tools: `make android-setup`, `make doctor`, versions pinned | Done on the Mac, and on Windows under WSL 2 (below) |
| 2 | Build: Gradle project, bindings, native libraries, tests, lint, unsigned release APK | Works on the Mac, and the debug build under WSL 2. The signed release build passes the walk below |
| 3 | First app: core, Keystore, Browse, the phone's storage, SMB | **Works in the emulator** (Android 17, 16 KB pages) against the Samba container. WebDAV and S3 have forms but were never tried |
| 4 | New Sync in three taps, a run, its status, the review screen | **Works in the emulator** |
| 5 | Background: WorkManager, foreground service, notifications, battery exemption | **Works in the emulator, with Ferry's process gone** (below). Never on a real phone |
| 6 | File work | Copy, move, rename, delete, new folder, search, sync marks, share in and out, and viewers for images, PDF, sound, video and text **work in the emulator**. No editor, no archives, no Markdown or HTML view |
| 7 | The rest of the core's features | Vaults, conflicts, trash, problems, options and folders not synced **work in the emulator**. No Google Drive, no Git |
| 8 | Tablets with two panes, configuration export and QR, automation receiver | Not started. Wide screens get a side rail only |
| 9 | Release key (the owner), `android-release`, registration, fingerprint | **Ferry 0.6.0 for Android is on GitHub** as a pre-release, `apk-v0.6.0`, from `c20d9f5`, signed with the owner's key. Registration and the fingerprint in the README are not done |

## What has been run

On the Mac, 2026-12-28:

- `make android-setup-build`: installs what is missing, and does nothing the second time.
- `make android-build`: a debug APK of 130 MB (unoptimised core, twice).
  `make android-build CONFIG=release`: 35 MB, unsigned; `make android-verify UNSIGNED=1` passes:
  both architectures, no 32-bit library, everything on 16 KB boundaries.
- `make android-test`: 16 tests, none skipped, four over the real core. `make android-lint`: passes,
  warnings counted as errors.
- By hand in the emulator: files allowed on the system's page; the phone's folders; an SMB server with
  Android 17's local network question; New Sync; a first run that copied two files and asked nothing;
  a second that sent one file and put a deleted one in `.sync-trash`; Ferry stopped and opened
  again, which synced by itself with the password from the Keystore. Light and dark.
- `make android-walk`: the same by itself, from a fresh install, on the emulator with Android 17. It
  drives the app through the screen and reads the server's side on the server. It passes on the
  **signed and shrunk release build**, the very file published as `apk-v0.6.0`; an earlier form of it, inside the app, passed
  on the debug build. It found that a sync's "new" folder could be an old one with files in it (mended,
  with a unit test), and the fault told under "Releasing an APK".
- `make android-connected-test`: the Keystore keeps a secret, and a password is bullets to an
  accessibility service (below).

On Ubuntu 24.04, 2026-12-28, from a clean clone of `82556e3`, in a container on the Mac that imitated an
Intel processor, so slowly that it was stopped after an hour:

- `make android-setup-build` stopped twice for a person, once with the `apt` line and once for rustup,
  then finished. Run again, it changed nothing.
- `make android-lint` passed: Gradle, `aapt2` and the Kotlin and Compose compilers work there.
- `make docs-lint secrets-check` passed.
- `make doctor` found everything Android needs. It still fails until `make setup` has installed
  `cargo-deny`, `cargo-audit` and `git-cliff`, which only the core's checks and releases need.
- `make android-test` had begun compiling the core when time ran out. It has since passed under WSL.

On a Windows PC under WSL 2 with Ubuntu 24.04 (x86_64, 32 threads, 31 GB for WSL), 2026-12-29, on `91d055f`:

- `make android-setup`, with the emulator, and `make setup`: finished without a stop. JDK 17 and rustup were
  there already. `make doctor` then says "Everything is here".
- `make android-lint` passed (6½ minutes, the first build of the core included), `make android-test` (38 tests,
  none skipped) and `make android-build` (a debug APK of 148 MB, both architectures).
- **The emulator runs inside WSL**, with KVM, once the account is in the `kvm` group: Android 17, x86_64,
  16 KB pages. `make android-run` and `make android-connected-test` (2 tests) work there.
- `make stores-up` with Docker Desktop: all four servers healthy.
- `make android-walk` on the **debug build**: every step but the deep sleep passed. It was run in two halves
  at once, each from a fresh install in an emulator of its own: `ONLY=` the steps from `put_back` to
  `acknowledgments` (10 minutes), and `ONLY=` those from `schedule` to `phone_restarts` (5 minutes).

On the Mac, 2026-12-29, all in the emulator with Android 17, on the **signed and shrunk release build** (a
trial key), by `make android-walk`. Between the steps marked "closed" Ferry's process does not exist:

- With Ferry open: everything the walk of 2026-12-28 did; a file put back from the trash; a conflict settled;
  a folder skipped and synced again; two files copied to the server with a taken name answered, a move, a
  search, a delete; a file shared from another app; a vault made, locked, refused a wrong password and
  opened; a sync's options; a picture, a sound, a PDF and a text read from the server.
- **Closed:** a file written on the phone reached the server within half a minute.
- **Closed:** 40 of 52 files deleted on the phone. The run changed nothing and a notification asked. Its
  button opened the review screen, and the files went to the trash only after Approve and Sync.
- **Closed:** after a restart of the phone, with Ferry never opened, a new file reached the server.
- **Closed, the phone forced into deep sleep:** a sync set to every 15 minutes was ready on time and Android
  held it. It ran and brought the server's file seconds after a maintenance window was let come by hand, 16
  minutes in. So a schedule works in deep sleep, but not on time. This step was run on `ec61c76`, whose
  background code is the same; everything else on `e1f4ec3`, the first build with the viewers.

- **Android 12, dark, three-button navigation:** the build with Acknowledgments and the button fix, every
  step above but the deep sleep. The walk went on once from the step where its script had stopped.
- The same build on Android 17, gestures: the steps up to the restart, the conflict, Acknowledgments, the
  schedule and the three closed ones. The second sync was checked on the server by hand: the automatic run had
  come first, so the words the script waits for were gone. The other steps were not walked again there.
- New Sync, its folder picker, Skip Folders and Review Changes looked at with both kinds of navigation.

`make android-test`: 38 tests, none skipped, most over the real core.

**Not run by anybody:** a real phone; Android 13 to 16; a tablet; WebDAV and S3 from the app; TalkBack; a
sync that waits for Wi-Fi or power and then runs; a run longer than nine minutes without the foreground
service; an app update with syncs in place; a release build on Linux; a phone or a Windows-side emulator reached from WSL.

## Next step

1. On a new computer: `docs/guides/android-on-windows.md`, then `make android-test`, then
   `make android-walk` in an emulator. Done on the Windows PC on 2026-12-29.
2. A real phone, for a day, with a schedule: makers change when background work runs.
3. The text editor (SPEC §22.2). A first draft was taken out, because text typed and not saved was lost
   when Android ended Ferry. An unsaved text has to be kept, and for a file in a vault never in the clear.
4. A schedule in deep sleep, if waiting for a maintenance window proves too late on a real phone.
5. The tablet layout, then Google Drive.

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
make android-walk           everything Ferry does, from a fresh install, in an emulator (first: make
                            stores-up). APK=<file> walks any APK, a signed release too; LONG=1 adds a
                            schedule with the phone asleep (a quarter of an hour); ONLY=vault,options
                            does what is needed first, then those steps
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
| `ui/` | Screens by area. `ui/common` has the rows, dialogs and permission questions every screen uses |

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
| Is the release key backed up? It exists on the two development machines only (`android/README.md`, "The release key") | Both files, in two places away from both, now: without them no installed Ferry can be updated |
| "This Phone" is one location holding all shared storage | Yes: it is what every Android file manager shows |
| New folders for syncs go in `Ferry/` in shared storage | Yes: other apps can open them, and they are in one spot |

## Risks

- Phone makers that stop background work whatever Android says. Hence the battery exemption, and an
  overdue sync that says so.
- Some people will refuse All Files Access. Then only servers and hidden folders work.
- Registering as a developer for apps outside Google Play (D-18) is the owner's, and takes time.

## Proposed for others' files

- **CI** (`.github/`): Android's part starts by itself when `android/settings.gradle.kts` is on the
  branch. After its JDK step it should run `make android-setup-build`; keep
  `make android-build android-test android-lint`; add `make android-build CONFIG=release` and
  `make android-verify UNSIGNED=1`; cache `~/.gradle/caches`, `~/.gradle/wrapper` and `core/target`.
  `release.yml`'s `check` step runs `make check`, which then includes Android's lint and tests, so it
  needs the same setup step.
- **`scripts/check-words.py`** does not read `android/app/src/main/res/values/strings.xml`. It should:
  three retired phrases had got in, found and mended by hand on 2026-12-28.

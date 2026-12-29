# Handoff: android

Where the Android app stands, and how to go on with it from nothing but this repository. Who works on
what, and how core changes are asked for: `two-machines.md`. Setting up a Windows computer:
`docs/guides/android-on-windows.md`. ROADMAP §2 phase 4 is the full list; this is the order.

## Where each milestone stands

| # | Milestone | State |
|---|---|---|
| 1 | Tools: `make android-setup`, `make doctor`, versions pinned | Done on the Mac, and the build tools on Ubuntu 24.04 (below) |
| 2 | Build: Gradle project, bindings, native libraries, tests, lint, unsigned release APK | Works on the Mac. The signed release build passes the walk below |
| 3 | First app: core, Keystore, Browse, the phone's storage, SMB | **Works in the emulator** (Android 17, 16 KB pages) against the Samba container. WebDAV and S3 have forms but were never tried |
| 4 | New Sync in three taps, a run, its status | **Works in the emulator.** The review screen, for a run that needs approval, compiles and has never been seen |
| 5 | Background: WorkManager, foreground service, notifications, battery exemption | Not started. A sync runs only while Ferry is open |
| 6 | File work: copy and move, transfers, share, viewers, editor, search | Not started. A file opens in another app |
| 7 | Vaults, Google Drive, conflict and trash screens, a sync's options, skipping a folder | Not started. The core has all of it |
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
- `make android-test` had begun compiling the core when time ran out. **No unit test has run on Linux,
  and `make android-libs` and `make android-build` were not started there.**

A container shows nothing about WSL itself, an emulator, or a phone.

**Not run by anybody:** a real phone; Android 12 to 16; a tablet; WebDAV and S3 from the app; the review
screen; TalkBack; the unit tests and native build on Linux; anything on Windows.

## Next step

1. On a new computer: `docs/guides/android-on-windows.md`, then `make android-test`, then
   `make android-walk` in an emulator. If the walk passes there, everything above holds there too.
2. Make a run that needs approval (the same file, different in the two folders, before the first run) and
   look at the review screen.
3. Then milestone 5. The core decides what is due: `runDueUntil`, `syncStandings`, `takeNotices`
   (SPEC §5.7, §20.3, §21.4). A worker calls the first, shows the notices, and asks to be started again
   at the time the report names.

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
make android-walk           fresh install to a synced folder, in an emulator (first: make stores-up).
                            APK=<file> walks any APK, a signed release too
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
- Android can keep a schedule, so once milestone 5 is there Ferry may promise one.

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

## Proposed for others' files

- **CI** (`.github/`): Android's part starts by itself when `android/settings.gradle.kts` is on the
  branch. After its JDK step it should run `make android-setup-build`; keep
  `make android-build android-test android-lint`; add `make android-build CONFIG=release` and
  `make android-verify UNSIGNED=1`; cache `~/.gradle/caches`, `~/.gradle/wrapper` and `core/target`.
  `release.yml`'s `check` step runs `make check`, which then includes Android's lint and tests, so it
  needs the same setup step.
- **`scripts/check-words.py`** does not read `android/app/src/main/res/values/strings.xml`. It should:
  three retired phrases had got in, found and mended by hand on 2026-12-28.

# Handoff: android

Where the Android app stands, and how to go on with it from nothing but this repository. Who works on
what, and how core changes are asked for: `two-machines.md`. Setting up a Windows computer:
`docs/guides/android-on-windows.md`. ROADMAP §2 phase 4 is the full list; this is the order.

## Where each milestone stands

| # | Milestone | State |
|---|---|---|
| 1 | Tools: `make android-setup`, `make doctor`, versions pinned | Done on the Mac. Written for Ubuntu, **not yet run there** |
| 2 | Build: Gradle project, bindings, native libraries, tests, lint | **Works on the Mac** (2026-12-28): debug APK for `arm64-v8a` and `x86_64`, unit tests, lint. The release build and `android-verify` have not been run |
| 3 | First app: core, Keystore, Browse, the phone's storage, SMB | Written and compiled. **Never opened on a phone or emulator** |
| 4 | New Sync in three taps, a run, its status, review when it asks | The logic is proven by unit tests over the real core; the screens have never been opened |
| 5 | Background: WorkManager, foreground service, notifications, battery exemption | Not started. A sync runs only while Ferry is open |
| 6 | File work: copy and move, transfers, share, viewers, editor, search | Not started. A file opens in another app |
| 7 | Vaults, Google Drive, conflict and trash screens, a sync's options, skipping a folder | Not started. The core has all of it |
| 8 | Tablets with two panes, configuration export and QR, automation receiver | Not started. Wide screens get a side rail only |
| 9 | Release key (the owner), `android-release`, registration, fingerprint | Waits for the owner. `android-release` refuses without a key |

## What has been run

On the Mac, 2026-12-28:

- `make android-setup-build`: installs what is missing, and does nothing the second time.
- `make bindings-kotlin`, `make android-build`: a debug APK of 130 MB (debug builds
  of the core, twice), both libraries aligned to 16 KB.
- `make android-test`: 15 tests, none skipped. Three start the real core: the phone's storage becomes
  one location; New Sync makes a sync that copies a file, and a second run copies one back; a hidden
  folder is named after its sync. The storage there is a folder on the Mac, not a phone's.
- `make android-lint`: passes, warnings counted as errors.

**Not run by anybody:** the app on an emulator or a phone; its connection to a NAS; the Keystore
(`KeystoreTest` needs a device); `android-emulator`, `android-run`, `android-connected-test`,
`android-screenshot`; the release build and its shrinking; anything on Linux or Windows.

## Next step

1. `make android-emulator android-run` (or a phone), and look at every screen. Expect faults: nobody
   has seen one yet.
2. Add the Samba container (`make stores-up`) as an SMB server at `10.0.2.2`, port 11445, make a sync
   with a folder on the phone, and check the files on both ends. Then write that as a connected test.
3. `make android-build CONFIG=release android-verify UNSIGNED=1`. Shrinking can remove what JNA looks
   up by name; the rules are in `android/core/consumer-rules.pro`.
4. Then milestone 5. The core decides what is due: `runDueUntil`, `syncStandings`, `takeNotices`
   (SPEC §5.7, §20.3, §21.4). A worker calls the first, shows the notices, and asks for the next wake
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
make android-verify UNSIGNED=1   alignment and contents of a release build
```

`CARGO_JOBS=4` limits cargo. `CARGO_TARGET_DIR`, `GRADLE_USER_HOME` and `ANDROID_AVD_HOME` move the
three big folders to another disk. The first build of the core takes minutes; later ones seconds.

## How the app is put together

| Folder in `android/app/src/main/kotlin/com/roadwaffle/ferry/` | Holds |
|---|---|
| `runtime/` | One of each for the process: `FerryRuntime` starts the core, `Ferry` holds it, `Places` the locations, `Syncs` every sync's state, `KeystoreSecretStore` the passwords, `DeviceMonitor` network and power |
| `words/` | Errors, sync states and guards as people read them. Same meaning as the iPhone app's `FerryError+Words.swift` and `SyncWords.swift` |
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
  against 37.2 and still targets 37.
- Google's Linux NDK, `aapt2` and emulator exist only for x86_64.
- Google's download page lists no checksum for the command-line tools. The pinned SHA-256 is of a file
  whose SHA-1 matched Google's SDK repository list.
- `runCatching` also swallows being cancelled. Use `quietly` (`runtime/Quietly.kt`).
- `android/settings.gradle.kts` turns Gradle on in `make lint`, `make test` and CI for everyone.

## Decisions for the owner

| Question | Recommendation |
|---|---|
| The release key: only the owner makes it (`android/README.md`, "The release key") | Before the first APK leaves this computer: an app signed with another key cannot be updated |
| "This Phone" is one location holding all shared storage | Yes: it is what every Android file manager shows |
| New folders for syncs go in `Ferry/` in shared storage | Yes: other apps can open them, and they are in one spot |

## Risks

- Phone makers that stop background work whatever Android says. Hence the battery exemption, and an
  overdue sync that says so.
- Some people will refuse All Files Access. Then only servers and hidden folders work.
- Registering as a developer for apps outside Google Play (D-18) is the owner's, and takes time.

## Proposed for others' files

- **CI** (`.github/`): the Android job starts by itself when `android/settings.gradle.kts` is on the
  branch. After its JDK step it should run `make android-setup-build`; keep
  `make android-build android-test android-lint`; add `make android-build CONFIG=release` and
  `make android-verify UNSIGNED=1`; cache `~/.gradle/caches`, `~/.gradle/wrapper` and `core/target`.
  `release.yml`'s `check` job runs `make check`, which then includes Android's lint and tests, so it
  needs the same setup step.

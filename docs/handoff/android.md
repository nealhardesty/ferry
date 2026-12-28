# Handoff: android

The plan for the Android app, and where it stands. ROADMAP §2 phase 4 is the list; this is the order.

## Milestones

| # | What | What it proves |
|---|---|---|
| 1 | Tools: `make android-setup`, `make doctor`, versions in `scripts/toolchain.env` | A new machine gets everything with one command, and nothing is needed in a shell profile |
| 2 | Build: Gradle project, `bindings-kotlin`, `android-libs`, build, test, lint, verify | The real core builds for both architectures at 16 KB, and Kotlin calls it in unit tests on the Mac |
| 3 | First app: starts the core, secrets in the Keystore, Browse, on-device storage, SMB | Files on a phone and on a NAS, through the real core |
| 4 | New Sync in three taps, a run, its status, review when it asks | The gate's first half: a phone keeps a folder the same |
| 5 | Background: WorkManager, the foreground sync service, notifications, battery exemption | It works with nobody looking |
| 6 | File work: transfers, share, open with, viewers, editor, search | Parity with the iOS app's Browse |
| 7 | Vaults, Google Drive, conflicts and trash screens, per-sync options | Parity with the iOS app's Syncs and Locations |
| 8 | Tablets with two panes, configuration export and QR, automation receiver | The rest of phase 4 |
| 9 | Release key (the owner), `android-release`, registration, fingerprint | An APK on GitHub Releases |

## What Android must match in the iOS app

New Sync in three taps, defaults the same. Sync now with one tap. A first run that starts at once and
asks only when it is risky. One confirmation at most. Success is quiet. "Favorites" keeps its heading
when it is empty. A waiting sync is never called failed. The words are README's, checked by
`make docs-lint`; error headlines are those of `FerryError+Words.swift`.

## What differs (SPEC §20.5)

- One permission, All Files Access, in place of folders chosen one by one: the phone's whole storage
  is one location, "This Phone". New folders for syncs go in `Ferry/` there.
- Schedules can be kept (WorkManager, a foreground service), so Android promises them.
- Android 17 asks before an app may reach the local network. Ferry asks at the first server.
- No Files provider in the first release: with All Files Access, other apps already see the folders.

## Risks

- Phone makers that stop background work whatever Android says. Mitigation: the battery exemption,
  and an overdue sync that says so.
- All Files Access is why Ferry is not on Google Play (D-07), and some people will refuse it. Then
  only hidden folders and servers work, and the app says that.
- Registration of developers for apps outside Google Play (D-18) is the owner's and takes time.
- FUSE storage has no reliable file IDs or modified-time setting on some phones: V rows in ROADMAP §3.

## Decisions for the owner

| Question | Recommendation |
|---|---|
| The release key: only the owner may make it. How: `android/README.md`, "The release key" | Make it before the first APK leaves this machine; an app signed with another key cannot be updated |
| "This Phone" is one location holding all shared storage, added once access is allowed | Yes: it is what every Android file manager shows |
| New folders for syncs go in `Ferry/` in shared storage | Yes: visible to other apps, and in one spot |
| The editor named in ROADMAP (Sora Editor) is LGPL 2.1. It is not GPL, but the rule is worded "no GPL or AGPL" | Decide when milestone 6 starts; until then nothing depends on it |

## Proposed for others' files

- **CI** (`.github/`, ops-shards): the Android job starts by itself when `android/settings.gradle.kts`
  lands. It should run `make android-setup-build` after its JDK step (NDK, platform, build tools, Rust
  targets, `cargo-ndk`), cache `~/.gradle/caches`, `~/.gradle/wrapper` and the cargo target folder, and
  keep `make android-build android-test android-lint`, adding `make android-verify UNSIGNED=1`
  after `make android-build CONFIG=release`. `release.yml`'s `check` job runs `make check`, which will
  then include Android's lint and unit tests, so it needs the same setup step.
- **`mk/bindings.mk`** (not this agent's file): the stubs of `bindings-kotlin` and `android-libs`
  should call the script that is now there. The recipes, replacing each `$(call pending,…)` line:
  `@$(SCRIPTS)/bindings/kotlin.sh bindings` and `@CONFIG=$(CONFIG) $(SCRIPTS)/bindings/kotlin.sh libs`.
  Until then those two targets still say "pending"; `make android-build` and `make android-test`
  call the script themselves and do not need them.

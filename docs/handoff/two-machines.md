# Handoff: one repository, two machines

Written by the supervising session on the Mac, 2026-12-28, for whoever continues the Android app on
the Windows machine. Read this first, then `android.md`, which says where the code stands and what
to do next. Everything needed is in the repository; nothing in a chat or on the Mac is.

## Who does what

| | Mac | Windows machine |
|---|---|---|
| Works on | `apple/`, `core/`, `mk/ios.mk`, `scripts/ios/`, TestFlight, versions, `ROADMAP.md` | `android/`, `mk/android.mk`, `scripts/android/`, `scripts/bindings/kotlin.sh`, the Android parts of SPEC §20 and ARCHITECTURE |
| Cannot do | | Build or test anything of Apple's |
| Branch | Its own, from `master` | Its own, from `master`, such as `android` |
| Reaches `master` | By pull request | By pull request, with `make android-build android-test android-lint` passing |

- Merge `master` into the Android branch often: the core's interface to the apps (`ferry-ffi`) grows
  every few days.
- Both machines edit shared documents only in the sections their work belongs to.
- The rules in AGENTS.md about a shared checkout apply on each machine among its own agents. The two
  machines share nothing but GitHub.

## When Android needs something from the core

The core is shared, and the iPhone app breaks when its interface changes shape. So:

1. Add a row to the table below, in the Android branch, and say it in the pull request.
2. The Mac side makes the change, with its tests, and merges it to `master`.
3. A small fix that Android cannot wait for may be made on the Windows machine: in a pull request of
   its own, additive only, with `make core-test core-lint` passing. The Mac side builds the iPhone app
   on it before it is merged.

| Wanted | Why | State |
|---|---|---|
| Nothing yet | | |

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
  sync. Setting up a sync offers the same. Being built on the Mac on 2026-12-28: see
  `skip-folders.md` when it exists, and do not build an Android version of the rule: the core has it.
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
and the release key. **The release key is made once, by the owner, and kept offline**
(`android/README.md`). It is never committed, and losing it means the app can never be updated.

## What nobody has proven, 2026-12-28

- That the core builds on Linux for the app: `make android-test`, `android-libs` and `android-build`.
  Setup and `make android-lint` passed in an Ubuntu 24.04 container; the tests ran out of time
  (`android.md`, "What has been run").
- That anything runs under WSL. No script has been tried on Windows.
- That Ferry works on a real Android phone, on a tablet, or on Android 12 to 16. It has run in an
  emulator with Android 17, over the real core and against the Samba container (`android.md`).
- That an emulator on Windows can be reached from WSL as the guide describes.

Correct this list as soon as one of them is resolved.

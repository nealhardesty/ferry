# Handoff: supervisor, 2026-12-31

Every agent was stopped at about 10:00 at the owner's request. Read this first, then `parity.md` and the handoff of
the part you pick up. **The Mac does iPhone, iPad, the core and iOS releases. The Windows PC does Android**
(`two-machines.md`): leave `android/`, `scripts/android/`, `mk/android*.mk` and `android.md` to it.

## Where things stand

| | |
|---|---|
| TestFlight | **0.11.0 (731)**, VALID, built from `e002461`: the PDF reader, files close when their vault locks |
| Not uploaded | 0.10.1 (688), overtaken by 0.11.0. `Ferry-0.11.0-701.ipa` must never be uploaded: it is an older state |
| `master` | `157f555` and this page: 0.11.0 as shipped, with everything the PC had pushed (`android-pdf`, `eb98651`) |
| CI on `157f555` | Core, Android, iOS build, lint and documents passed. The two iPhone test groups had not finished |
| Android | **0.11.0 (740)** is published, `apk-v0.11.0` from `561c78b`. 0.10.0 had two privacy faults, which it mends |
| Next iOS build | 0.12.0, branch `ios-pdf-2` at `6684997`, pushed. Not finished: below |

## Next: 0.12.0

`ios-pdf-2` holds `master` `157f555` and the second stage of the reader: Continue Reading, Show as Text, Read Aloud,
paper colors, Reading Options, search in scans, Save or Print Pages, scrolling by itself. `ios-pdf.md` has the detail and
ten minutes of trials that need a real device.

**Results so far**

- iPhone, before the film work: 676 unit tests passed; 72 interface tests passed, 1 failed
  (`testTheArrangementIsChosenAndTheDividerDragged`). It was mended, with `PaneDivider.swift`, and has passed on both since.
- iPad: 15 of 16 of the new interface tests passed. The other found a fault in Save or Print Pages (a tap put the cursor
  before the old number), mended since.
- The film work, commit `6684997`, was saved when the agent was stopped. Its trials passed on both devices, and
  `FilmFlowTests` on the iPad; those tests were then made stricter, and that form has not run. I read the change; nobody else has reviewed it.

**To do, in order**

1. `FilmFlowTests` as it is now, on an iPad.
2. Read the branch's difference to `master`. It has not had a review as a whole.
3. Lints, `make core-test`, then the full iPhone and iPad set on the one commit that ships.
4. Merge into `master`, set the version, `CHANGELOG.md`, tick ROADMAP §4.6, add rows to `parity.md` for Android.
5. Release: below. The owner's standing wish is that a build goes up when its tests pass.

**A film as Ferry is left.** 0.11.0 goes on in a small window on an iPad simulator, and the owner has been told that
0.12.0 keeps that. A film in a vault never does. The owner was asked to try 0.11.0 on a real iPad; no answer yet.

**Known, not explained**

- A choice in the reader's "…" menu was lost 2 times in 17 on an iPad, at its first opening in a new pane, and 0 in 112
  tries later (SPEC §27, 2026-12-31, on the branch).
- XCTest sometimes waits a minute at every step (SPEC §27). New File, Text brought it about in 3 of about 125 runs.

## After that

1. What iPhone and iPad owe, in `parity.md`. That usually goes before new features.
2. ROADMAP §4.7, wanted by the owner in this order: files and syncing over SSH (begin with a trial of russh and
   russh-sftp on both platforms), a simple terminal (SwiftTerm; termlib on Android), then mosh, **written by us**. Nobody
   who works on it, agents included, may read the source of mosh or of a client made from it.
3. SD cards and USB drives: on Android it is planned; on iPhone and iPad a trial with a real drive is owed.

## How to release for iPhone and iPad

In the checkout `../ferry-release`, on the exact commit that was tested, with nothing changed in it:

```
export IOS_SIGNING=account IOS_BUILD_DIR=/Volumes/WALRUS_EXTERNAL/dev/ferry-release-build
export CARGO_TARGET_DIR=/Volumes/WALRUS_EXTERNAL/dev/ferry-release-target CARGO_BUILD_JOBS=6
make ios-release-check && make ios-archive && make ios-export && make ios-validate
make ios-upload && make ios-status      # until it says VALID, about five minutes
```

The build number is the count of commits. `apple/Config/Signing.xcconfig` is copied in by hand and never committed.

## What costs time if nobody tells you

- Run `make ios-strings-check` **before** `make ios-test-plan`. It builds the app again, and tests then fail for no reason.
- Never two `make ios-*` builds in one checkout at once. At most three simulators; fewer below 25% free memory
  (`memory_pressure -Q`). The internal disk is nearly full: large folders go on the external one.
- The full set takes about 2.5 hours. The scripts that share it among simulators are in
  `../ferry-test-tools/r11` (`queue.py`, `worker.sh`, `watch.sh`), outside the repository.
- After every run look for new `Ferry-*.ips` in `~/Library/Logs/DiagnosticReports`. The last one of a real fault is
  2026-12-30 18:11. The two of 2026-12-31 (06:29, 06:38) are trial builds put together from two states.
- A push to `master` cancels a CI run that still waits, so push seldom. GitHub is often without a Mac for a long time.
- The watch for the PC's pushes is stopped: `git fetch`, then look at `origin/android*` against `master`.
- **Never push the branch `android-drive`**: one of its commits names something private.

## Waiting for the owner

- Try a film on a real iPad with 0.11.0: play, Home Screen. Does it go on in a small window?
- Should a vault's file be covered in the app switcher also when App Lock is off?
- Keep the name Ferry, and which domain?
- Sign the Firebase tool out of Google and delete it? Nothing uses it any more.
- Back up the two files of the Android signing key. Sign in to Google Drive in Ferry once more on iPhone and iPad.
- A week of nightly syncs, for phase 3. Google's registration for apps outside the Play Store.

## Left on this Mac

- Containers for tests are running (Samba, WebDAV, S3, Gitea): `make stores-down git-stores-down` stops them and deletes their test data.
- Worktrees `../ferry-wt-*`, `../ferry-release`, `../ferry-review`, and build folders beside them. Only `ferry-wt-ios-pdf`
  (`ios-pdf-2`) and `ferry-release` are needed. Before removing another, look for commits `master` lacks.
- Simulators `pdf-iphone` and `pdf-ipad`, shut down. Nothing keeps the Mac awake any more.

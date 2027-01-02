# Handoff: supervisor, 2027-01-01

Read this first, then `parity.md` and the handoff of the part you pick up. **The Mac does iPhone, iPad, the core and iOS
releases. The Windows PC does Android** (`two-machines.md`): leave `android/`, `scripts/android/`, `mk/android*.mk` and
`android.md` to it.

## Where things stand

| | |
|---|---|
| TestFlight | **0.13.0 (907)**, VALID, uploaded 2027-01-01, built from `6a18d7ac`. Before it 0.12.0 (789), from `408d4d1` |
| Never upload | `Ferry-0.11.0-701.ipa`: an older state |
| `master` | 0.13.0 (907) as shipped, merged with the PC's 0.13.0 for Android. Nothing under `core/` or `apple/` differs from `6a18d7ac` |
| Android | **0.13.0 (911)** is published, `apk-v0.13.0` from `1bba519`; **0.12.0 (798)**, `apk-v0.12.0` from `12eae24`, is before it. 0.9.0 to 0.12.0 kept the name of a vault's folder on the phone, which 0.13.0 mends and removes. It has no screens for SSH yet |
| The daemon | Branch `daemon`, not on `master`: steps 1 and 2 done, step 3 built and its last checks owed, step 4 (the screen) not begun |
| CI | On `157f555` the second iOS group failed in `restless` and `forgotten`, the two tests below. No whole green run of both iOS groups since |

## What was run for 0.13.0 (907)

- The full set on `6a18d7ac`: iPhone 984 passed, 0 failed, 17 skipped; iPad 989 passed, **2 failed**, 10 skipped. No crash.
  Core: 1,815 passed. Real servers in containers: 125 for the stores and SSH, 10 for mosh. Android: built, tested, linted.
- The 2 failures (`IntegrationFlowTests`, "the app never said that the test's folders are made") gave up while the core was
  still starting. Their group then passed 5 times of 5; the first of those starts was slow as well.
- **Why: a debug build loads the core, 178 MB, from the build folder, not from the app.** That folder is on the external disk.
  The same app, ten starts in turns: 1.3 to 1.4 s with the core on the Mac's own disk, 6.0 to 7.5 s from the external one.
  0.12.0 (789) is as slow there: 45 s, and once over 100 s. That those longest ones come from other heavy use of the disk is
  likely and was not shown. A release build carries the core inside the app.
- `search_thumbs.rs` failed once under load (two tests with waits of 20 and 40 ms), then 39 times of 40 passed. To be made
  independent of the Mac's speed.
- A first run, on `0b25e746`, was stopped for a fault against SPEC §7: a connection or a folder led to another place kept the
  sync's memory of the old one. Mended in `3686e8aa` (`elsewhere.rs` in ferry-db and ferry-ffi).
- Not tried: any real iPhone or iPad, VoiceOver by ear, mosh over a real sleep or a change of network (V-50).

## What was run for 0.12.0 (789)

- The full set on `408d4d1`: iPhone 883 passed, 0 failed, 17 skipped; iPad 890 passed, 0 failed, 10 skipped. No crash. One
  iPad group (`AllSharesFlowTests`) was run again whole, since the simulator had not started the app during an install.
- Simulators only, no real iPhone or iPad.
- The nightly run of 2027-01-01 failed on seed 1798803652 (issue 16). The test was wrong, not the engine, and is corrected: a
  `.syncignore` that no longer speaks was taken for one that does. The 2,010 histories from that night's first seed on pass.

## What was run for 0.12.0 (779)

- The full set on `e013af1`: iPhone 875 passed, 1 failed, 17 skipped; iPad 882 passed, 1 failed, 10 skipped. Both failures
  were faults of the tests (`testTheSameFileInTwoPanes`, the vault test's wait for "locked"), mended, then passed 5 times of 5 on
  each device. The app's code and the core have not changed since; only tests and documents have, and the full set was not run again.
- `PDFReaderTests/restless` and `forgotten`, the app started anew each time: 5 rounds of 6 passed, **one ended in a crash**
  (below). Six fresh rounds then all passed, and the owner had made that the condition for shipping, knowing of the crash.

## Known faults of 0.12.0 (779): 1 to 4 are mended in (789)

1. **PDFKit could end the app** as a document was given to one more view while its pages were drawn. Mended: each view draws
   its own copy (SPEC §27, 2026-12-31, with the cause).
2. **PDFKit stood still for good** after about 95 documents in a short time, and with a copy for each view after about 30.
   Mended: pages with text are not searched for forms any more. `restless` 168 times in one process, `forgotten` 8 times
   in the same one, and six rounds with the app started anew all passed, with no crash; at most 36 threads there.
3. After a vault locked, its row in the sidebar said "unlocked" for a second or two. Mended; its test passed 20 times of 20.
4. **Closing a PDF just after Trim Margins was switched could end the app.** Found by the full run after 1 to 3 were mended, and
   mended too: pages are cut only in a document that no view shows (SPEC §27, 2027-01-01). Its test closes 72 files at that
   moment; 10 times on each device, no crash.
5. A choice in the reader's "…" menu was lost 2 times in 17 on an iPad, and 0 in 112 tries later. Not explained (SPEC §27).

Not tried on a device: the ten minutes in `ios-pdf.md`. After a move or a rename a scanned PDF needs Recognize Text again.

## After that

1. **The backup of the configuration**, asked for by the owner as the next thing: the core, then iPhone and iPad, then Android
   on the PC. ROADMAP §4.8 and SPEC §13 as they stand on branch `daemon`. The passphrase is offered and never forced.
2. Ferry on a computer, without windows: the daemon and its screen, branch `daemon`. Beside the first.
3. What iPhone and iPad owe, in `parity.md`, and what the PC asks of the core, in `two-machines.md`.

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
  `../ferry-test-tools/r14` (`build.sh`, `full.sh`, `queue.py`, `worker.sh`, `watch.sh`), outside the repository; `disks.py`
  there times a start with the core on each disk; `again.sh` there repeats one test on a
  simulator of its own.
- After every run look for new `Ferry-*.ips` in `~/Library/Logs/DiagnosticReports`. The newest now is
  2027-01-01 08:56, from a draft of a test.
- A push to `master` cancels a CI run that still waits, so push seldom. GitHub is often without a Mac for a long time.
- The watch for the PC's pushes is stopped: `git fetch`, then look at `origin/android*` against `master`.
- **Never push the branch `android-drive`**: one of its commits names something private.

## Waiting for the owner

- Try a terminal over mosh on a real iPhone: lock it for some minutes, go from Wi-Fi to mobile data.
- Try a film on a real iPad: play, Home Screen. Does it go on in a small window?
- Should a vault's file be covered in the app switcher also when App Lock is off?
- Keep the name Ferry, and which domain?
- Sign the Firebase tool out of Google and delete it? Nothing uses it any more.
- Back up the two files of the Android signing key. Sign in to Google Drive in Ferry once more on iPhone and iPad.
- A week of nightly syncs, for phase 3. Google's registration for apps outside the Play Store.

## Left on this Mac

- Containers for tests are running (Samba, WebDAV, S3, Gitea): `make stores-down git-stores-down` stops them and deletes their test data.
- Worktrees `../ferry-wt-*`, `../ferry-release`, `../ferry-review`, and build folders beside them. Only `ferry-wt-013`, `ferry-wt-daemon`
  and `ferry-release` are needed. Before removing another, look for commits `master` lacks.
- Simulators `pdf-iphone` and `pdf-ipad`, shut down. Nothing keeps the Mac awake any more.

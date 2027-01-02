# Handoff: supervisor, 2027-01-01

Read this first, then `parity.md` and the handoff of the part you pick up. **The Mac does iPhone, iPad, the core and iOS
releases. The Windows PC does Android** (`two-machines.md`): leave `android/`, `scripts/android/`, `mk/android*.mk` and
`android.md` to it.

## Where things stand

| | |
|---|---|
| TestFlight | **0.12.0 (789)**, VALID, uploaded 2027-01-01, built from `408d4d1`: 0.12.0 (779) with four faults mended (below) |
| Never upload | `Ferry-0.11.0-701.ipa`: an older state |
| `master` | 0.12.0 (789) as shipped, then a correction of one test of the engine, and this page |
| Android | **0.13.0 (911)** is published, `apk-v0.13.0` from `1bba519`; **0.12.0 (798)**, `apk-v0.12.0` from `12eae24`, is before it. 0.9.0 to 0.12.0 kept the name of a vault's folder on the phone, which 0.13.0 mends and removes |
| CI | On `157f555` the second iOS group failed in `restless` and `forgotten`, the two tests below. No whole green run of both iOS groups since |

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
  `../ferry-test-tools/r12` (`queue.py`, `worker.sh`, `watch.sh`), outside the repository; `again.sh` there repeats one test on a
  simulator of its own.
- After every run look for new `Ferry-*.ips` in `~/Library/Logs/DiagnosticReports`. The last one of a real fault is
  2027-01-01 03:48:36 (the fourth fault above).
- A push to `master` cancels a CI run that still waits, so push seldom. GitHub is often without a Mac for a long time.
- The watch for the PC's pushes is stopped: `git fetch`, then look at `origin/android*` against `master`.
- **Never push the branch `android-drive`**: one of its commits names something private.

## Waiting for the owner

- Try a film on a real iPad with 0.12.0: play, Home Screen. Does it go on in a small window?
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

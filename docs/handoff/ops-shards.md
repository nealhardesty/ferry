# Handoff: ops-shards

The iOS tests divided between simulators that run at once. How it works: ARCHITECTURE §13.5.

## What exists

| Part | Where |
|---|---|
| `make ios-test SHARDS=2`: builds once, tests on two simulators, one summary | `scripts/ios/shards.sh`, called by `app.sh` |
| The division, the check that every listed test ran once, the summary | `scripts/ios/shards.py` |
| `ios-test-plan`, `ios-test-shard`, `ios-test-merge`: the same in steps, for CI | `mk/ios.mk` |
| CI: `iOS build`, `iOS tests (1..3)`, `iOS` (adds up), `iOS lint and device build`; "CI passed" needs all of them | `.github/workflows/ci.yml` |

`SHARDS` is 1 when not given, and then nothing has changed. `ONLY`, `TIMES`, `SHOTS`, `DEVICE` and
`IOS_BUILD_DIR` work with shards too. Results: `$IOS_BUILD_DIR/shards/` (`summary.txt` names the
skipped tests as well; `shard-1.log`, `shard-1.xcresult`). `REUSE=1 SHARDS=2 scripts/ios/app.sh test`
tests again what was last built.

## Proven, and how

- `ONLY`, `SHOTS`, a failing test, one summary from two shards: small runs on this Mac.
- `plan`, `shard`, `merge` with nothing but the packed products (113 MB) in another folder, the
  build's own folder moved away: passes; with one shard left out, `merge` fails and names its tests.
- A missing test, a test run twice, an empty shard, a missing report, an xcodebuild that died:
  each makes `merge` fail (made-up reports).
- Interrupted (SIGTERM) twice in the middle: no process and no simulator was left.
- The full run: see "Measured".

## Measured

2026-12-28, commit `9deb936`, two shards on the 14-core, 24 GB Mac, with other agents' work running
(load 24 to 90):

| Device | Wall time, build included | Passed | Failed | Skipped | Run of listed |
|---|---|---|---|---|---|
| iPhone 18 Pro, serial, before (fewer tests) | 78 min | 534 | 0 | 15 | |
| iPhone 18 Pro, `SHARDS=2` | 62 min | 594 | 2 | 10 | 606 of 606 |
| iPad Pro 11-inch (M5), `SHARDS=2` | 72 min | 595 | 2 | 9 | 606 of 606 |

2026-12-29, commit `088d764` (version 0.8.0, with Git), the same Mac, measured durations in use:

| Device | Wall time, build included | Passed | Failed | Skipped | Run of listed |
|---|---|---|---|---|---|
| iPhone 18 Pro, `SHARDS=2` | 64 min | 635 | 2 | 12 | 649 of 649 |
| iPad Pro 11-inch (M5), `SHARDS=2` | 74 min | 636 | 4 | 9 | 649 of 649 |

- The iPad's shards took 72 min 20 s and 72 min 42 s: the measured times divide the tests evenly.
- All six failures were faults of the tests, seen on film. On both devices, two tests looked for the
  SMB row without scrolling, and the new Git section had pushed it down (`AllSharesFlowTests`,
  `SetupFlowTests`). On the iPad, `LocalFlowTests/testASlideshowMovesOnAndPlays` looked too seldom and
  accepted one picture only, and `SyncsFlowTests/testMoreOptionsHoldsTheRestAndAReviewedFirstRunWaits`
  tapped a row that only peeked over the sheet's edge, which closed the sheet.
- Two of the 12 skipped on the iPhone were the live Git tests, because the Git server's container was
  down for a minute; run again, both passed.

About the runs on `9deb936`:

- The two shards took 42 and 59 minutes, because most classes had only a guessed time. The measured
  times are now in `scripts/ios/test-durations.tsv`, and the same tests divide evenly.
- All four failures were faults of the tests. On iPhone: `SetupFlowTests/testAnSMBConnectionFailsItsTestThenPasses`
  (a swipe pulled the sheet away) and `SyncsFlowTests/testAConflictIsResolvedFromTheInbox` (two made-up
  conflicts of equal age changed places). On iPad: two in `StoresFlowTests` that retype the port (the
  number pad there is a popover, and a second tap only closed it).
- In CI, shard 1 of 3 ran on GitHub: 86 minutes, 202 tests, with one failure
  (`FerryTests/SyncActivityTests/gone`). Shards 2 and 3 got no machine. That runner takes about twice
  as long as this Mac. With the measured times each of two shards should need about 95 minutes of
  tests there, and the longest of three about 67 (estimates; the limit was 150, and is 240 since one of two parts was cut off on 2026-12-29).

## Not proven

- **All of the CI shards have never run in one try.** The build, one shard and the merge job have, and the
  merge failed as it should for the two shards that left no report. The time saved is not measured.
- **Machines are the limit in CI.** A job that gets no `xcode-27` machine in 15 minutes is cancelled
  ("not acquired by Runner"). Of three shards, the tries of 2026-12-28 and -29 got one, two and none,
  so there are now two; that has not run yet. The number is `SHARDS=` in the `iOS build` job and
  nowhere else. "Re-run failed jobs" runs only the shards that failed or got no machine, and keeps
  the build of the first try (seen). That the merge also takes the first try's reports is how GitHub
  documents it, and has not been seen here.
- `TIMES` with shards was not run.

## The Android job in CI

`Android` in `ci.yml` is one job on Ubuntu, and the only one that runs Gradle: `make setup-core
android-setup-build`, then `make android-lint android-test android-build`. Gradle's downloads and the
core's build are cached; the NDK and SDK packages are fetched every time. In `release.yml` the `check`
job (`make check` includes Android) and the `Signed APK` job have the same setup step. Neither
restores a cache: what is signed is built from what was fetched for it.

- It passed on its first run on GitHub (2026-12-28, 13 minutes, nothing cached). The same setup in
  `release.yml` has not been run. "CI passed" needs this job, so a fault in the setup holds up a merge.
- The release build (`make android-build CONFIG=release`, `android-verify UNSIGNED=1`) is not in CI:
  it has not passed anywhere yet. Add it to the last step of the job when it has.

## Surprises

- Three simulators at once are too many here: load average over 400 and 5 GB of swap, with other
  agents working. Two is the ceiling, and the script waits while more than three simulators would be
  booted on the Mac. It looks before it boots, so two people who look at the same moment can both
  go ahead: five were booted once.
- `xcodebuild -enumerate-tests` lists a base class with no tests (`FerryUITests/FlowTestCase`) as if
  it were a test, writes `testX()` where the result bundle writes `testX`, and answers a wrong
  `-only-testing` name with silence. `shards.py` handles all three.
- Under `set -euo pipefail`, `$(pgrep x | wc -l)` ends the script without a word when nothing is
  found. The wait for room did that on a Mac with no Android emulator, until `c74a4f6`.
- An iPad's sheet ends well above the end of the screen, and a row below its edge already exists. A
  tap at a place in a row that only peeks over the edge lands beside the sheet and closes it. The
  helper `reach` in `FlowTestCase.swift` looks at the list's own end on an iPad (2026-12-29).
- `xcodebuild test-without-building` installs the app again each time. If the run before left a Live
  Activity, the install ends it, and iOS starts Ferry for that ("Activity ended", `liveactivitiesd`) in
  the moment the test does. The test then gets a process without its launch arguments: Welcome over an
  empty real core. It took two of the first five repeats of a test that starts a sync (2026-12-29); the
  simulator's log showed the cause the second time. A new simulator for each repeat has no activity left over.
- In a script, a background job ignores Ctrl-C, so the xcodebuilds are ended by their process IDs.

## For the owner of ARCHITECTURE §11.3 and §12.3

Not mine to edit, and now out of date: the row of iOS targets (add `ios-test-plan`, `ios-test-shard`,
`ios-test-merge`, `ios-test-durations`), and the `ci.yml` row, which still has one iOS job. It should
say: iOS on `xcode-27`: `make ios-test-plan SHARDS=2` on one runner, `make ios-test-shard` on two,
`make ios-test-merge` on Linux, and `make ios-lint ios-build DEVICE=generic` beside them.

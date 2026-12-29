# Handoff: plain-words

The cleanup round after 0.5.0: one plain word per thing (the audit's group J), then the audit's
findings from the top (`docs/handoff/ui-audit.md`). Branch `simpler-setup`. Nothing is pushed.

## Where things stand

**Done**

- Terminology (J): README "Words Ferry uses"; every string of the app, the share extension, the
  widget, the Live Activity, notifications and Shortcuts; the eighteen Help pages; the guides; the
  command-line tool's help and output; the sentences the core hands the app; SPEC and ARCHITECTURE
  where they quote a label. `make words-check` is part of `make docs-lint` and passes.
- From the audit, fixed: A3, A4, A6, A7, A8, A17, A20, A21, B1, B2, C1, C3, D1, E1, E3, E7, E8,
  F1, I1, J. In part: A5, A9, A16, A18, A19, A24, C8, C10, E2, G1, I3, I5. From the last agent's
  open list: content ends above the status strip; existing locations above "A Folder from
  Files…"; a replaced Browse path shows the new folder.
- The CI failure of 2026-12-28 (`0cb1347`), and the two tests my own change to the picker broke
  (`c7bc6ed`).

**In progress**

- Nothing is half-written in the tree.
- Nine interface tests fail on an iPad and were not looked into. See "The gate".

**Not started**

- A15 (Don't Run): needs a core change that is not small. See "Asks".
- Everything marked *left* in the table below.

One thing the wording pass got wrong and a test caught: "Keep on This Device" on a server's
folder had become "Sync to On My iPhone", the same words as the one-tap sync beside it. It now
reads **Mirror to On My iPhone…** (it opens New Sync in Mirror mode).

## The glossary, and what was decided on the points the audit left open

README.md, "Words Ferry uses", is the glossary. Decisions:

- American spelling.
- **Remove** takes a location, connection, vault or sync out of Ferry and touches no file;
  **Delete** destroys a file.
- **Help**, not Handbook, in everything a person reads. Code identifiers (`HandbookTopic`, the
  `handbook-*.md` file names) stay.
- A sync joins **folders**: "the first folder" and "the other folder" (or "the other folders")
  only where direction matters (Mirror, Add Only). "Side", "place", "hub" and "target" are not
  shown.
- A run that waits for the person: state **Needs approval**; buttons **Review**, **Approve**.
  **Don't Run** is in the glossary and not in the app yet (A15).
- What a run would do: **changes**; **Preview Changes**, **Review Changes**.
- Conflict buttons: **Keep Both**, **Keep the Version in ‹folder›**. The rule for a sync:
  "Keep both", "Keep the newer version", "Keep the first folder's version", "Keep the other
  folder's version".
- A sync's main button, by state: **Stop**, **Turn On and Sync**, **Unlock “‹vault›” and Sync**,
  **Review Changes**, **Sync Now** (`SyncStart`, one table, unit-tested).
- A connection of which nothing is known: **Not checked yet** (was "Not tested yet").
- CLI: help text and output use the glossary; command, flag, code and JSON field names are
  unchanged. A script that reads the human output will notice: "done with problems", "needs
  approval", "off", headings PROBLEMS / FOLDER / STATUS / IN BACKGROUND, `first folder` /
  `other folder`.
- Shortcuts: the actions read **Sync Now** and **Sync Everything Due**. Their identifiers are the
  Swift type names (`RunSyncIntent`, `RunDueSyncsIntent`, …) and parameters are the property
  names; none changed. `IntentIdentityTests` reads the metadata the build extracts
  (`Ferry.app/Metadata.appintents/extract.actionsdata`) and fails if an action, parameter, entity
  property, result case or the order of the suggested shortcuts changes.

## How to check

```sh
make words-check     # fails on a retired word in the catalogues, Help pages, README, guides
make docs-lint       # runs it too
make ios-test ONLY=FerryTests/PlainWordsTests     # the unit tests of this round
make ios-test ONLY=FerryTests/IntentIdentityTests
```

The list of retired words is `scripts/words/retired.tsv` (pattern, tab, what to write instead);
phrases that are fine although they match are in `scripts/words/allowed.txt`. A part of a Markdown
file written for people who build Ferry opts out between `<!-- words-check: off -->` and
`<!-- words-check: on -->` (README uses it for "How it is built" and "Building").

## What exists now, and where

| Thing | Where |
|---|---|
| One alert for errors, with the next step as a button | `apple/Ferry/Shared/Setup/ProblemAlert.swift` (`ProblemStep`, `problemAlert`), `Problem` in `ProblemView.swift` (`title`, `locationId`, `retry`) |
| A sentence per refusal code | `apple/Ferry/Core/FerryError+Words.swift` |
| A sync's actions for rows, menus and its screen | `apple/Ferry/Features/Syncs/SyncActions.swift` (`SyncStart`, `SyncRowMenu`, `SyncQuestions`) |
| Unlock, then carry on | `SetupSession.unlock(_:then:)`, told by `UnlockVaultModel` |
| Sign In from anywhere | `SignInButton`, `ConnectionSignIn`, `ConnectionSignInSheet`, `SetupSheet.signIn` |
| Row actions in Settings | `connectionActions`, `vaultActions`, `locationActions` in `Shared/Setup/RemovalPlan.swift` |
| Quiet success | `SyncsSession.say(_:)` (the notice at the foot of the screen) |
| Unknown connections asked once | `SetupSession.checkUnknownConnections()` |

## The audit, finding by finding

*already* = fixed before this round. *fixed* = fixed here. *part* = some of it. *left* = not done.

| # | State | Note |
|---|---|---|
| A1 | already | ios-simpler |
| A2 | already | ios-simpler |
| A3 | fixed `87fa4f6` | One alert; Unlock, Sign In, Open Settings, Try Again as buttons; the code is a "Details:" line. Unlock and Sign In need the screen to say where it happened (`Problem(error, in:)`): Browse does; most Syncs and Settings screens still pass no location, so they show OK only. Try Again needs a `retry`, which no screen passes yet |
| A4 | fixed `87fa4f6` | 26 codes have their own sentence in Swift; no row was added to the core's `codes.rs` |
| A5 | part `ba5d8dc` | Edit is unavailable with "Read-only" or "Too large to edit". Save a Copy To… is not built |
| A6 | fixed `2215ad3` | Unit test `renameFromElsewhere` |
| A7 | fixed `31d02c0`, `07caddf` | Turn On and Sync in the row menu, the sync's screen and the folder menu; Stop is disabled with "is starting" while it cannot stop |
| A8 | fixed `31d02c0` | The line is a button: unlocks, then does what the menu would have offered |
| A9 | part | The refusal now reads "Those two folders overlap." Taken places can still be chosen |
| A10–A14 | left | Not looked at |
| A15 | left | Needs the core (see Asks). The glossary has Don't Run |
| A16 | part `07caddf` | Emptying the trash is not offered while a folder of the sync is in a locked vault. A server that is not answering is not detected before the attempt |
| A17 | fixed `1d57e6e` | Browse and Settings row menus, a waiting sync's screen, the unlock sheet; Google connections go to Google's page. Not on the Syncs list row |
| A18 | part `07caddf` | Now say why: a favorite that cannot be opened, Lock in a location's menu, Open on a conflict's version. The other eleven are left |
| A19 | part `486c2bc` | Start Syncing and Lock All Vaults Now say why. Add on a new connection is no longer disabled for want of a test (C1). The rest are left |
| A20 | fixed `07caddf` | Select is hidden on a search result. Rows inside an expanded folder were not checked |
| A21 | fixed `07caddf` | Only not-found offers removal; anything else is the one alert, with Unlock or Try Again |
| A22, A23 | left | |
| A24 | part `07caddf` | A run that waited or failed has the sync's main button. Problems rows and the changes screen are as they were |
| A25–A27 | left | |
| A28 | already | ios-simpler |
| A29 | left | |
| B1 | fixed `31d02c0` | Menu on the row in the list and the sidebar; Remove is a swipe too. Remove is also in the sync's toolbar menu (`07caddf`), and still at the foot of its screen |
| B2 | fixed `1d57e6e` | Menu and swipe on Settings rows. Remove is in the toolbar of a connection's and a vault's screen too (`07caddf`). Test and Edit are not in the row menu |
| B3–B19 | left | The Drive sign-out item of B19 too |
| C1 | fixed `ba5d8dc` | Add tests, then adds; stays with the report when the test fails |
| C2 | left | The SMB form still shows all its controls |
| C3 | fixed `486c2bc`, `c7bc6ed` | Opens in the folder the selection is in; **Locations** in the picker's bar goes to the list in one tap (favorites, recent folders, every location). Unit test `DestinationStartTests`; `testSelectingAndCopyingToAnotherLocation` checks where it opens |
| C4–C7 | left | |
| C8 | part `9292bd0` | The older picker lists existing locations first. It is still a second picker (I3) |
| C9 | left | |
| C10 | part | The strip item: content ends above the strip (unproven on a device, see below). The rest left |
| D1 | fixed `b35d494` | Unit test `trash`. The dialog itself has no interface test |
| D2–D4, D6 | left | |
| D5 | already | ios-simpler |
| E1 | fixed `e9c0ba6` | See "E1" below: the cause on the owner's phone was not established |
| E2 | part | The alert no longer prints the code as its message; a failed sync's screen still shows the code in small type |
| E3, E7 | fixed `7a84d57` | With J |
| E4, E5, E10 | left | |
| E6, E9 | already | ios-simpler |
| E8 | fixed `c18f9a4`, `8231626`, `95d603b` | Help pages checked against the Swift; eight claims left unverified are listed in the helper's report, copied under "Unproven" |
| F1 | fixed `e9c0ba6` | Trash "put back" and "moved to Files" are notices. The notice is drawn by the Syncs host, so it shows over the main window, not over Settings |
| F2, F3 | left | |
| G1 | part `486c2bc` | Add Location… at the end of both lists, over New Sync. The new place is listed, not chosen for you |
| G2 | left | |
| H1–H6 | left | ⌘R (Sync Now on the current folder) was already there (`FolderScreen.swift`, "Sync Now" key command); it now only runs syncs that are on, as before. Not tried on an iPad |
| I1 | fixed `31d02c0` | Unlock and Sync in the list, the sidebar, the sync's screen and the folder menu |
| I2 | left | |
| I3 | part | See C8 |
| I4, I6–I12 | left | |
| I5 | part | See B1, B2 |
| J | fixed `ee97f0c`, `7a84d57`, `6366787`, helpers' commits | |

From the last agent's open list:

| Item | State |
|---|---|
| A row under the status strip | fixed `9292bd0`: `contentMargins(.bottom, 56, for: .scrollContent)` on the tab view while the strip is up. Not looked at on a screen |
| Existing locations above "A Folder from Files…" in New Sync | fixed `9292bd0` |
| `BrowsePane.show` shows the old folder | fixed `9292bd0`: each pushed screen has the identity of its folder. No test drives it |
| Search points at the vault-here flow | left |
| ⌘R on iPad | already there; not tried |

## The CI failure of 2026-12-28 (`0cb1347`)

`LocalFlowTests.testTheStatusStripSitsAboveTheTabBarAndCoversNothing` failed on CI at "Show All
Syncs" after passing here. Cause, measured with a probe: the stand-in's sample run ends about
twenty seconds after launch, and the sheet was presented by the strip, which is removed when
nothing runs; the sheet went with it. Fixed in the app (the sheet is presented by `SyncsHost`,
`SyncsSession.showsRunning`, and stays), and the tests no longer race the sample
(`-FerryPreviewPace <ms>`). `testTheListOfWhatIsSyncingStaysWhenTheLastRunEnds` is the test of
the fault. Other tests that read the sample's running sync without setting its pace may have the
same race on a slow machine; none failed.

## The gate, at `c7bc6ed` (the last commit that changes the app)

Logs: `apple/build/logs/plain/gate/` (`summary.txt` first).

| Step | Result | Time |
|---|---|---|
| `make lint` | pass | 4 min |
| `make ios-lint` | pass | 3 s |
| `make ios-build` | pass | 3 min 40 s |
| `make ios-test`, iPhone 18 Pro | 534 passed, 0 failed, 15 skipped | 69 min 51 s |
| `make ios-test ONLY=FerryUITests DEVICE="iPhone 18 Pro Max"` | 63 passed, 0 failed, 9 skipped | 67 min 33 s |
| Five interface classes on iPad Pro 11-inch (M5) | **20 passed, 9 failed, 3 skipped** | 41 min 27 s |
| `make ios-release-check` | pass, "fit to archive" | 3 min 57 s |
| `make ios-build DEVICE=generic` | pass | 4 min 43 s |
| `make docs-lint` | failed in the gate, passes since `0dda1ce` | 1 min 21 s |

- The fifteen skips: eight tests that need the SMB, WebDAV and S3 containers (Docker was not
  running), one that needs a server with a certificate of its own, three iPad tests on an iPhone,
  three pictures of the Live Activity taken only with `SHOTS=`.
- **The iPad run.** `SmokeTests`, `LocalFlowTests`, `SetupFlowTests`, `VaultFlowTests` and
  `SyncsFlowTests` had not been run whole on an iPad before (the last round ran the three sidebar
  tests only; those three pass). Nine failed (`gate/ipad.log`): `testAboutShowsTheVersionFromTheCore`,
  `testAFolderInsideAPlaceIsASideNamedByItsPlace`, `testAStoppedRunIsReviewedAndApproved`,
  `testASyncIsMadeInThreeTapsAndRunsAtOnceThenTheDeleteGuardStopsARun`, `testAVaultIsASyncTarget`,
  `testAVaultIsMadeFilledLockedAndOpenedAgain`, `testMoreOptionsHoldsTheRestAndAReviewedFirstRunWaits`,
  `testOneTapOnAFoldersMenuMakesASyncAndItSyncs`, `testSomethingSharedToFerryIsAskedAboutAndFiled`.
  **Not known:** which are tests that assume an iPhone (several go Back with
  `navigationBars.buttons.firstMatch`, which on an iPad is the sidebar's button) and which are
  faults of the app on an iPad, mine or older. There is no earlier iPad run of them to compare with.
  This is the first thing the next agent should do.
- `make docs-lint` failed after `make ios-release-check` because it read the Markdown of the
  packages in `apple/build-release`. It skips that folder now.
- After `make ios-build DEVICE=generic` the core's framework holds the device's slice only, and
  `make ios-test` fails ("no library was found with identifier 'ios-arm64-simulator'") until
  `make ios-build` is run again.
- `make core-test` was not run by me; no file of the core changed in my commits after the helpers'
  (theirs: 1387 passed, 0 failed, 51 ignored).

## E1, "Not tested yet" after a passing test

Read, not reproduced: the core records "Connected" whenever a store of the connection answers
(`ferry-ffi/src/reach.rs`), and the app refreshes on the event. A connection is saved as unknown
even after the form's test passed. The fix here is on the app's side: after adding, and whenever
Settings › Locations opens, each connection still unknown is tested once and the answer kept. Why
the owner's NAS stayed unknown after a sync ran is still not known; if it says "Not checked yet"
again for more than a moment, that is a core fault in `reach.rs` or in which stores are watched.

## Surprises

- `xcodebuild` prints "error: the following command failed with exit code 0 but produced no
  further output" for a `SwiftCompile` step on most builds here, and the build then succeeds. I
  first took it for a result of editing sources during a build. It is not a failure by itself: read
  the last line of the log.
- A `[weak x]` capture of a value the enclosing closure already holds strongly is an error in this
  toolchain (`#ImplicitStrongCapture`).
- `status(of:)` and the core's `awaits_approval` both decide "needs approval" from the last run's
  result alone, not from whether an approval is still waiting. That is why Don't Run is not a small
  change.

## Unproven

See the final report; kept here so the next agent has it.

- Nothing in this round was looked at on a screen by a person. No screenshot was taken.
- The unlock-then-carry-on path, Sign In from an alert, Sign In from a menu, the rename alert, the
  remove dialog from a row menu, the conflict question with the trash off, Add-tests-then-adds
  against a real server: unit-tested where there is a rule to test, never driven end to end.
- Google's sign-in page from `ConnectionSignIn.google`: not run (needs an account).
- Help pages, left as they were and not verified (from the helper): the vault page's "no switch
  for skipping"; whether line-by-line comparison is available; `.ferryignore` and the order of
  filter sources; "keeps going past the half minute" (V-08); the Tailscale mark in Browse; the
  iPad sidebar buttons; PIN "6 to 12 digits" against the app's "six digits or more"; iCloud,
  sharing, git and moving pages.

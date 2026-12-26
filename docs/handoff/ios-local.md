# Handoff: ios-local (phase 3, the part that needs no new core call)

Branch `phase-3`, on top of `3aa9247`. Everything here is in `apple/`, `scripts/ios/`, and by hunk
in `SPEC.md` and `ARCHITECTURE.md`. No core call that `3aa9247` lacks is used.

## What exists

| Item | Where | State |
|---|---|---|
| One sidebar on iPad | `Features/Root/RootView.swift` (`.tabBarOnly`), `Features/Browse/BrowseRoot.swift` (`BrowseSplit`), `SidebarButton` at the end of `FolderScreen.swift` | Built, tested on an iPad simulator. SPEC §16.1 |
| Conflict's own screen | `Features/Conflicts/ConflictDetailView.swift`, `LineComparisonView.swift`, `Core/CompareCore.swift` | Built. Line comparison works over the stand-in core only (see Seams) |
| Issues, one sync's or all | `Features/Syncs/SyncIssuesView.swift`; the row at the top of `SyncsView` | Built |
| Trash by place and day | `Features/SyncTrash/SyncTrashView.swift` (`SyncTrashModel.days`, `restore(_ day:)`) | Built |
| App lock with a PIN | `Services/AppLock/` (`Scrypt`, `PinVerifier`), `Features/AppLock/` (`AppLockModel`, `LockScreenView`, `PinPad`, `PinSheet`), Settings › Security | Built. SPEC §14.3 |
| Share extension | target `FerryShare` (`apple/FerryShare/`), `apple/Shared/ShareInbox.swift`, `Features/Share/` in the app | Built; never run as an extension (see Unproven) |
| Tree and slideshow | `Features/Browse/FolderTree.swift`, `FolderTreeModel.swift`, `FolderSlideshow.swift` | Built. SPEC §17.4 |
| Handbook | new page `handbook-browse.md` (`HandbookTopic.browse`, 14 pages); `app-lock` and `conflicts` rewritten where they said "later" | Built |

## How to run and test

    make ios-build ios-test                                    # everything, iPhone 18 Pro
    make ios-test ONLY=FerryTests                              # unit tests
    make ios-test ONLY=FerryUITests/LocalFlowTests DEVICE="iPad Pro 11-inch (M5)"
    make ios-test ONLY=FerryUITests/AppLockFlowTests
    make ios-release-check                                     # the release build, both targets

Launch arguments added (debug builds only; all in `release-check.sh`'s list):
`-FerryShow tree|slideshow` (with `-FerryBrowse`), `-FerryBiometrics none|refuse|pin`,
`-FerryShareInbox sample` (one shared note with no place, in a folder of its own),
`-FerrySidebar open|closed`, `-FerrySyncs conflict:<id>` and `-FerrySyncs issues` (all syncs).

## What was run (2026-12-25 and 26)

- **The gate, `make ios-lint ios-build ios-test` on iPhone 18 Pro, at `f488ce6`: 375 passed,
  0 failed, 2 skipped, 5080 s** (about 85 minutes, of which the core's rebuild and the app's
  build were about 20). Before this work: 326 passed, 1 skipped, about 53 minutes. The two skips:
  the iPad sidebar test off an iPad, and the one that was skipped before.
- The gate was run five times in all. The four before each failed one or two tests, each a
  different one, each fixed and then repeated: the slideshow's hit areas and a Review button
  below the screen (`27da981`); two unit tests overtaken by the core (`06d312d`); a tap beside
  the tab bar (`da8c3f9`, then 5 of 5); the audit asking a vanished element its name
  (`f488ce6`, then 3 of 3).
- `make lint`: passed at `06d312d` (398 s) and again at the end.
- `make ios-release-check`: passed (453 s), and again at `f488ce6`. Both targets; the extension is embedded, carries the
  app's version and build, and does not link the core (533 KB).
- `make ios-build DEVICE=generic`: passed (333 s), and again at `f488ce6`.
- Whole interface suite on iPhone 18 Pro Max: 51 passed, 1 failed, 1 skipped (4124 s). The failure
  was the accessibility audit on the conflict screen (a compared line measured as a button, one
  point tall); fixed in `06d312d`, and `AccessibilityAuditTests` then passed three times over on
  the Pro Max (3 tests, 2105 s). The whole suite was not run again on the Pro Max after the fix.
- Repetitions, iPhone 18 Pro, `TIMES=3`: `FerryTests`, `LocalFlowTests`, `AppLockFlowTests`,
  `SyncsFlowTests/testAStoppedRunIsReviewedAndApproved`, `AccessibilityAuditTests`: 332 passed,
  0 failed, 2 skipped, each three times (4183 s).
- Repetitions, iPad Pro 11-inch (M5), `TIMES=3`: `LocalFlowTests`: 5 passed, 0 failed, each three
  times (1092 s). `AppLockFlowTests` passed once on the iPad in the run before.

Pictures: `apple/build/logs/sidebar-before/ipad-light/` (the two sidebars, landscape and
portrait) and `apple/build/logs/sidebar-after/ipad-light/` (one sidebar open and closed in both
orientations, Syncs at full width, and the new screens). Not in git.

Adapted to the core while it moved: `PreviewSyncRun.expire()` (the run's protocol gained it);
`BoundaryTests` expects the self-test's store row to begin "swift: 2 entries" (the core now adds
what iCloud answered); `ICloudTests.openDownloads` waits for the last access to be given back
(it failed once in four whole runs: the folder was still listing).

`SetupCore.setAppPin` and its stand-in are still declared and no longer called: the PIN is the
app's (`StoredPinVerifier`). Remove them when the core's PIN call is decided.

## Seams for the next iOS agent

- **Line comparison.** `CompareCore.compareConflict(_:)` is the whole seam. The live side is one
  function in `Core/LiveCore+Compare.swift`, which throws `NotBuilt.error("line-comparison")`;
  the screen then says it arrives in a later build and still shows both versions' beginnings.
  Map the core's result onto `LineComparison` there (`lines`, each with `kind`, the two line
  numbers and the text; `truncated`). Nothing else changes. `Shared/Text/LineDiff.swift` is a
  local comparison used by the stand-in; it could serve the live app in one line if the core's
  call is late, at the cost of reading both files whole into memory.
- **PIN in the core.** `PinVerifier` (in `Services/AppLock/PinVerifier.swift`) is the protocol;
  `StoredPinVerifier` is the app's implementation over the Keychain. A core call replaces the
  implementation, not the model. SPEC §14.3 says so; it wants a V row in ROADMAP §3.
- **Share inbox on a background wake.** `ShareInboxModel.collect(locations:)` is called from
  `BrowseServices`' presenter when the app is in front and unlocked. A background task can call
  the same function for parcels that name a place; it must not ask anything. SPEC §21.6 says it is not built.
- **Widgets** read nothing yet. `ShareInbox.container()` is where the app group container is
  found; a status file would sit beside `ShareDestinations.json`.

## What the first signed archive needs (nothing here contacted Apple)

1. An App ID for `com.roadwaffle.ferry.share` with the App Groups capability.
2. The existing group `group.com.roadwaffle.ferry` assigned to that App ID.
3. A provisioning profile for it (App Store distribution).

Automatic signing with an Admin key (`-allowProvisioningUpdates`, as `release.sh` already passes)
should make 1 and 3. Whether it does 2 unaided has not been run (ARCHITECTURE §12.2 says so; it wants a V row).
If `make ios-archive` stops on the extension's profile, assign the group to the new App ID on the
developer site and run it again. `make ios-export` then runs `inspect-ipa.sh`, which now fails a
package whose extension is missing, unsigned, signed differently, at another version, or outside
the group.

## Unproven

- **Face ID and Touch ID.** The simulator has no passcode and the tests use a stand-in device.
  Not proven on hardware: the system's biometric prompt with "Enter Ferry PIN" as its fallback
  button; that `domainState.biometry.stateHash` changes when a face is enrolled; that the
  Keychain record is unreadable while the device is locked.
- **The share extension as an extension.** It builds, is embedded, and passes
  `make ios-release-check`. It has never been opened from another app's share sheet: the
  activation rule, `loadFileRepresentation` for each kind of item, and the memory it uses for a
  large film are unproven. The inbox format and the app's side are unit-tested, and the app's
  side has an interface test over a seeded inbox.
- **The app group container in a signed build.** In the simulator `containerURL` answers
  without a signed entitlement. On a device it answers only when both targets are signed into
  the group.
- **Scroll speed of the tree on a device** with thousands of rows: the flattening is measured
  (10,000 rows), the drawing is a lazy `List`; no device measurement.
- **Slide Over and Split View widths** for the sidebar were not driven by a test: the simulator
  offers no command for them. At a compact width the iPad shows the iPhone's stack, by the same
  size-class test as before.
- **The sidebar's state across launches**: `@SceneStorage`; not tested, since the tests set it.

## Surprises

- **An accessibility identifier on a container replaces those inside it** when the container is
  not itself an element (a `ZStack`, a `Group`). `folder.slideshow` on the slideshow's `Group`
  renamed every control in it; `lock.screen` on the lock screen's `ZStack` did the same. A
  row's `item.<name>` (from `ItemInteractions`) likewise replaces a button's own identifier
  inside the row, so the tree's arrows are found by label ("Expand Photos").
- **The iPad's tab bar along the top is not a `tabBar` to XCUITest.** `app.tabBars.count` is 0;
  the three buttons are found by name. `FlowTestCase.go(_:to:)` already falls back to that.
- **Buttons that only carry a keyboard shortcut** (`.opacity(0)`, `accessibilityHidden`) are
  still in the test runner's tree.
- **The system's swipe from the edge does not reliably open a sidebar that is closed** with
  `columnVisibility = .detailOnly` and the system's toggle removed: in a test it worked in some
  runs and not others. `PaneArea` has a ten-point strip of its own that takes the swipe.
- **A view with a label and no trait is measured as a control** by the accessibility audit on
  some devices (the comparison's lines on the Pro Max, not the Pro): `.isStaticText` settles it.
- **Builds on this disk were slow on 2026-12-25**: `codesign` of the debug app took over three
  minutes reading files (`apple/build/logs/codesign-hang-sample.txt`), and each `make ios-test`
  first rebuilt the core while another agent was editing it. One attempt failed inside
  `core/crates/ferry-ffi` (someone mid-edit); the retry passed.

# Handoff: ios-seams

The iPhone and iPad app's side of `docs/handoff/core-seams.md`, and the app-side gaps of phase 2.
Written 2026-12-24. What was run, with counts, is at the end.

## What exists

| Item | Where | What it does |
|---|---|---|
| iCloud service | `apple/Ferry/Services/ICloud/` | `SystemCloudDrive` implements the core's `CloudDrive`: `CoordinatedAccess.swift` (an access is a thread parked in an `NSFileCoordinator` block until `end_access`), `CloudFacts.swift` (what the system says of an item → `CloudItem`, pure), `SystemCloudDrive.swift` (listing, download, evict, `NSFileVersion`, `ChangeBatcher`, `CloudWatcher` = `NSMetadataQuery` + `FolderPresenter`), `ICloudService.swift` (`ICloud.service`, `CloudService.attach(to:)`, and the debug `PretendCloudDrive`), `ICloudAccount.swift` (signed in? where is Ferry's folder?) |
| Order at start | `Core/LiveCore.swift` | `Core.start` → `cloudService.attach(to:)` (which calls `set_cloud_drive`) → only then `self.core = core`. Nothing can browse or `run_due` sooner |
| Rows and menus | `Features/Browse/FolderViews.swift` (`CloudMark`), `ItemActions.swift`, `FolderModel.swift`, `InfoSheet.swift` | `BrowseItem.cloud` drives the mark (in iCloud / downloading n% / download failed / not uploaded / uploading n% / upload failed), Download Now, Remove Download, the Get Info line. `ICloudFiles.decorate` and the app-side stand-in renaming are gone: the core lists real names |
| Thumbnails from the store | `Services/ThumbnailStore.swift` (`wants`), `Shared/Files/FileIcon.swift` | Every file asks where `store_has_thumbnails`; never a folder, a damaged file, or an iCloud file that is not downloaded |
| Search | `Core/PreviewWorld.swift` (`dressed`), `FolderModel.swift` | Hits carry mark, star, damage (the live core already did; the stand-in now does). "N hidden" is `hiddenCount - hiddenFerryOwn`; the second cached listing is gone |
| Skipping vault | `Shared/Syncs/SkippingNotice.swift`, `ConflictsView.swift`, `SyncTrashView.swift`, `SyncDetailView.swift`, `SyncEntry.swift` | The three conflict choices, Empty, "Delete Sync and Empty Its Trash", "Remove the Copies" are off, each with a note naming the vault and offering Unlock Normally. `SyncsSession` re-reads `syncs()` on `VaultLocked`/`VaultUnlocked` |
| Damaged rows | `Features/Browse/FolderScreen.swift` (`SelectionBar`, the Space shortcut) | Copy, Move, Compress, Share, Duplicate off with a damaged file among the chosen; a line says why; Delete and Rename stay |
| Words | `Core/FerryError+Words.swift` | Own headline and advice for `store.corrupt.damaged`, `sync.locked.skipping_unreadable`, `cloud.not-uploaded`, `icloud.unavailable`, `cloud.quota`. `.internal` no longer points at a log |
| Licence notices | `core/about.toml`, `scripts/ios/notices.sh`, `scripts/ios/notices.py`, `Features/Settings/AcknowledgementsView.swift` | `make ios-notices` → `apple/Ferry/Resources/CoreAcknowledgements.json` (git-ignored; 247 crates, 130 texts today). Settings › About › Acknowledgements lists them, searchable by name or licence. `release-check.sh` refuses a bundle without it |
| Diagnostic report | `Features/Diagnostics/DiagnosticReport.swift` | Settings › Diagnostics › Diagnostic Report: plain text, shown before sharing, no names or paths. Replaces "Export the Log…" and the "Log detail" picker, which promised a log the core does not keep |
| Test helpers | `apple/FerryUITests/FlowTestCase.swift` | `placed` (one look, never fails), `reach` rewritten on it, `set(_:on:)`/`turnOn` instead of `flip` |
| Tooling | `scripts/ios/sim.sh`, `scripts/ios/app.sh`, `mk/ios.mk` | A named default simulator; `ONLY=a,b`; pass/fail/skip counts; a run in which no test ran fails |

## How to run and test it

```
make setup                 # installs cargo-about 0.9 with cargo (pinned in scripts/toolchain.env)
make ios-notices           # the notices file alone; also runs before every ios-build
make stores-up             # three tests need the local S3/WebDAV/SMB servers
make lint ios-lint ios-build ios-test
make ios-test ONLY=FerryTests                                  # unit tests only
make ios-test ONLY=FerryUITests/SeamsFlowTests,FerryUITests/VaultFlowTests TIMES=3
make ios-test DEVICE="iPhone 18 Pro Max"                       # the other screen size
```

Launch arguments added (debug builds only; `release-check.sh` looks for each in the binary):

| Argument | Does |
|---|---|
| `-FerryICloud pretend` | (existed) now also hands the **real core** `PretendCloudDrive` |
| `-FerryICloudSeed YES` | Fills the pretend folder: `Notes.txt` here, `Minutes.txt` in iCloud only, `Draft.txt` not uploaded, `Plan.txt` with a version held back |
| `-FerryPreviewSkipping YES` | Stand-in core: every sync's vault is open skipping unreadable entries |
| `-FerryPreviewExtras YES` | Stand-in core: a damaged file in Travel, a placeholder folder "Old films" on the phone that stands for the NAS's Films |

Tests added: `FerryTests/ICloudTests.swift` (rewritten: 27 tests in 6 suites),
`FerryTests/SeamsTests.swift`, `FerryUITests/SeamsFlowTests.swift`.

## What is unproven

- **Everything about real iCloud. ⚠ V-24.** No account was involved at any point; the simulator
  has none. Proven: coordination on plain folders, the facts→record rules, the watcher's batching
  and a presenter hearing a coordinated write on a plain folder, and the real core end to end over
  `PretendCloudDrive`. Not proven, written from Apple's documentation: the resource values a real
  item reports; that a coordinated read of a file waits for its download; `evictUbiquitousItem`;
  `NSFileVersion` (listing, copying a version whose content is still remote, `isResolved`,
  `remove()`); that the metadata query's scopes cover what is assumed and that either watcher
  fires on a device; that `/Mobile Documents/` is in the path of every iCloud folder an app can
  hold; whether a real stand-in carries a date (`CloudFacts` falls back to the URL's values and
  leaves the item out when neither says); `immediatelyAvailableMetadataOnly` for a folder read.
- **Entitlements were read, not exercised**: `Ferry.entitlements` names
  `iCloud.com.roadwaffle.ferry`, as `SystemICloudAccount.container` does (a unit test pins the
  string). A signed build was not made.
- **Drive's pictures** were not seen from a real Drive account: the app side is proven against
  the stand-in core (`setStoreThumbnails`), the core side against the fake Drive (V-03).
- `make setup`'s `cargo install cargo-about` line was not run on this Mac; cargo-about 0.9.3 here
  came from Homebrew. The version probe and `make ios-notices` were run.

## What is unfinished

- A handbook page for Browse and file actions: SPEC §22.5 does not call for one, so none was
  added; §22.5 now lists the thirteen pages that exist and says so.
- iCloud conflicts are conflict copies beside the file, not rows in Conflicts (the core's
  decision; the handbook says it).
- "Release the local copy after upload", per sync: not built on either side.
- The diagnostic report is in English only, on purpose; its screen's title and footer are in the
  string catalogue.
- The pretend drive's "not uploaded" marks live in memory: a relaunch forgets them.

## Asks for the supervisor

- **CI simulator.** `scripts/ios/sim.sh` now defaults to "iPhone 18 Pro" by name and prints the
  device it took. `.github/workflows/ci.yml` needs no `DEVICE`; passing
  `DEVICE="iPhone 18 Pro"` makes it explicit and fails loudly if the runner lacks it. The suite
  also passes on `DEVICE="iPhone 18 Pro Max"` (counts below).
- **ROADMAP**: V-24 stays open, now for the app's side too. Phase 2's iCloud item can be marked
  built-and-unproven. A row for "the core keeps a log, and the app exports it" may be wanted:
  Diagnostics no longer pretends to.
- **Core, not changed by me, noted for whoever owns it:**
  - `BrowseItem.cloud` is the only source of progress, and it is refreshed by `cloud_changed`.
    The app also polls `cloud_status` every 2 s for rows that are moving, because nothing proves
    the watcher fires. If `cloud_status` could say "unchanged since" cheaply, the poll could go.
  - `SelfTestCheck.platformStores` is titled "iCloud Drive" in the app and passes with
    `platform_stores: []`. It checks nothing about iCloud. A self-test step that asks the
    `CloudDrive` service something would make the row true.
  - There is no `log.detail` consumer: the setting exists in the core and no log does.

## What surprised me

All five are in SPEC §27 under 2026-12-24: `exists`-then-`isHittable` failing a test on a lazily
built row (the cause of the two red vault tests on CI); the default simulator differing between
machines; `-only-testing` with a name that matches nothing succeeding; one `purposeIdentifier`
being what lets the core write inside a folder it is listing; cargo-about reading an unknown
key as a crate.
being written as the name of a crate. A sixth is there too: typing into the editor key by key
hung a run for its thirty-minute allowance; the helper now looks at the keyboard once a plane.

## What was run (2026-12-24, this Mac, iOS 27.3 simulators)

| Run | Result |
|---|---|
| `make ios-test DEVICE="iPhone 18 Pro Max"`, whole suite, at the code committed | 326 passed, 0 failed, 1 skipped |
| `make ios-test` (iPhone 18 Pro), whole suite, one commit's worth of helper earlier | 325 passed, 1 failed, 1 skipped: `testAnSMBConnectionFailsItsTestThenPasses`, the scrolling helper going the wrong way for an element in place but not yet tappable. Fixed; that test then passed 3 of 3 |
| `VaultFlowTests` on the Pro Max before the fix, `TIMES=3` | 0 of 6: the failure CI saw |
| `VaultFlowTests` + `SeamsFlowTests` on the Pro Max after it | 8 of 8 |
| The same on the Pro, `TIMES=3` | all 3 of 3 but two: the licences test (a row under the search field; fixed, then 3 of 3) and one repetition of `testAVaultIsMadeFilledLockedAndOpenedAgain` that hung typing in the editor (the reason for the keyboard change; not seen in the two full runs since) |
| `make ios-release-check` | fit to archive; the notices are in the bundle and no test argument is in the binary |
| `make core-deny`, `make docs-lint`, `make ios-lint`, `python3 scripts/ios/strings.py verify` | pass |

The skipped test is the one that pins a server's own certificate: it needs a self-signed https
server on 127.0.0.1:18443, which `make stores-up` does not start (docs/handoff/ios-setup.md). As before.

**The gate at the last code commit** (`make lint ios-lint ios-build ios-test`, iPhone 18 Pro):
lint, ios-lint and ios-build passed. `ios-test`, first time: 324 passed, 2 failed, 1 skipped.
Both failures were the vault flows, the last class of a 53-minute run: the app stopped answering
after a text file inside a vault was tapped ("Timed out while evaluating UI query" waiting for
`viewer.text`), and the next test could not terminate it. `ios-test` again on the same commit:
**326 passed, 0 failed, 1 skipped**. The vault flows alone, `TIMES=3`, between the two: 6 of 6.

That hang is **not explained**. No sample of the app was caught while it hung (the second run
was sampled every 20 seconds and did not hang). It may be this Mac (V-26, the simulator and the
external disk) or a real, rare deadlock on opening a vault file after a sync. Whoever sees
`viewer.text` time out in `testAVaultIsASyncTarget` again should run `sample` on the app's
process before anything else.

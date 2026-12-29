# Handoff: ios-simpler

What changed in the iOS app after 0.4.0, how to try each part, and what is not proven.

## Where things stand

**Done** (built, unit-tested; interface tests named in the report):
one sidebar on iPad; Settings in the tab bar; New Sync in three taps; one-tap sync; the status
strip; the Google client ID wizard; vault met while browsing; Ferry's own folder always a
location; picked-folder naming and no second own folder; visible by default, Hidden from Other
Apps as the exception, and the one-step move between them; removal from a row with what depends on
it; connection state words ("Not used yet", "Connected · 5 minutes ago", "Tailscale is off").

**In progress:** nothing.

**Checked at the end** (2026-12-27; logs in `apple/build/logs/sidebar2/`):

- Full suite, iPhone 18 Pro, at `cced715`: **517 passed, 0 failed, 12 skipped**, 78 min
  (`gate-2.log`). The run before it found five failures, two of them faults in the app (see
  Surprises); all five were mended.
- Full suite, iPhone 18 Pro Max, with every later change to the app in it: 514 passed, 3 failed,
  12 skipped, 70 min (`promax.log`). The three touched a row that lay under the status strip on
  the taller screen; the tests now scroll first and passed three times each (`promax-2.log`).
- iPad Pro 11-inch (M5): the three sidebar tests, three times each, both orientations
  (`ipad-6.log`). They found Syncs and Recents without a bar; mended.
- Fourteen tests added or changed in this round, three times each on iPhone 18 Pro
  (`times3.log`); the copy-from-selection test three times (`test-14.log`).
- `make lint` (all of it), `make ios-release-check`, `make ios-build DEVICE=generic`,
  `make docs-lint`: pass.
- **Not run:** the eight tests that need the store containers (Docker was not running; they
  skipped, saying so); the full suite on iPhone 18 Pro after `cced715` (what changed since is the
  iPad's bar for Syncs and Recents, one string constant, and tests).
- The other four skips are by design: three iPad tests on an iPhone, one needing a server with
  a certificate of its own.

**Not started:** audit items A7, A8, B1, B2, B19 (Drive sign-out), C8, C10 (strip), F1, I1, I2 and
group J (terminology); Search pointing at the vault flow; an App Intent for one-tap sync; Sign In
on a Drive connection that needs it (only password connections have the button).

## What exists

| Part | Where | Try it |
|---|---|---|
| One sidebar on iPad (Syncs, each sync, Recents, favourites, locations) | `Features/Root/SidebarPlaces.swift`, `RootView.swift`, `Features/Browse/BrowseRoot.swift` | iPad, regular width. Toggle button, edge swipe, ⌃⌘S |
| Settings in the tab bar on compact width | `RootView.swift` (`RootTabs`) | iPhone: last tab |
| New Sync in three taps; asks only when risky (D-19) | `Features/Syncs/NewSyncView.swift`, `NewSyncModel.swift` | Syncs › New Sync: folder, folder, Start Syncing |
| One-tap sync | `Shared/Syncs/QuickSync.swift`, `Features/Syncs/QuickSyncViews.swift` | A folder's "…" or long press: Sync to ‹destination›. Settings › One-Tap Sync picks the destination |
| Status strip | `Shared/Syncs/SyncStrip.swift`, `Features/Root/SyncStatusStrip.swift` | Run a sync: above the tab bar on iPhone, sidebar foot on iPad |
| Google client ID wizard | `Features/Connections/DriveWizard/`, `Shared/Setup/GoogleClientID.swift`, `docs/guides/google-client-link.html` | Add Connection › Google Drive |
| Where a folder is, Show in Files | `Shared/Setup/PlaceWhere.swift`, `PlaceWhereViews.swift` | Get Info, a sync's screen, a location's screen |
| Hidden ↔ Files move | `Shared/Syncs/FolderVisibility.swift` | A "(Hidden from Other Apps)" location: long press, or its screen: Show in Files (Move to On My iPhone) |
| Vault met while browsing | `Features/Vaults/VaultHere.swift` | Browse into a folder that holds `vault.cryptomator`, `masterkey.cryptomator` and `d` |
| Picked-folder names; own folder never added twice | `Services/Setup/DeviceFolders.swift` (`PickedFolderName`), `SetupSession.addPickedFolder` | Add Location › A Folder on This Device |
| Own folder always a location | `SetupSession.ensureOwnFolder` | Fresh install: On My iPhone is in Locations |
| Duplicate of the own folder mended | `Shared/Setup/OwnFolderDuplicate.swift` | Only on an install that made one in 0.4.0 |
| Removing never dead-ends | `Shared/Setup/RemovalPlan.swift` | Long press or swipe a location in Browse; Remove Location… |
| On-disk line (no names) | `DiskPlace` in `PlaceWhere.swift`; `DiagnosticReport.swift`; location screen | Settings › Diagnostics › Diagnostic Report |

Debug-only launch arguments added (all in `scripts/ios/release-check.sh`'s forbidden list):
`-FerryOpenURL`, `-FerryQuickDestination`, `-FerrySyncSeed vault`, `-FerrySheet drive-setup`,
`-FerrySettings quicksync`.

## Taps to a first sync

| Flow | Taps |
|---|---|
| 0.4.0 New Sync (read from the old test, not walked) | 9, over 5 screens, ending at a plan to approve |
| New Sync now | 3 |
| From a folder's menu | 2 |
| One tap, destination known | 1 |

## The owner's "my synced folder is not in Files"

The sync's device side was the hidden place, `Library/Application Support/Private/‹name›`, then
called "Private in Ferry". Nothing was misplaced. What changed: the visible folder is the default,
the hidden one is under More Choices on This Device and named Hidden from Other Apps, every hidden
folder says so where it is shown, and Show in Files (Move to On My iPhone) moves it in one step.
A location named with the old "(Private in Ferry)" suffix is treated the same.

## Not proven

- **No real Google account** was used. The wizard was run against the stand-in core only (V-36).
- **`shareddocuments://`** opens Files at On My iPhone on the simulator; on a device it is unverified (V-37).
- **The continued-processing request** is now made when the app leaves the foreground, so the
  system's "Syncing" banner no longer covers the top while Ferry is open. Device behaviour unverified (a ROADMAP §3 row is asked for).
- **The vault interface test** uses a vault the real core makes from a debug seed, not the one in
  `core/fixtures/`: the simulator cannot read this disk and the fixture is not bundled.
- **Search** does not yet point at the vault-here flow; only the folder card and Add Vault's footer do.
- **The system folder picker** could not be driven reliably from a test (it opened on Recents and
  did not follow taps). Not adding Ferry's own folder twice is unit-tested only.
- **The own-folder duplicate note** has unit tests for detection and the repoint decision. It was
  not run against an install that holds a real duplicate.
- **A row under the status strip** cannot be tapped on an iPhone until the list is scrolled: the
  strip floats over the list's foot, as the system's accessory does. Three tests met it on the
  tallest iPhone. Whether a person would mind was not judged.
- **Hidden ↔ Files** has unit tests and one test against the real core; no interface test.
- Favourites and syncs were not changed for the "never dead-ends" rule: neither has dependents.

## The audit (`docs/handoff/ui-audit.md`)

Taken in this round: A1, A2 (hidden sync folders are left to the core; a half-done removal says
what went and what did not, with Try Again), A28 (a running sync is stopped, the folder moved, the
sync started again), D5 (the question says the password and the trash), E6 (a run the person
stopped says "stopped" for three seconds), E9 (old removal code deleted).

Left for the follow-up round: A7, A8, B1, B2, the Drive sign-out item in B19, C8, the strip item in
C10, F1, I1, I2, and all of group J.

## What would make the Google client ID zero-step

Google has no API to create an OAuth client for a consumer account, and its terms do not allow
shipping a shared one in a public repository (SPEC §25). The ways to zero:

1. A client ID owned by the project, kept out of the repository and injected at build time
   (`Signing.xcconfig`), after Google's verification for the Drive scope. That is a decision for the owner.
2. Until then the shortest path is the link or QR code from `docs/guides/google-client-link.html`,
   opened on the device: the wizard opens with the ID in it.

## Surprises

- The "Syncing…" popup at the top was the system's continued-processing display, not a view of ours.
- A confirmation dialog attached to a button inside a context menu never shows: the menu is gone.
  Row menus set state on the row, and the row asks (`locationActions`).
- `update_location_bookmark` with a path moves a device location in place and keeps every sync's
  snapshot. No core change was needed for Hidden ↔ Files or for vault detection.
- The status strip, docked above the tab bar by `tabViewBottomAccessory`, stayed enabled and
  unseen when a screen hid the tab bar, and took the taps of the selection bar beneath it: Copy
  did nothing. `AppModel.tabBarHidden` turns it off meanwhile. Found by the full suite, not by me.
- A `repeatForever` animation keeps every interface test from finding the app idle (SPEC §27).
- `BrowsePane.show` from one location's top screen to another location shows the old screen's
  contents. The vault flow goes by way of the list of places; other callers still have the fault.
- With Ferry's own folder and iCloud Drive always offered, the place a person wants in New Sync
  can be below the fold on an iPhone: still three taps, but a scroll between them. Putting the
  existing locations above "Another Folder…" would mend it; not done.
- Every location of the stand-in core is carried by a sync, so its folders offer Sync Now and
  never the way into New Sync. Tests of that way run over the real core's seeded folders.
- `FilesAppTests` asserts only that Ferry's folder is listed under On My iPhone with items in it;
  the Files app would not open a folder for a test.

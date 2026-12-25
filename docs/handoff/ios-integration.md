# Handoff: ios-integration

The iOS app as one thing: the features joined to each other, the app walked as a first-time user
against the real core, the release build checked, the accessibility audit, and the calls the
core-gaps pass added. Written 2026-12-23. The sync screens' half of the adoption is in
`docs/handoff/ios-syncs-adopt.md`.

## What exists

| Where | What |
|---|---|
| `apple/Ferry/Shared/Setup/PlaceVisibility.swift` | Which locations no list of places shows (SPEC §16.5): the core's `hidden` ones always, a vault's storage location unless Settings › "Show storage locations" is on. Names a hidden location as "Place › path" |
| `apple/Ferry/App/LaunchArguments.swift` | Every launch argument of the tests in one place, all `#if DEBUG`; `-FerryFreshStart` empties the app's data before the core starts |
| `apple/Ferry/Core/LiveCore.swift` | `browse` gives a vault's listings one turn at a time (`Turns`); see "Core defects" |
| `apple/Ferry/Core/LiveCore+Browse.swift` | Saves over 1 MB, and every save into a vault, go through `begin_save` in pieces; the scratch-file upload is gone. Picked and dropped files go through `queue_import` from `Application Support/Imports/<uuid>` (excluded from backup, removed when the job ends, swept at launch) |
| `apple/Ferry/Features/Browse/FolderModel.swift` | `StaleFolders` (a folder written into is asked for in full when next shown; every folder after a sync's run), `NewFolders` (a folder just named on S3 shows as empty, not missing), followers that stop when the screen goes |
| `apple/Ferry/Features/Browse/FolderScreen.swift`, `ItemActions.swift` | Sync actions in file menus; a locked vault opened from Browse offers its unlock sheet by itself; Remove from Favourites by `is_favourite`; the tab bar steps aside while selecting on iPhone; Transfers in the folder's menu (the toolbar's ring shows only while something runs or has failed) |
| `apple/Ferry/Shared/Syncs/SyncPlaces.swift` | `namePrivateFolders`: a new sync's "Private in Ferry" folder is named after the sync when the sync is saved |
| `apple/Ferry/Services/ThumbnailMakerService.swift` | A vault's picture is drawn from `source_bytes` in memory and answered as bytes |
| `apple/Ferry/Services/Setup/ServerCertificate.swift` | The pinning sheet is offered on the code `store.tls.untrusted`, never on a message's text |
| `apple/FerryUITests/FlowTestCase.swift` | The one place interface tests wait, tap, type, scroll and keep pictures. No sleeps |
| `apple/FerryUITests/VaultFlowTests.swift`, `IntegrationFlowTests.swift`, `FirstRunTourTests.swift`, `StoresFlowTests.swift`, `AccessibilityAuditTests.swift` | The app over the real core: a vault made, filled, locked, relaunched and opened; a vault as a sync's target; a conflict's version opened from the inbox; the first hour of a new user with a picture of every screen; the three local test stores added from Add Location; the system's audit at the default and the largest text size |
| `apple/FerryTests/VaultLiveTests.swift`, `PlaceVisibilityTests.swift`, `ThumbnailTests.swift` | The real core in the test process: copy into a vault, unlock with one and with six screens open, a 9 MB save that leaves no plaintext on the device, an import through the queue |
| `scripts/ios/release-check.sh` | Looks at an unsigned release build: Info.plist declarations, version and build, export compliance, privacy manifest against the APIs linked, icon, launch screen, and nothing of the tests or the stand-in in the binary |

## How to run

```
make ios-lint ios-build ios-test          # the gate
make ios-test ONLY=FerryUITests/VaultFlowTests SHOTS=/some/folder   # keeps the pictures
make ios-audit                            # the accessibility audit alone
make ios-release-check                    # release, device, unsigned; then `make ios-build` again
```

`StoresFlowTests` needs the local test stores (`make stores-up`); each test skips, naming the
port, when its store is not answering.

## Core defects found, each with a test that shows it

These are worked around in the app and want fixing in the core.

1. **Several listings of one vault at once, just after unlock, are never answered** (two runs in
   six). Afterwards nothing asked of that vault is answered. `VaultLiveTests`, "Several screens on
   a vault all get an answer when it is unlocked", with the turn-taking in `LiveCore.browse`
   removed. With it: eight runs in eight.
2. **A vault's folder listed with `cache_then_refresh` straight after a queued copy into it comes
   back as it was before** until asked with `refresh`. `VaultLiveTests`, "A file copied into a
   vault is there…". Worked around by `StaleFolders`.
3. **A sync's run says `folder_changed` for no folder it wrote into.** Worked around by taking
   every folder as changed after `sync_run_finished`.
4. A hidden location can be renamed through `update_location`; nothing in the app does.

## Unfinished, and what was not run

See the report of the pass for the exact counts of the last gate. Standing limits:

- Nothing was run on a device. Nothing was archived, signed or uploaded.
- Contrast: the audit says "nearly passed" for the system's secondary text and for white on the
  system blue of prominent buttons. These are kept with the test's results and not failed on. The
  accent colour is the owner's to choose.
- The audit test fails on missing descriptions, small hit regions, wrong traits and unreachable
  elements. "Text clipped" and "Dynamic Type partially unsupported" are kept as notes and not
  failed on: the audit said them of text the picture beside it showed whole and scaled, in one
  launch and not the next (SPEC §27). The pictures at the largest size are the check; I looked at
  every one. One real truncation was found that way and fixed (the vault row).
- Browse lists `.ferry-id` and `.ferry-trash` in a synced folder, because hidden files are shown
  by default (SPEC §18) and these are ordinary hidden files to the core's listing. A person can
  open and delete them there. Whether Ferry's own names should be listed at all is the owner's
  call.
- The first-hour tour closes the system's passcode question unanswered, so the app lock being
  switched *on* is not covered by an interface test.
- `UIBackgroundModes` and the background task identifiers are declared and nothing registers a
  task yet (phase 2).
- Export compliance is answered as exempt (SPEC §19.7); it should be looked at again before the
  App Store proper, for France in particular.
- `docs/handoff/ios-syncs.md` lists core gaps that are now closed.

## What surprised me

All in SPEC §27 under 2026-12-23. The ones that cost most: an accessibility identifier on a
container replaces its children's; a form still coasting swallows a tap on a switch; a model's own
`Task` outlives the screen that `.task` would have ended; and S3 has no empty folders, so New
Folder there showed nothing.

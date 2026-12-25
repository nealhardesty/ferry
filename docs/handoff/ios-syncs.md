# Handoff: the iOS sync screens (ios-syncs)

## What exists

The Syncs place of the iOS app, over the core's sync calls (ARCHITECTURE §9.7).

| Screen | File | Opens from |
|---|---|---|
| Syncs list: each sync's state, Run / Cancel / Review / Unlock on the row, reorder, on and off | `Features/Syncs/SyncsView.swift`, `SyncRow.swift` | the Syncs tab |
| New Sync: what, where to, how; overlap check; options | `Features/Syncs/NewSyncView.swift`, `NewSyncModel.swift`, `ModePicture.swift` | the list's + |
| Folder picker for a side, with the three choices of SPEC §19.6 | `Features/Syncs/SyncFolderPicker.swift` | New Sync, sync detail |
| Plan preview: guards in words, per-place summary, items with reasons, Approve | `Features/Syncs/PlanPreviewView.swift`, `PlanPreviewModel.swift` | after New Sync; Review on a row; sync detail |
| Run detail (live and finished), history, issues, what is left out | `Features/Syncs/RunDetailView.swift` | sync detail, the plan's result |
| Sync detail: places add / remove / leave out, edit, reset, delete | `Features/Syncs/SyncDetailView.swift` | a row |
| Conflicts inbox | `Features/Conflicts/` | the list's conflicts row; sync detail |
| Sync trash | `Features/SyncTrash/` | sync detail |
| Keep on This Device, Keep in Sync, Don't Sync This | `Shared/Syncs/SyncEntry.swift` | **not wired into Browse yet**, see below |

Behind them:

- `Core/SyncCore.swift` is the seam: every sync call the screens make. `LiveCore+Syncs.swift` forwards each to
  the generated `Core`. `PreviewCore+Syncs.swift` and `PreviewSyncs.swift` are the stand-in, with seven sample
  syncs, one in each state (healthy, running, waiting for a locked vault, stopped by the delete guard, done with
  conflicts and issues, never run, switched off).
- `Features/Syncs/SyncsSession.swift` is the one object the screens share: the list, live progress pieced together
  from the core's events, run / approve / cancel, and the app's hooks.
- `Features/Syncs/SyncsHost.swift` is mounted once in `RootView`, inside the app lock. It tells the core the time
  zone before the first sync call and when it changes, and calls `run_due(true)` at launch and each time the app
  comes forward, never while the app lock is up. When a vault is unlocked, the on-open syncs that were waiting for
  it are run again.
- `Shared/Syncs/SyncWords.swift` holds every word for a mode, guard, reason, waiting code, result and failure.
  A side is always named by its location ("NAS"), never called hub or target.

## For ios-browse: the one-tap entries

Nothing in `Features/Browse` was edited. To offer the three actions of SPEC §17.1, add one line to a folder's or
file's context menu:

```swift
SyncEntryMenuItems(locationId: item.locationId, path: item.path, isFolder: item.kind == .folder)
```

It shows Keep on This Device and Keep in Sync for a folder on a remote or iCloud location, and Don't Sync This
for anything inside a location that is a side of a sync; otherwise it shows nothing. The sheets are presented by
`SyncsHost` at the root. `SyncEntry.start(_:locationId:path:syncs:app:)` and
`SyncEntry.dontSync(locationId:path:isFolder:syncs:)` are the same actions as functions.

## How to run and test

- `make ios-build`, then run with `-FerryPreviewCore YES -FerryWelcome skip -FerrySyncs <screen>` to open any
  screen over the sample syncs. `<screen>` is `list`, `new`, a sync ID, `preview:<id>`, `conflicts[:<id>]`,
  `trash:<id>`, `history:<id>`, `issues:<id>`, `exclusions:<id>`, `edit:<id>` or `run:<runId>`.
- `apple/FerryTests/SyncsModelTests.swift`: the models against the stand-in core.
- `apple/FerryTests/SyncsLiveTests.swift`: the same models against `LiveCore` with real files in the app's
  documents folder on the simulator. Needs no server.
- `apple/FerryUITests/SyncsFlowTests.swift`: one flow over the real core (a debug build seeds two folders,
  `-FerrySyncSeed fresh|thin`, `Features/Syncs/SyncTestSeed.swift`), the rest over the stand-in.

## What was run (2026-12-22, iPhone 17 simulator, iOS 27.3)

- `SyncsModelTests`: 26 tests, all pass.
- `SyncsLiveTests`: 4 tests over `LiveCore`, all pass: two device folders two-way (first run stops and asks,
  approve, changes each way, a deletion to trash and back, the delete guard tripped and approved, a both-changed
  conflict settled by keep-both, an exclusion and its removal, reset); a mirror's stray file settled in the
  inbox; a mirror into a vault Ferry created (only ciphertext on disk, waiting while locked, running by itself
  when unlocked); the on-open hook.
- `SyncsFlowTests`: 6 interface tests, all pass. One is over the real core: New Sync between two seeded folders,
  preview, approve, the files seen in Browse, then the delete guard tripped, reviewed and approved.
- The whole suite at commit 2a89049: 182 passed, 1 failed, 1 skipped. The failure is
  `SetupFlowTests.testAVaultIsCreatedLockedAndUnlocked` ("vault.created.title did not appear"); it fails the same
  way with `SyncsHost` taken out of `RootView`, so it is not from this work.
- `make ios-lint` passes. `strings.py verify` fails on three strings about zip files that are in the catalogue
  and no longer in the source; they are not from the sync screens and were left alone.
- No remote store was used: every live test is device folder to device folder or to a vault on the device.

## What the core does not give yet

Each is worked around in the app as said, and none is faked.

1. **A `run_due` handle does not name its sync.** `SyncRun.id()` is a job ID, not a run ID, and there is no
   `sync_id()`. Cancel is offered for a run the app did not start only when one unclaimed handle exists.
   Wanted: `SyncRun.sync_id()` and `SyncRun.run_id()`.
2. **A sync joins locations, not folders.** Choosing a folder below a location's top makes a location for it
   ("Notes (On My iPhone)"), which then also shows in Browse's list of locations. A folder inside a vault cannot
   be a side at all: a vault is joined whole. Wanted: a path inside the location on `SyncDraft`.
3. **Plan items cannot be filtered by action in the core** (`SyncPreview.items` has only `changes_only`). The
   filter is applied to the pages already loaded.
4. **No next-run time.** `SyncOverview` has no "next run at", so the list says "Syncs when open" or "Runs when
   you start it" and nothing about schedules. Daily, weekly and interval triggers are kept when a sync is edited
   but cannot be set in the app, because nothing would run them (ARCHITECTURE §9.7, "Not exported yet").
5. **A pending approval carries no guards.** `pending_approval` gives the run; the guards are read from a fresh
   `preview_sync`. Approve therefore starts a fresh run and approves it only if every guard that stopped it was
   on screen (same code and side, removing no more than shown); otherwise it shows the new plan and says so
   (promise P9).
6. **A run's per-place outcome is not stored.** `sync_run` gives the run's counts; which place waited or was
   stopped is known only from the live `RunOutcome` or the place's last result.
7. **An item's failure is a code only** (`RunItemRecord.error_code`). The words are the app's, per code.

## What is unfinished

- The one-tap entries are built and tested as models, and are not in any Browse menu (above).
- Filters are edited as text in the core's filter syntax, with no picker for folders or file types.
- Wi-Fi names in a sync's own conditions are kept but cannot be edited.
- The merged listing (`merged_listing`) has no screen.
- Opening a conflict's version in the viewer goes through `BrowseServices.viewer`; it was not exercised by a
  test.
- VoiceOver was not walked on a device. Labels and identifiers are in place; the largest Dynamic Type size was
  looked at in pictures only.

## What surprised me

- The generated records are immutable (`let` fields): changing one means building a copy. `PreviewSyncs.swift`
  has `with(...)` helpers for the stand-in and the tests.
- The mass-change guard needs more than 25% **and more than 10 files** (SPEC §6.9). A test that deletes 8 of 11
  files sees no guard, correctly.
- Swift Testing's `#require` cannot hold another `try` or a key-path closure (`first(where: \.isFolder)`) in its
  argument; the error names no line. Hoist the inner expression.
- `async let` for two reads of the stand-in raced for its one injected failure; the session reads in sequence.

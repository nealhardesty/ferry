# Handoff: the sync screens on the core's newer calls (ios-syncs-adopt)

The iOS sync screens now use the calls `docs/handoff/core-gaps.md` added for them. Items 1, 2, 4, 5, 6 and 7 of
"What the core does not give yet" in `docs/handoff/ios-syncs.md` are closed; item 3 (filtering a plan by action in
the core) is as it was.

## What exists

| What | Where | How it works |
|---|---|---|
| A folder as a side | `Shared/Syncs/SyncPlaces.swift`, `Features/Syncs/SyncFolderPicker.swift` | `SyncPlaces.location(for:in:role:core:)` calls `addSyncFolder` (the folder is made for a target, must exist for what to sync). No `addLocation`, no app-side note. An unlocked vault is opened in the picker like any place, so a folder inside it can be chosen. |
| Hidden locations | `SyncsSession.places`, `SyncsSession.name(of:)` | `places` leaves out `hidden` and what `PlaceVisibility.tuckedAway` names. Every screen names a side through `name(of:)`, which gives `SyncPlaces.label`: "NAS › Photos/2026". `place(of:)` and `vault(inside:)` see through a folder to the place and the vault it is in. |
| Don't Sync This under a folder side | `Shared/Syncs/SyncEntry.swift` | `memberships(locationId:path:syncs:)` finds syncs whose side is the location **or a folder of it above the item**, and carries the item's path inside the sync, which is what `exclude` is given. |
| Runs nobody here started | `SyncsSession.adoptRunning`, `watch`, `finish` | Handles are kept by `syncId()`. `runningSyncs()` is read on every refresh and when a run's start is announced, so any run under way has its Cancel. The old "one unclaimed handle" guess is gone. |
| Schedules while open | `SyncsSession.keepTime` | At the soonest `nextRunMs` still ahead, `run_due(false)` is called, if the app is forward and unlocked (`isForward`, kept by `SyncsHost`); otherwise it is asked about when the app is forward again. |
| Approval | `PlanPreviewModel.pending`, `stops`, `approve` | The plan screen shows the guards the stopped run recorded (`pendingApprovalDetail`) and Approve calls `approveRun` for that run: one run. With no run waiting it works as before (start one; approve it only if what stopped it was on screen). |
| Next run | `SyncFormat.nextRun`, `SyncNextRunLabel` (in `SyncRow.swift`) | On the row and the detail: "Next run at 02:00", with the day when not today; "Next run is due" for a time not ahead; nothing for `nil`, a sync that is off, or one that is running. |
| A run place by place | `RunDetailModel.pairs`, `RunPairRow` (in `RunDetailView.swift`) | A section "Place by place" when `syncRunPairs` gives more than one. |
| A failure's words | `SyncReason.failure(code:message:)` | The app's own words for six codes that are about a sync (`cancelled`, `name_not_allowed`, `link`, `read_only`, `too_long`, `case_clash`); otherwise `RunItemRecord.errorMessage`, then `errorWords(code:)`, then one plain sentence. The guesses by substring are gone. |

Seam: `runningSyncs`, `addSyncFolder`, `pendingApprovalDetail` and `syncRunPairs` are in `SyncCore`, forwarded in
`LiveCore+Syncs.swift`, and answered by the stand-in. `errorWords(code:)` is the generated free function, called
directly from `SyncWords.swift`: it needs no core.

The stand-in (`PreviewCore+Syncs.swift`, `PreviewSyncs.swift`) now: makes hidden folder locations whose syncs read
and write that folder of `PreviewWorld` only; records each run's pairs; keeps the guards a stopped run recorded and
approves only a plan they cover; lists runs under way; works out the next run of a `.daily` trigger. Sample run 201
(Photos to NAS) has two pairs, one done and one waiting.

`-FerrySyncs run:<id>` now opens any run, not only a sync's last.

## How to test

```
FerryTests/SyncFolderSideTests FerryTests/SyncRunAdoptionTests FerryTests/SyncRunWordsTests   # SyncsAdoptTests.swift, stand-in
FerryTests/SyncsLiveTests                                                                     # real core, device folders and a vault
FerryUITests/SyncsFlowTests
```

The live suite gained: a folder of a location on both sides, end to end; a folder inside a vault as a target,
waiting while the vault is locked; `pendingApprovalDetail` after the first-run stop and after the delete guard, each
approved as one run; a run started with `core.startSync` behind the session's back, cancelled from the session.

## Unfinished

- **`apple/FerryUITests/SyncsFlowTests.swift` is not committed by me.** It carried ios-integration's uncommitted
  move to `FlowTestCase` when I came to it; I added two tests on top
  (`testAFolderInsideAPlaceIsASideNamedByItsPlace`, `testARunOfSeveralPlacesSaysHowItWentInEach`). It goes in with
  `FlowTestCase.swift`.
- `keepTime` (a schedule falling due while the app is open) has no test: the stand-in's `runDue(false)` starts
  nothing, and the app cannot set a schedule.
- Schedules still cannot be set in the app. The Advanced note now says a schedule set elsewhere is kept and runs
  when due while Ferry is open.
- `syncFolders(locationId:)` and `nextSyncRun(syncId:)` are not used: nothing in the sync screens needs them.
- The next-run label does not tick by itself: it is right whenever the row is drawn again (any event, any refresh).
- `PlaceVisibility.noteMadeForSync` and `syncFoldersKey` are no longer called from the sync screens; removing them
  is ios-integration's.

## What surprised me

- **A ternary of two string literals passed to a `LocalizedStringResource?` parameter puts only one of them in the
  string catalogue.** `detail: used ? "Already a side of this sync." : "The whole vault. …"` built and ran, and the
  second literal never reached `Localizable.xcstrings` (it was missing before this work too). Two `return`s in a
  function typed `LocalizedStringResource` extract both.
- A property `runId` and the protocol's new method `runId()` cannot live on one type: the stand-in's run now calls
  its own `number`.
- `handle.runId()` is `nil` until the engine has opened the run, so a handle from `runningSyncs()` may not yet say
  which run it is; `syncId()` always does. The session keys everything by sync.

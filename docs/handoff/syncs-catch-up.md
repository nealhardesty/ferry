# Syncs and vaults on Android: what iPhone and iPad had before

Section C of `android-catch-up.md`, built on 2027-01-01.

**What there is now**

| What | Where |
|---|---|
| The preview with reasons, sizes, filters and Show More; progress and result in place | `ui/syncs/ReviewModel.kt`, `ReviewScreen.kt`, `LiveRows.kt`, `words/PlanWords.kt` |
| Don't Sync This: its questions, Undo, Remove Copies; the Not Synced list | `runtime/Skips.kt`, `ui/syncs/SkipQuestions.kt`, `NotSynced.kt`, `SkippedScreen.kt` |
| The one main button of a sync: Sync Now, Stop, Review, Turn On and Sync, Unlock and Sync | `runtime/SyncStart.kt`, `ui/syncs/SyncStarts.kt` |
| Every option before the first run, and limits of any value | `ui/syncs/OptionRows.kt`, `ui/common/NumberDialog.kt` |
| Facts of a sync: when it runs next, what it waits for, its conditions, its last run | `words/SyncFacts.kt` |
| A run folder by folder while it goes | `runtime/LivePairs.kt` |
| The vault's screen, New Vault's choices and its last page, Add Existing Vault, a vault's own errors | `ui/vaults/`, `words/VaultWords.kt` |
| A folder between what other apps see and what only Ferry sees | `runtime/FolderMoves.kt`, `FolderCarrier.kt`, `MoveLedger.kt`, `MoveNames.kt`, `ui/places/FolderWayRow.kt` |

**To test:** `make android-test`; `make android-walk-syncs-more DEVICE=<emulator>` (no server needed).

**What is good to know**

- A folder is moved by copying: the two places are different storages on Android. The move is written down first in the
  setting `app.folder-move`, and every copy in `support/folder-move-<id>.txt` (`MoveLedger.kt`); the next start goes on
  with both. Both are gone when the move is over.
- The old folder may be written to all the while. It is looked over until a whole look finds nothing new, and must be a
  folder that can be read right before the place is switched. Otherwise nothing is switched, and the copies go again.
  Only a copy that the move made and nobody touched since is replaced or removed. Where both changed, the newer keeps
  the name and the other is beside it, as "Letter 2.txt". After the switch a file that was deleted in the new place
  while it was still in the old one comes back: that side loses nothing.
- The phone's storage takes "A.txt" and "a.txt" for one name. Showing a hidden folder looks for such pairs, and for
  names the storage refuses, before the first copy (`MoveNames.kt`), and says which they are.
- While a folder moves, `Syncs.hold` keeps its syncs from being started or turned on; they are off in the core too. If
  the old place could not be emptied they stay off, and it is said, with Try Again, on the sync and on the location.
- After a move nothing is asked where the folder has no ID the core could remember (SPEC §6.19), as in the emulator's
  storage. On a file system that gives one (the tests on Linux), the next run asks once. Every file is copied with its
  time before the switch, so that run finds nothing to do.
- Only a folder that is a location of its own can be moved. A folder inside another place, as New Sync makes in the
  folder Ferry, cannot be hidden in place: add a hidden folder to the sync and leave the old one out.
- Unlock and Sync tells `Syncs.opens` which sync it will run, so that `goOnUnlocked` does not start it a second time.

**For the Mac**

The preview on iPhone calls a fault a wait. For a folder that is gone or cannot be read, the core puts the error's code
in `PairPlan.waiting` (as `not_found: …`), and `PlanPreviewView.swift` gives it to `SyncWaiting.words`, which has no case
for it and says "Waiting until it can run". Android looks for an error's code first (`PairPlan.failure()` in
`words/PlanWords.kt`) and says what is wrong.

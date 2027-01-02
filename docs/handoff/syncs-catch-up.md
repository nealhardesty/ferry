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
| A folder between what other apps see and what only Ferry sees | `runtime/FolderMoves.kt`, `FolderCarrier.kt`, `ui/places/FolderWayRow.kt` |

**To test:** `make android-test`; `make android-walk-syncs-more DEVICE=<emulator>` (no server needed).

**What is good to know**

- A folder is moved by copying: the two places are different storages on Android. The move is written down first in the
  setting `app.folder-move`, and the next start goes on with it. A file leaves the old place only after its bytes were
  read back from the new one. Nothing is ever replaced: a file that differs is put beside, as "Letter 2.txt".
- After a move nothing is asked: a folder on Android has no ID the core could remember (SPEC §6.19). Every file is
  copied with its time before the switch, so the next run finds nothing to do.
- Only a folder that is a location of its own can be moved. A folder inside another place, as New Sync makes in the
  folder Ferry, cannot be hidden in place: add a hidden folder to the sync and leave the old one out.
- Unlock and Sync tells `Syncs.opens` which sync it will run, so that `goOnUnlocked` does not start it a second time.

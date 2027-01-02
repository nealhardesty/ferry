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
| A vault a sync opened is shut for whoever looks | `runtime/OpenedVaults.kt`, `GuardedCore.kt` |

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
- After a move the sync asks once, with an empty plan. Since 0.13.0 the core forgets a side that is led to another path
  and has no ID (SPEC §6.19), and Ferry's own move looks no different to it. Every file is copied with its time before
  the switch, so there is nothing to do. The core would need a way to say "the same folder, moved here by Ferry".
- Only a folder that is a location of its own can be moved. A folder inside another place, as New Sync makes in the
  folder Ferry, cannot be hidden in place: add a hidden folder to the sync and leave the old one out.
- Unlock and Sync tells `Syncs.opens` which sync it will run, so that `goOnUnlocked` does not start it a second time.
- The core opens a vault by itself when anything asks for something in it, if its password is kept for syncs
  (`Shared::unlocked_vault` in `core/crates/ferry-ffi/src/registry.rs`, from `if record.unattended`), and leaves it open.
  To lock it ends the run that uses it. So `ferry.core` is a `GuardedCore`: a vault no person opened is locked there, for
  its status and for every call that reads or changes what is in it. `OpenedVaults` locks it in the core when no run,
  copy or change uses it. **A new call of the core that reaches into a place goes into `GuardedCore`**, or it opens the
  vault for whoever asks. `CoreInterface by live` lets through whatever is not named there.
- A person's opening ends when the vault locks, and when nobody used it for its own time, looked at when Ferry comes back
  and after every run. Syncs count as use in the core and would have kept it open for ever.

**For the Mac**

**A vault a background sync opened is open for whoever takes the phone.** The same lines of `registry.rs` serve iPhone
and iPad. Nothing in `apple/` locks the vault after a wake (`WakeSession.swift`) or when Ferry comes to the front, and
the screens take `VaultStatus.unlocked` as it is, so Browse says "Vault, unlocked" and lists the files with no Face
ID. Only the app lock hides it. Merely opening the vault's folder does the same with no sync at all: the read opens
it. And Lock, pressed with its folder on the screen, is undone at once: `FolderModel.swift` reads the folder again
when it hears of the lock. Android had that too. Read in the code, not tried on a device. The good place for the cure
is the core: who asks (a run, or a person) has to come along to `unlocked_vault`; a person's call gets `vault.locked`
from a vault only runs opened; the status says so; and the vault is locked when the last run that used it ends.
Android's two files could go then.

The preview on iPhone calls a fault a wait. For a folder that is gone or cannot be read, the core puts the error's code
in `PairPlan.waiting` (as `not_found: …`), and `PlanPreviewView.swift` gives it to `SyncWaiting.words`, which has no case
for it and says "Waiting until it can run". Android looks for an error's code first (`PairPlan.failure()` in
`words/PlanWords.kt`) and says what is wrong.

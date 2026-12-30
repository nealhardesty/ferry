# What each platform owes the other

The owner's rule: iPhone, iPad and Android do the same things. "They obviously don't need to look the same, but they need
to act the same when possible." This page is how the two machines tell each other what is still behind. **Read it at the
start of every session, before choosing work.**

1. **Built something on one platform? Add a row to the other's table, in the same commit.** What it does for the person,
   where the behavior is written (a SPEC section, never only code), the commit, and what surprised you. The same for a
   changed behavior and for a fault that the other app may have too.
2. **What is owed usually comes before new features.** Faults that can lose data come first of all. The owner may say
   otherwise; write that in the row.
3. **Taking a row:** put your branch and the date in its State. **Finished:** move it to "Settled", with the commit.
4. **A platform cannot do it?** Say so in the row and in SPEC §20.5, and settle it. Never drop a row in silence.
5. **New rows go at the end of a table**, and each machine works from the newest `master`, so that both can write here.
6. Something needed from the shared core is not a row here: it goes in the table in [two-machines.md](two-machines.md).

The long comparison, feature by feature, with files and sizes: [android-parity.md](android-parity.md). A row here may
stand for several there; keep the two in agreement.

## iPhone and iPad owe (the Mac)

| Wanted | Behavior | Came from | State |
|---|---|---|---|
| Two panes, each a whole Ferry, on iPhone too | SPEC §16.1, "Two panes" | Android, d0571a5 | **Being built** since 2026-12-29, branch `ios-panes` |
| Delete says how many files a folder holds, and how much | android-parity.md, "File actions" | Android | Open, small |
| One notification when a background sync finished with problems, and no more until a run goes well | android-parity.md | Android | Open, small |
| The line about a folder's sync opens that sync | android-parity.md | Android | Open, small |
| Look whether a branch switch that was cut off shows "63 changes" until the next action | [android.md](android.md), "Open faults" | A fault seen on Android | Open; to be looked at |
| A copy goes on, with a notification, after Ferry is left, as far as iOS allows; a clone too | android-parity.md | Android | Open, later |
| Open in another app, from the viewer | android-parity.md | Android | Open, later |
| Sorting must not reset the switch for hidden files. `setSort`, `setView`, `setFoldersFirst` and `setIconSize` in `Features/Browse/FolderModel.swift` send `showHidden: nil`; at the top of a location, and anywhere in a vault, the core keeps that switch in the same record, so it goes back to the default. Read in the code, not run on iOS | [android-wide.md](android-wide.md), "Sorting" | A fault Android had to avoid | Open, small |
| Look whether a line above a folder's files that is read later than they are (a repository's bar, a sync's line) can come in out of sight, above the first file | On Android it did in one of three clones; a list at its top now stays there (`StaysAtTop.kt`) | A fault seen on Android | Open; to be looked at |

## Android owes (the Windows machine)

| Wanted | Behavior | Came from | State |
|---|---|---|---|
| Everything ranked in [android-parity.md](android-parity.md), "What to build next" | The files and sections named there | iPhone and iPad | In its order there, which is the Windows machine's to change |
| **A fault, first:** on a wide window, a tap on plain text or an empty place inside a card closes the card, with what was typed or a sign-in going on in it | A card closes by its buttons, Back, or a tap beside it | Found by the Google Drive walk on an unfolded emulator, 2026-12-29 (`ui/wide/Card.kt`; 0.9.0 has the same line) | Mended on the Mac in the last work it does for Android, with four faults of Google Drive. On GitHub as the branch `android-drive-fixes`, for the Windows machine to review and merge; what is open is in [android-drive.md](android-drive.md) |
| A large transfer on mobile data asks first | The core does the work: `askBeforeLargeTransfers()`, then `TransferRecord.mobileData` says that one waits; Continue is `useMobileData(id)`, Cancel is `cancelTransfer(id)`. How many files are copied at once, and thumbnails that follow Wi-Fi, are done in the core and need only their settings | iPhone and iPad, 3c7281b, 3a4864f, eca7ea2 | Open |

## Wanted on both, built on neither

| Wanted | Behavior | State |
|---|---|---|
| A PDF reader for reading: page layouts, the page remembered, then search and contents | ROADMAP §4.6. Whoever builds first writes the exact behavior into the SPEC, and the other follows it | High priority, the owner's word. The Mac begins after two panes. On Android it comes after ranks 5 and 6 of `android-parity.md` (thumbnails, and the next file in the viewer), which change the same viewer; first a trial of what the system's PDF reader can do on Android 12 |

## Settled

| What | Where | When |
|---|---|---|
| Android sorts a folder by name, date, size or kind | SPEC §17.4 | 2026-12-29, 6fa2143 |

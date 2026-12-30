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
| A copy goes on, with a notification, after Ferry is left, as far as iOS allows; a clone too | android-parity.md | Android | Open, later |
| Open in another app, from the viewer | android-parity.md | Android | Open, later |
| Look whether a line above a folder's files that is read later than they are (a repository's bar, a sync's line) can come in out of sight, above the first file | On Android it did in one of three clones; a list at its top now stays there (`StaysAtTop.kt`) | A fault seen on Android | Open; to be looked at |

## Android owes (the Windows machine)

| Wanted | Behavior | Came from | State |
|---|---|---|---|
| Everything ranked in [android-parity.md](android-parity.md), "What to build next" | The files and sections named there | iPhone and iPad | In its order there, which is the Windows machine's to change |
| **A fault, first:** on a wide window, a tap on plain text or an empty place inside a card closes the card, with what was typed or a sign-in going on in it | A card closes by its buttons, Back, or a tap beside it | Found by the Google Drive walk on an unfolded emulator, 2026-12-29 (`ui/wide/Card.kt`; 0.9.0 has the same line) | Mended on the Mac in the last work it does for Android, with four faults of Google Drive. On GitHub as the branch `android-drive-fixes`, for the Windows machine to review and merge; what is open is in [android-drive.md](android-drive.md) |
| A large transfer on mobile data asks first | The core does the work: `askBeforeLargeTransfers()`, then `TransferRecord.mobileData` says that one waits; Continue is `useMobileData(id)`, Cancel is `cancelTransfer(id)`. How many files are copied at once, and thumbnails that follow Wi-Fi, are done in the core and need only their settings | iPhone and iPad, 3c7281b, 3a4864f, eca7ea2 | Open |
| Dragging from a pane out to another app | SPEC §16.1, "Two panes" (Android "does not drag out to other apps yet") | iPhone and iPad offer it with the system's own drag and drop; not tried there yet from a pane | Open |
| The pane that waits while one has all the room is named in a row at the foot, with a cross that closes it, instead of a button in the bar. For the Windows machine to judge: a phone's bar is full | SPEC §16.1, "Two panes on iPhone and iPad: where they differ" | iPhone and iPad, 2026-12-30 | Open, small |
| A pane with little height gives its rows more room: search is a button, the title is small, and the folders above are behind the title | The same place in the SPEC | iPhone and iPad, 2026-12-30 | Open, small |
| Look whether a screen's controls at its foot (a slideshow's, a form's button) stand clear of the bottom bar in a lower pane, and whether search keeps its cursor when the keyboard makes the pane low | The same place in the SPEC. Both were wrong on iPhone and iPad and are mended | Faults seen on iPhone and iPad | Open; to be looked at |
| Favorites, recents and the place in a PDF follow a rename and a move, and go with a deletion | SPEC §17.6. Mended in the core, so it comes with it. To look at: that the favorites on screen are read again at `DefinitionsChanged(FAVOURITES)` | Found while building the reader: a rename in either app left the favorite pointing at nothing | Open, small: only to be looked at |
| **The PDF reader**: four layouts, each file opened where it was left, Contents with page pictures, search, links, dark pages, trimmed margins, right to left, passwords, bookmarks | SPEC §22.10, with the numbers. The memory is the core's (`readingPlace`, `setReadingPlace`, `readingBookmarks`, `setReadingBookmark`): the app says where it is and keeps nothing itself | iPhone and iPad, 2026-12-30, branch `ios-pdf`. The surprise: the page component says page 1 for a moment after opening; written down, that is the page lost | Open; high priority, the owner's word |

## Wanted on both, built on neither

| Wanted | Behavior | State |
|---|---|---|

## Settled

| What | Where | When |
|---|---|---|
| Android sorts a folder by name, date, size or kind | SPEC §17.4 | 2026-12-29, 6fa2143 |
| Sorting, or another view, leaves the switch for hidden files as it is, at the top of a location and in a vault. Mended in the core (`set_folder_view`), so Android no longer has to send the switch along | SPEC §17.4 | 2026-12-29, with this row |
| iPhone and iPad: Delete says how many files a folder holds, and how much | SPEC §9.1 | 2026-12-30, with this row |
| iPhone and iPad: One notification when a background sync left files undone, and no more until a run goes well | SPEC §21.4 | 2026-12-30, with this row |
| iPhone and iPad: The line about a folder’s sync opens that sync | SPEC §16.1 | 2026-12-30, with this row |
| A branch switch that was cut off no longer shows changes nobody made. The iPhone app had the fault too; mended in the core, for all | SPEC §11.2 | 2026-12-30, with this row |
| Two panes, each a whole Ferry, on iPhone and iPad as on Android | SPEC §16.1, "Two panes", and where iPhone and iPad differ | 2026-12-30, branch `ios-panes`, a2cad2f and what follows it |

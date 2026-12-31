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
| Look whether a line above a folder's files that is read later than they are (a repository's bar, a sync's line) can come in out of sight, above the first file | On Android it did, in some folders every time; the list there now begins with a line that is always present (`FolderScreen.kt`) | A fault seen on Android | Open; to be looked at |
| A file opened from Recents or Favorites can be swiped on from, through the folder it is in, and a long press there offers Show in Folder. `RecentsView.swift` opens the file alone; for Favorites, look | SPEC §16.2, "The next file". On Android both do | Android, 2026-12-30 | Open, small |
| Look whether a tall picture in medium icons is soft: a thumbnail of 256 pixels, cut to a square, has fewer dots than a square of 104 points | On Android the 1,024 pixel one is asked for there, for files on the device only, where it costs no transfer | Seen on Android, 2026-12-30 | Open; to be looked at |

## Android owes (the Windows machine)

| Wanted | Behavior | Came from | State |
|---|---|---|---|
| Everything ranked in [android-parity.md](android-parity.md), "What to build next" | The files and sections named there | iPhone and iPad | In its order there, which is the Windows machine's to change |
| Dragging from a pane out to another app | SPEC §16.1, "Two panes" (Android "does not drag out to other apps yet") | iPhone and iPad offer it with the system's own drag and drop; not tried there yet from a pane | Open |
| The pane that waits while one has all the room is named in a row at the foot, with a cross that closes it, instead of a button in the bar. For the Windows machine to judge: a phone's bar is full | SPEC §16.1, "Two panes on iPhone and iPad: where they differ" | iPhone and iPad, 2026-12-30 | Open, small |
| A pane with little height gives its rows more room: search is a button, the title is small, and the folders above are behind the title | The same place in the SPEC | iPhone and iPad, 2026-12-30 | Open, small |
| Look whether a screen's controls at its foot (a slideshow's, a form's button) stand clear of the bottom bar in a lower pane, and whether search keeps its cursor when the keyboard makes the pane low | The same place in the SPEC. Both were wrong on iPhone and iPad and are mended | Faults seen on iPhone and iPad | Open; to be looked at |
| **First, for it is about privacy: an open file closes when its vault locks**, whatever locked it. Look whether a photo, film, PDF or text stays on Android's screen after Lock, after the idle time and after the app lock. What a person does in a viewer counts as use of the vault, and unsaved text waits in memory only and is back when the file is opened again | SPEC §10.5. No change in the core: `Event.VaultLocked` says which vault and why, and `stat` on the open file, at most once a minute, resets the idle time | A fault found on iPhone and iPad, 2026-12-30, 687dc5d. Not looked at on Android | Open; to be looked at first |
| Favorites, recents and the place in a PDF follow a rename and a move, and go with a deletion | SPEC §17.6. Mended in the core, so it comes with it. To look at: that the favorites on screen are read again at `DefinitionsChanged(FAVOURITES)` | Found while building the reader: a rename in either app left the favorite pointing at nothing | Open, small: only to be looked at |
| **The PDF reader**: four layouts, each file opened where it was left, Contents with page pictures, search, links, paper, trimmed margins, right to left, passwords, bookmarks | SPEC §22.10, with the numbers. The memory is the core's (`readingPlace`, `setReadingPlace`, `readingBookmarks`, `setReadingBookmark`): the app says where it is and keeps nothing itself | iPhone and iPad, 2026-12-30, branch `ios-pdf`. The surprise: the page component says page 1 for a moment after opening; written down, that is the page lost | Open; high priority, the owner's word |
| PDF: Reading Options in one sheet, paper in white, sepia, gray and black with pictures in their colors | SPEC §22.10. `reading.dark_pages` is gone; the core turns it into `reading.paper`. An app that does not know a value takes white | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: the line through the book, with the page's picture and chapter | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| Continue Reading at the top of Recents | SPEC §22.10. `readingUnderWay`, `removeReadingUnderWay`; `ReadingPlace.pages` must be given or nothing is listed. The pictures are the app's, in its cache | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: taps at the edges turn the page; Scroll by Itself | SPEC §22.10, `reading.tap_edges`, `reading.scroll_speed` | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Show as Text | SPEC §22.10, with the rules by which lines become paragraphs. `ReadingPlace.asText` | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Read Aloud, also with the screen locked | SPEC §22.10. The name on the lock screen, vaults and the player are the points to get right | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Recognize Text in pages that are pictures | SPEC §22.10. On the device only; if Android cannot do that without a service, leave it out and say so | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Save or Print Pages; Find and Read Aloud over selected words | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: two taps on a column; a finger held on a link shows where it leads | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: how much is left in the chapter | SPEC §22.10. `readingPace` counts and decides when there is enough to go by | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: a chapter or a link in the other pane; Notes Beside It | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| Look whether a long press on a row, on a device that has stopped answering for a moment, brings up the menu and also opens the row. Try it with the main thread held while the finger is down and once more after it is up | SPEC §17.1, "A long press never also opens the row", and SPEC §27, 2026-12-30. A key, TalkBack and Switch Access must still open the row at once after a finger | A fault seen on iPhone, by the owner and on GitHub's Mac | Open; to be looked at |
| Look whether a clone kept in a place other than Ferry's own folder opens when it is done, and is listed in Browse | SPEC §11 | A fault seen on iPhone and iPad, b8ac901 | Open; to be looked at |
| Look whether Google documents and Drive shortcuts are left out of what is offered to the other pane: they have no content to copy | SPEC §8.5 | iPhone and iPad, 2026-12-30 | Open; to be looked at |
| Drive's words before deleting several items: "They go to Google Drive’s trash, …" beside "It goes…" | SPEC §8.5 | iPhone and iPad, 2026-12-30 | Open, small |
| A sync that finished with problems notifies under the switch "A Sync Failed". Look whether Android's switches cover it, or say where it belongs | SPEC §21.4 | iPhone and iPad, 630cd17 | Open, small |

## Wanted on both, built on neither

| Wanted | Behavior | State |
|---|---|---|
| Files over SSH: browse and sync, then a terminal, then mosh | ROADMAP §4.7 | The core is the Mac's, after the PDF reader; nothing begun |

## Settled

| What | Where | When |
|---|---|---|
| Android sorts a folder by name, date, size or kind | SPEC §17.4 | 2026-12-29, 6fa2143 |
| Sorting, or another view, leaves the switch for hidden files as it is, at the top of a location and in a vault. Mended in the core (`set_folder_view`), so Android no longer has to send the switch along | SPEC §17.4 | 2026-12-29, with this row |
| iPhone and iPad: Delete says how many files a folder holds, and how much | SPEC §9.1 | 2026-12-30, with this row |
| iPhone and iPad: One notification when a background sync left files undone, and no more until a run goes well | SPEC §21.4 | 2026-12-30, with this row |
| iPhone and iPad: The line about a folder’s sync opens that sync | SPEC §16.1 | 2026-12-30, with this row |
| A branch switch that was cut off no longer shows changes nobody made. The iPhone app had the fault too; mended in the core, for all | SPEC §11.2 | 2026-12-30, with this row |
| On a wide window of Android, a tap on an empty place in a card no longer closes the card | `ui/wide/Card.kt` | 2026-12-30, 48a6f1d, merged with four faults of Google Drive |
| Two panes, each a whole Ferry, on iPhone and iPad as on Android | SPEC §16.1, "Two panes", and where iPhone and iPad differ | 2026-12-30, branch `ios-panes`, a2cad2f and what follows it |
| Android: a large copy, move or import on mobile data asks first, and the settings for it, for files at once, for remote thumbnails and for their cache | SPEC §9.7, §18 | 2026-12-30, with this row |
| Android: thumbnails, the Icons view in three sizes, and the next file by a swipe | SPEC §9.6, §16.2, §17.4 | 2026-12-30, with this row |
| Android: a long press never also opens the row. The fault is not there: with Ferry standing still at six moments of the press the menu came up alone, and standing still before the finger came down, nothing opened. `late_press` in the walk watches it | SPEC §17.1 | 2026-12-30, with this row |
| Android: Google documents and shortcuts are left out of what the other pane is offered, and deleting several says "They go to…" | SPEC §8.5 | Since `android-drive-fixes`; looked at 2026-12-30 |
| Android: a sync that finished with problems notifies under the channel "Needs you", with everything else that waits for a person. Android has no switch for failures alone: the system's own switch for the channel covers it | SPEC §21.4 | Looked at 2026-12-30 |

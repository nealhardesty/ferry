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
| Saving pages of a PDF that come to more than 1 MB. `PDFTakePages.swift` writes them with `createFile`, which the core refuses above 1 MiB (`ferry-ops/src/immediate.rs`, `SMALL_READ_LIMIT`), so the sheet shows an error. `upload` without overwriting has no such limit | SPEC §22.10, Save or Print Pages | Read in the code on the PC, 2027-01-01, not run | Open, soon |
| With Keep recents switched off, Recents still shows what was noted before: the core stops noting, and the screen asks without looking at the switch | SPEC §18. Android hides it at once (`SettingsStore.recents`) | Read in the code on the PC, 2027-01-01, not run | Open, small |
| Settings, Notifications says "A sign-in that has expired is always told". For a sync the core ties it to `notify.run_failed`, so with A Sync Failed off it is not | SPEC §21.4. Android says it under A Sync Failed | Read in the code on the PC, 2027-01-01 | Open, small |
| Help: a link from a page to a screen of Ferry, a page that opens at the words that were searched for, and a test that every button a page names is in the app | SPEC §22.5, "On Android"; `HelpPagesTest.kt` | Android, 2027-01-01 | Open, later |

## Android owes (the Windows machine)

| Wanted | Behavior | Came from | State |
|---|---|---|---|
| Everything ranked in [android-parity.md](android-parity.md), "What to build next" | The files and sections named there | iPhone and iPad | In its order there, which is the Windows machine's to change |
| PDF: Reading Options in one sheet, paper in white, sepia, gray and black with pictures in their colors | SPEC §22.10. `reading.paper` takes the place of `reading.dark_pages`, which the core still declares for Android alone and copied into `reading.paper` once (migration 11). Move to `reading.paper`, then ask for `reading.dark_pages` to be taken out of the core. An app that does not know a value takes white | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: the line through the book, with the page's picture and chapter | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| Continue Reading at the top of Recents | SPEC §22.10. `readingUnderWay`, `removeReadingUnderWay`; The new fields of `ReadingPlace` (`asText`, `pages`, `lastSeen`) have defaults, so the reader there builds as it is; but `pages` must be given or nothing is listed, `lastSeen` (the last page on screen) says that a document is finished, and `asText` left out is stored as off. The pictures are the app's, in its cache, and go by `readingDocuments` and `forgetReadingPlace` | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: taps at the edges turn the page; Scroll by Itself | SPEC §22.10, `reading.tap_edges`, `reading.scroll_speed` | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Show as Text | SPEC §22.10, with the rules by which lines become paragraphs. `ReadingPlace.asText` | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Read Aloud, also with the screen locked | SPEC §22.10. The name on the lock screen, vaults and the player are the points to get right | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Recognize Text in pages that are pictures | SPEC §22.10. On the device only; if Android cannot do that without a service, leave it out and say so | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: Save or Print Pages; Find and Read Aloud over selected words | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: two taps on a column; a finger held on a link shows where it leads | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: how much is left in the chapter | SPEC §22.10. `readingPace` counts and decides when there is enough to go by | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| PDF: a chapter or a link in the other pane; Notes Beside It | SPEC §22.10 | iPhone and iPad, 2026-12-30, branch `ios-pdf-2` | Open |
| Show in Folder opens the folder **with the file in sight and marked**, however far down it is, and with hidden files shown for the moment if it is one; a slideshow comes to the picture, a file it does not show is shown in the list. A file that is gone is said to be no longer in the folder. Not offered for a file in a locked vault. On Android the folder opens at its top, and it is always offered | SPEC §16.2, "Show in Folder" | iPhone and iPad, 2027-01-01, branch `ios-recents` | Open |
| A file that is gone is offered for removal from Recents or Favorites when it is opened there. On Android `rememberPathOpener` only opens the viewer, which says that it is gone (read in the code) | SPEC §16.2, "The next file" | iPhone and iPad, 2027-01-01, branch `ios-recents` | Open |
| SSH: Add Location › Computer over SSH, with an address typed as after `ssh`, a password or a key, and the rest under Options; computers found by Bonjour (`_ssh._tcp`, `_sftp-ssh._tcp`) | SPEC §16.2, "A computer over SSH". The address is taken apart when its field is left. `SSHAddress.swift` lists the forms it knows, and its tests can be copied | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open. The core's part is on branch `ssh` |
| SSH: the fingerprint before anything is sent, and both when it changed. Everywhere a connection "needs sign-in" for that reason, the words and the step are others: Check its fingerprint, Compare Fingerprints… | SPEC §16.2. `stateCode` tells the two apart; asking for the password again there would be wrong | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open |
| SSH: a key made in Ferry, chosen from a file or pasted; its public half to copy, to share, and as one line that adds it on the computer | SPEC §16.2. The private half is never in a view | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open |
| The terminal: in a pane, left running when one goes back, with a row of keys, a title, text size and colors | SPEC §16.2, "The terminal". ROADMAP §4.7 names ConnectBot's `termlib`. Above all: read the next output only when the last is drawn, or a flood fills the memory | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open |
| The terminal: several lines are shown before they are pasted; links are opened after asking, `http`, `https` and `mailto` only; a program changes the clipboard only with a yes, and never reads it | SPEC §16.2. One pasted line loses its line end. Refuse every clipboard protocol the library knows, not OSC 52 alone | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open |
| The terminal: why it ended, in words, Connect Again below what was there, and the quiet line of mosh | SPEC §16.2. What Android does to an app in the background is not what iOS does: the sentence about tmux must say what is true there, or a foreground service keeps the session | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open |
| mosh: offered once in a quiet line where the computer has it, a quiet line when SSH is used instead, and the terminal goes on when the network changes | SPEC §16.2. Call `network_changed()` on every open terminal when Ferry comes to the front and when the network changes; `not_over_mosh()` is the line to show once; `next_clipboard()` is a wish to ask about | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open |
| SSH: a computer that gives a terminal and no files is added with Add It for the Terminal, and its folder leads on with Open Terminal | SPEC §16.2. `store.ssh.no-files`; added without a probe. The core's summary for it ("this build cannot use it") is not shown | iPhone and iPad, 2027-01-01, branch `ssh-ios` | Open |

## Wanted on both, built on neither

| Wanted | Behavior | State |
|---|---|---|
| Files over SSH: browse and sync, a terminal, and mosh | ROADMAP §4.7; the design and the names of the API: [ssh.md](ssh.md) | Begun on the Mac, 2027-01-01, branch `ssh`. The core first; Android can build on it as soon as it is on `master` |

## Settled

| What | Where | When |
|---|---|---|
| Android: Settings as on iPhone: appearance, recents, a switch for each notification, the device's name | SPEC §18, §20.5, `ui/settings/` | 2027-01-01, with this row |
| Android: a conflict's own screen, with both versions, a text line by line, and a question before one is deleted for good; the conflicts and problems of all syncs at the top of Syncs; a day of the trash put back at once | SPEC §6.7, `ui/syncs/ConflictScreen.kt` | 2027-01-01, with this row |
| Android: Help | SPEC §22.5, `ui/help/` | 2027-01-01, with this row |
| Android: the path bar, the banner over contents from last time with Try Again, what a folder adds up to, and an empty folder that says why and offers Add Files | SPEC §16.2, §16.4, `ui/browse/FolderHead.kt` | 2027-01-01, with this row |
| Android: the divider between two panes is where the finger is. It trailed by 8 dp in a slow drag and ran 48 dp ahead in a quick one | SPEC §16.1, §27, `ui/wide/Panes.kt` | 2027-01-01, with this row |
| Android: what stands at the foot of a lower pane is clear of the bottom bar. Seen on the longest form, a PDF and, 2027-01-01, the slideshow; `walk_views.py` checks it | SPEC §16.1 | 2027-01-01, with this row |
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
| Android: an open file closes when its vault locks, whatever locked it, and says so where the file was. **The fault was there**, and is in the published 0.10.0: a file stayed readable in one pane after its vault was locked in the other. Android has no app lock yet; when it comes, it locks the vaults and this follows | SPEC §10.5, `ui/viewers/ClosesWithVault.kt` | 2026-12-30, with this row |
| Android: the PDF reader, with everything in SPEC §22.10 as it stood in 0.11.0 but two things the system does not give: a document's own table of contents, and, before Android 15 or Google's update of the system, search, links and passwords | SPEC §20.5, §22.10, `ui/viewers/pdf/` | 2026-12-30, with this row |
| Android: Get Info, Duplicate, New File, Compress, Extract, a zip opened as a folder, and Select on a long press | SPEC §9.1, §17.1 | 2026-12-30, with this row |
| Android: a sync from a folder in one tap, Preview Changes at any time, a run file by file, and Pause for one folder | SPEC §16.2 | 2026-12-30, with this row |
| Android: App Lock with a PIN of Ferry's own, a vault opened by fingerprint or face, and what a vault's settings hold. A kept password no longer opens a vault by an empty field: whoever held the unlocked phone could open it, also in the published 0.10.0 | SPEC §14.3, §10.5 | 2026-12-30, with this row |
| Android: every option of a sync, several folders among them, before and after it is made; and Reset | SPEC §5.4, §6.9, §6.12 | 2026-12-30, with this row |
| Android: Markdown and HTML as pages | SPEC §22.1, `ui/viewers/PageViewer.kt` | 2026-12-30, with this row |
| Android: files can be dragged out to another app. One on a server is fetched when that app reads it | SPEC §16.1, `runtime/CarriedFiles.kt` | 2026-12-30, with this row |
| Android: the pane that waits is named in a row at the foot, with a cross; the folders above are behind the title. Search was a button and titles were small at every height already | SPEC §16.1 | 2026-12-30, with this row |
| Android: favorites on screen are read again whenever a definition changes, so a rename and a move are followed | SPEC §17.6, `runtime/Places.kt` | Looked at in the code 2026-12-30 |
| Android: a clone kept in a place other than Ferry's own folder is listed in Browse and opens when it is done. The fault is not there: a repository is listed wherever it is kept | SPEC §11, `runtime/Places.kt` | Looked at in the code 2026-12-30; not cloned there in a walk |
| iPhone and iPad: a script in an HTML file could send by WebRTC with the internet switched off. **The fault was there**, and in every build before 0.11.0; scripts now bring the internet with them, as on Android | SPEC §22.1, §27 (2026-12-31), `WebSandboxTests` | 2026-12-31, d40c18d |
| iPhone and iPad: Dark Pages, Trim Margins and Right to Left no longer stand in the PDF reader's menu, so it cannot stay open over them. They are in Reading Options, which is closed by the person. A choice in a menu that was not taken, twice of 17 on an iPad, is unexplained (SPEC §27, 2026-12-31) | SPEC §22.10 | 2026-12-31, with this row |
| iPhone and iPad: the divider between two panes no longer trails behind a quick finger | SPEC §16.1, `PaneDivider.swift` | 2026-12-31, with this row |
| iPhone and iPad: a file opened from Recents, Continue Reading, Favorites or a search can be swiped on from, through its folder, and Show in Folder leads there, to the file | SPEC §16.2, `Features/Browse/FilePlaces.swift` | 2027-01-01, with this row |
| iPhone and iPad: a line above a folder’s files that is read later than they are comes in in sight and covers none. **The fault is not there**: what stands above is an inset of the list, and the rows make room. `testABarThatComesLateIsInSightAndCoversNoFile` and its neighbor watch it in the list, the icons and the tree | `GitFlowTests.swift` | 2027-01-01, with this row |
| iPhone and iPad: a tall picture in medium icons is sharp. **The fault was there**: 118 dots across for a phone’s screenshot and 192 for a photo, where an iPhone shows 312. Files on the device are drawn from the 1,024 pixel one now, once their cell stays on screen | SPEC §9.6, `FileIcon.swift`, `ThumbnailStore.swift` | 2027-01-01, with this row |

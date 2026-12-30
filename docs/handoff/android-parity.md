# Handoff: android parity

What the iPhone and iPad app does and the Android app does not, the other way round, and what both do
differently. The owner's rule: functionality stays the same on every platform. "They obviously don't need
to look the same, but they need to act the same when possible."

This is a working list. Change a row in the commit that changes the feature.

**How it was made.** Read from the code on 2026-12-29, in the branch `android-wide` at `6a568c8`: the Swift
under `apple/` and all of `android/app/src/main`. Nothing was built or run for it. "Has" means the code is
there, not that it was tried on a device. What could not be settled that way says *not checked*.

The order of the work, with what is unproven first, is in [android.md](android.md), "What is next".

**Not to be started yet**, by decision: the text editor on Android.

**Reading the tables**

- Paths on iOS are under `apple/Ferry/`. Paths on Android are under
  `android/app/src/main/kotlin/com/roadwaffle/ferry/`.
- *Size* is the work on the side that lacks it: **S** hours, **M** a day or two, **L** more.
- *Rank* is the number in "What to build next". *Later* is a gap below that list. *Same* is no gap.
  *iOS* means the iPhone and iPad app is the one to change.

## What to build next

Ranked by what the owner would notice first on a phone or an unfolded Galaxy Fold.

| Rank | Build on Android | Size | Why here |
|---|---|---|---|
| 1 | Two panes | L | **Done** 2026-12-29, and more than iOS has: see "iPhone and iPad: two panes" below |
| 2 | The faults below | S | **Done** 2026-12-29 |
| 3 | Edit a connection, and sign in again | M | **Done** 2026-12-29. What was walked against Samba is in `android.md` |
| 4 | Sort, folders first, and a view remembered for each folder | S | **Done** 2026-12-29, at the end of a folder's menu |
| 5 | Thumbnails, then the Icons view | M | A photo folder is a list of names |
| 6 | Swipe to the next file in the viewer. Open a file at once from Favorites, Recents and search | M | Every photo means going back to the list. A favorite file opens its folder |
| 7 | Get Info, Duplicate, New File, Compress, Extract, opening a zip, and Select on long press | M | Everyday file work. The core has all of it |
| 8 | Sync from a folder in one tap, with Stop, Options and Undo | M | iOS makes and starts a sync from a folder's menu |
| 9 | Preview Changes at any time, run details, Pause for one folder, more actions on a sync's row | M | A sync cannot be looked into before or after it runs |
| 10 | Git and GitHub | L | **Written**, and in part walked. GitHub has never run. See `android.md` |
| 11 | The options of a sync that are missing: several folders, mode afterwards, safety limits, named Wi-Fi, Tailscale | M | A sync made on Android cannot be corrected, only made again |
| 12 | Markdown and HTML shown as pages | M | Both show as source today |
| 13 | App Lock, and fingerprint or face for vaults | L | Nothing locks Ferry, and anybody holding the phone can open a vault whose password is kept |
| 14 | Drag and drop | M | **Done** 2026-12-29 between folders, panes and locations. Files from another app: written, not tried. Out to other apps: not built |
| 15 | Path bar, the "last known contents" banner with Try Again, the folder's count and free space | S | Small, seen all day |
| 16 | Settings: appearance, recents, thumbnails, transfers at once, asking on mobile data, vault locking, each notification, device name | M | Most of iOS's settings have no screen on Android |
| 17 | A conflict's own screen: preview, Open, line comparison, a question before a version is deleted | M | Conflicts are rare, and choosing blind is risky |
| 18 | Help | M | The 18 pages are Markdown already. Each needs an Android reading |
| 19 | Servers found on the network, a server's own certificate, connection details | M | A NAS with its own certificate cannot be used over WebDAV |
| 20 | SD cards and USB drives | M | Only the main storage is offered |
| 21 | Slideshow and Tree views | M | After Icons |
| 22 | Links, icon shortcuts, automation from other apps | M | |
| 23 | Welcome, Diagnostics, keyboard shortcuts, haptics, decoration | M | |
| 24 | Text editor | L | Waits for the owner's word |

## Faults found while reading

Mended on 2026-12-29: `.sync-trash` was listed; what is "Not on this device" did not open from its source; text
and links shared to Ferry did nothing; a damaged file offered Copy, Move and Share; and with the trash off a
conflict's other version was deleted without a question. The first, the third and the last were reproduced in an
emulator before. The other two were seen in the code only. All five were then seen mended in an emulator, and are
steps of `make android-walk-wide`. "Needs you to sign in again" had nowhere to sign in; it opens the connection now
(unit tests only).

| Fault that is left | Where | What iOS does |
|---|---|---|
| Review Changes shows some paths in lower case, such as "many/f1.txt" for the folder "Many", when files are replaced on storage that ignores case. The names on disk stay right | The words come from the core | *Not checked* |

Three settings changed nothing on iOS when this was read. The iOS branch `git` (3c7281b, not merged on
2026-12-29) has mended them in the core; their rows are under Settings.

## Navigation and wide layout

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Browse, Syncs, Recents, Settings on a phone | Tab bar. `Features/Root/RootView.swift` | Bottom bar. `ui/FerryRoot.kt` | – | Same |
| Settings | A sheet over the place that was showing | A tab on a phone, a card over the place in a wide window | – | Same |
| Sidebar with locations, favorites, Recents, each sync, recent folders | `Features/Browse/BrowseRoot.swift`, `Features/Root/SidebarPlaces.swift` | The same sidebar from 640 dp. `ui/wide/Sidebar.kt` | – | Same |
| Sync, Stop, Review and Unlock buttons on each sync in the sidebar | `SidebarPlaces.swift` | Yes. `ui/wide/Sidebar.kt` | – | Same |
| Sidebar opens and closes, and remembers | Yes, also by a swipe and a key | Yes, by its button and a key. A swipe from the edge is Android's Back | – | Same |
| Two panes, Show Two Panes, Close Pane | iPad: two folders side by side. `Features/Browse/BrowseRoot.swift`, `FolderScreen.swift` | Two whole Ferrys, on phones too. `ui/wide/Panes.kt`, `PanePlan.kt`, `Shell.kt` | L | iOS |
| Opens where it was left after a relaunch | `App/Restoration.swift` | In a wide window the last place, after Ferry was ended too. On a phone the back stack only, as far as Android restores it | S | Later |
| Several windows | Declared in `Info.plist` | One activity. *Not checked* in split screen | M | Later |
| Badge on Syncs | What needs a person | The same kind of count, plus runs that failed or left problems. `runtime/Syncs.kt` | S | Later |
| Badge on the app's icon | Count of approvals and conflicts. `Services/Notifications/Notifier.swift` | Android's own dot for notifications | – | Differs by platform |

## Browsing

### Views and lists

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| List view | `Features/Browse/FolderViews.swift` | `ui/browse/FolderScreen.kt` | – | Same |
| Icons view, three sizes | `FolderViews.swift` | None | M | 5 |
| Tree view | `FolderTree.swift` | None | M | 21 |
| Slideshow of a folder, with a chosen pace and full screen | `FolderSlideshow.swift` | None | M | 21 |
| View and sort remembered for each folder | `FolderModel.swift` | The sort: `ui/browse/FolderModel.kt`. There is one view only | S | 5 |
| Sort by name, date, size, kind; folders first | `FolderScreen.swift` | `ui/browse/FolderSort.kt` | – | Same |
| Thumbnails | `Services/ThumbnailStore.swift` | None. A symbol by extension | M | 5 |
| Show or hide hidden files | Menu; remembered for each location | The same | – | Same |
| Path bar: tap a folder above, long press copies the path | `FolderViews.swift` | None. Back only | S | 15 |
| Item count, hidden count, free space, "Read-only" under the list | `FolderViews.swift` | None | S | 15 |
| Pull to refresh | Yes | Yes | – | Same |
| Swipe actions: Delete and Move, Rename | `FolderViews.swift` | None. All are in the row's menu | S | Later |
| Recent folders on the Browse home | `BrowseHomeView.swift` | None. In Recents only | S | Later |
| Favorites: reorder, remove from the home list | Drag, swipe | Neither. Remove only in the folder that holds it | S | Later |
| Tapping a favorite or recent file | Opens the file | Opens its folder | S | 6 |
| Remove one entry from Recents | Swipe | Clear Recents only | S | Later |

### File actions

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Copy, Move, Rename, Delete, Share, Favorites | `ItemActions.swift` | `FolderScreen.kt`, `FolderActions.kt` | – | Same |
| Delete says how much a folder holds | No. Names the item or counts the selection, and says it cannot be undone. `FolderScreen.swift` | Yes, files and size. `DeleteDialog` | S | *iOS*, soon |
| Copy and Move open at the selection's own folder | `DestinationPicker.swift` | Start at the list of locations | S | 7 |
| Recent folders in that list | Yes | No. Favorites, then locations | S | 7 |
| New Folder | Yes | Yes | – | Same |
| New File: text, Markdown, HTML | `NameSheet.swift` | None | S | 7 |
| Paste from other apps | `Clipboard.swift` | None | S | Later |
| Add from Files…, Add from Photos… | `FolderScreen.swift` | None. Sharing to Ferry is the only way in | S | Later |
| Get Info: size of a folder, dates, path, sync, checksum | `InfoSheet.swift` | None | S | 7 |
| Duplicate | Yes | None | S | 7 |
| Compress, Extract | Yes | None | S | 7 |
| Open a zip as a folder | `Features/Viewers/ArchiveScreen.swift` | None. Goes to another app | S | 7 |
| Copy Link (SPEC §17.1) | None | None | S | Later, both |
| Rename selects the name without its extension | Yes. `NameSheet.swift` | The whole name, nothing selected | S | Later |
| Open in another app | Through Share | A button of its own in the viewer | S | *iOS*, later |

### Selecting, gestures, search

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Select several, select all | Yes | Yes, from the folder's menu | – | Same |
| Start selecting from a long press | Select in the long-press menu | Long press opens a menu without Select | S | 7 |
| Actions on a selection | Copy, Move, Delete, Compress, Share; for one also Rename, Duplicate, Get Info | Share, Copy, Move, Delete | S | 7 |
| Drag and drop: between folders, panes and locations, and with other apps | `BrowseDrop.swift` | `ui/wide/Drops.kt`, `DropPlan.kt`. Not out to other apps | S | 14 |
| Search below a folder, as you type | `Features/Search/` | `ui/browse/SearchScreen.kt` | – | Same |
| Search the whole location from inside a folder | A choice under the search field | None. Go to the top first | S | 7 |
| Actions on a search result, Show in Folder | Long-press menu | None. Tap only | S | 7 |

### Status, empty and offline

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Status of each file in a sync | A symbol, "synced" included | A word in the row, and nothing when synced | – | Differs on purpose |
| How the folder's sync is doing | A line under the path bar | A row that opens the sync | S | *iOS*: make it open the sync |
| Turning symbol on the row of a folder that is syncing | Yes | None | S | 8 |
| Not on this device: dimmed, opens from its source | Yes | The word only | S | 2 |
| All shares of a server: only what a share allows is offered | `ShareLevel.swift` | Yes | – | Same |
| "Choose One Share" when a server does not list its shares | A button on the error | Words only | S | 3 |
| Offline: old contents dimmed, a banner, Try Again | `Shared/Files/ListStates.swift` | Old contents stay and the error is a row. Not dimmed, no button, and it does not say the list is old | S | 15 |
| Empty folder | Says why (hidden files, bucket), offers Add Files | One line | S | 15 |
| Errors with the next step as a button: Unlock, Sign In, Try Again | `Shared/Setup/ProblemAlert.swift` | Unlock and Sign In where a folder could not be listed. Words and OK in a dialog | S | 9 |
| Hidden from Other Apps said on the folder | A line under the path bar | In the list of locations only | S | Later |

## Transfers

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| List of transfers with progress, stop, continue, clear | `Features/Transfers/TransfersView.swift` | `ui/transfers/TransfersScreen.kt` | – | Same |
| Pause | Yes | None. Stop ends the transfer | S | 7 |
| Details: from, to, size, each file that failed | Yes | The first failure, in the row | S | 7 |
| Remove one from the list | Swipe | Clear only | S | Later |
| Open the list at any time | In every folder's menu | Only from the strip while something runs, or a notification. Finished transfers cannot be looked up | S | 7 |
| Progress on screen | A ring in the folder's bar | A strip at the foot | – | Differs on purpose |
| Name already taken: Keep Both, Replace, Skip, for the rest too | A sheet, with Later | A dialog, with Stop | S | Later |
| Goes on with the app left | Uploads the system can take over. `Services/Transfers/` | Any copy, with a notification and Stop. `runtime/SyncService.kt` | L | *iOS*, as far as the system allows |

## Syncs

### Starting and making one

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| New Sync in three taps | `Features/Syncs/NewSyncView.swift` | `ui/syncs/NewSyncScreen.kt` | – | Same |
| Sync Now on a folder a sync has | Yes, in the folder's own menu and on its row | On its row. The open folder's own menu always offers a new sync | S | 8 |
| Stop from that menu | Yes | None | S | 8 |
| Sync to ‹folder› in one tap, and where it goes | `QuickSyncViews.swift`, Settings › One-Tap Sync | None | M | 8 |
| Notice after one tap: Options, Cancel | Yes | None | S | 8 |
| A sync that is off, or behind a locked vault | Turn On and Sync; Unlock and Sync, everywhere | Turn On and Sync on the sync's screen. No Unlock button | S | 9 |
| Mirror to the device… | On a server's folder | None. New Sync with Mirror does it | S | Later |
| Several other folders | Add Another Folder…, then and later | One only. Syncs with more are shown | M | 11 |
| Name before starting | In Options | Only afterwards | S | 11 |
| Skip Folders before the first run | Yes | Yes | – | Same |
| Warning that another sync shares a folder | Yes | None. An overlap that is refused is explained | S | 11 |
| What is chosen survives a swipe or Back | Asks to use Cancel | Back leaves at once | S | Later |

### Options

| Option | iOS/iPadOS: `NewSyncView.swift` | Android: `ui/syncs/OptionsScreen.kt` | Size | Rank |
|---|---|---|---|---|
| Name, file changed in both folders, names not synced | Yes | Yes | – | Same |
| Only on Wi-Fi, only while charging | Yes, and "its own conditions" can be switched off | Yes. A change always gives the sync its own | S | 11 |
| Mode, after the sync is made | Yes | Shown, cannot be changed | S | 11 |
| Named Wi-Fi networks | `SyncWhenSections.swift` | None. Ferry never reads the network's name on Android | M | 11 |
| Only with Tailscale, not in Low Power Mode | Yes | None | S | 11 |
| Sync .git Folders, Skip Large Files | Yes | None | S | 11 |
| Review the first run | Yes | None | S | 11 |
| Ask before removing more than a percentage | 5 to 100 | None. The core's default holds | S | 11 |
| Days in trash | 1 to 365, or off | 7, 30, 90, 365, or off | – | Same act |
| When Ferry opens, when files change, on a schedule | `SyncWhenSections.swift` | `ui/syncs/WhenRows.kt`, the same intervals | – | Same choices |
| How well a schedule is kept | When iOS gives time | To about 15 minutes, later in deep sleep | – | Platform |
| Changes while the app is closed | Found when iOS gives time | Noticed for the phone's folders, then a wait of seconds. *Not checked* while the phone sleeps | – | Platform |

### Watching and looking back

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Status, its reason, Sync Now, Stop, Review, on and off, remove | `SyncDetailView.swift`, `SyncRow.swift` | `SyncScreen.kt`, `SyncsScreen.kt` | – | Same |
| Buttons for a waiting sync: Unlock, Open Tailscale, Sign In | Yes | Words only | S | 9 |
| Actions from the list: rename, edit, turn off, history, trash, remove | Long press, swipe | None. Open the sync first | S | 9 |
| Reorder syncs | Drag | None | S | Later |
| Changes to approve, with the reasons | `PlanPreviewView.swift` | `ReviewScreen.kt` | – | Same |
| Filter, sizes and every file in the changes | Yes, page by page | First 200 for each folder, then a count | S | 9 |
| Don't Run | Go back; the sync stays stopped | A button that does the same | – | Same |
| Preview Changes when nothing asks | Yes | None | S | 9 |
| Run details, file by file | `RunDetailView.swift` | None. History is 20 lines that open nothing | M | 9 |
| Older runs | Yes | None | S | 9 |
| Pause, resume or remove one of several folders | Yes | None | S | 9 |
| Reset | Yes | None | S | 9 |
| Remove Sync and Empty Its Trash | Yes | Keeps the trash always | S | 9 |
| Strip while syncing: name, count, Stop, bar | `Features/Root/SyncStatusStrip.swift` | Name and bar. No count, no Stop | S | 8 |
| Strip on every screen | Yes | Wide: yes. Phone: only on the four tabs' first screens | S | 8 |
| How a run ended, for three seconds | Yes | None. "Needs approval" stays; the rest just disappears | S | 8 |
| List of everything syncing now | A sheet with a Stop for each | Opens the first running sync | S | 8 |

### Conflicts, problems, trash, not synced

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Open conflicts, both versions, three choices | `Features/Conflicts/` | `ConflictsScreen.kt` | – | Same |
| A conflict's own screen: preview, which is newer, Open | `ConflictDetailView.swift` | None. A version's row opens its folder | M | 17 |
| Line comparison | `LineComparisonView.swift` | None | M | 17 |
| Conflicts resolved lately | Listed for 30 days | None | S | 17 |
| All syncs' conflicts or problems in one list | Yes, at the top of Syncs | One sync at a time | S | 17 |
| Problems, with the reason and what to do | `SyncIssuesView.swift` | `ProblemsScreen.kt` | – | Same |
| Show Its Folder on a problem | Yes | None | S | 17 |
| Trash: Put Back, Empty | `Features/SyncTrash/SyncTrashView.swift` | `TrashScreen.kt` | – | Same |
| Trash by day, Put Back All, older entries | Yes | One list, newest first, up to 500 for each folder | S | 17 |
| Not Synced: list, Sync This Again | `SyncExclusionsView.swift` | `SkippedScreen.kt` | – | Same |
| Don't Sync This, afterwards | A notice with Undo and Remove Copies | Nothing is said. The copies stay | S | 8 |
| Don't Sync This on something in several syncs | Asks which, when it matters | Uses the first sync found | S | 8 |
| Remove Copies later | Yes | None | S | Later |

## Locations and connections

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| SMB, WebDAV, S3: add, test, save only when it works | `Features/Connections/` | `ui/connections/` | – | Same |
| Save anyway, for a server that is off now | Yes | None | S | 3 |
| Edit a connection, change its password | `ConnectionEditSheet.swift` | Yes: Settings, or a location's menu. `ui/connections/ConnectionScreen.kt`. | – | Same |
| Connection details: test, shares, locations on it, last answered | `ConnectionDetailView.swift` | Yes, but for the list of a server's shares | S | 19 |
| Test, line by line | `ConnectionReportView.swift` | "Connected" and the shares, or the error | S | 19 |
| A server's own certificate | Shown with its fingerprint; Trust This Certificate | Refused, and says so | M | 19 |
| Servers found on the network | `ServerFinder.swift` | None | M | 19 |
| SMB sign-in as nobody (anonymous) | Yes | Account or guest | S | 19 |
| S3: prefix, bucket in the host name | Yes | A folder instead of the prefix; the other is decided by the endpoint | S | Later |
| Home and away address | Yes | Yes | – | Same |
| Tailscale | Marked on each location; "is off", with Open Tailscale | "Is off", in words | S | 9 |
| Google Drive | Setup guide, sign-in, account, storage. `DriveSetupView.swift` | Yes. `ui/drive/`. Never seen running, and never with Google | – | Same |
| Location details: rename, kind, folder, free space | `Features/Locations/LocationDetailView.swift` | Rename and Remove in the row's menu | S | Later |
| Removing something in use | Says what goes with it, then removes all of it. `Shared/Setup/RemovalPlan.swift` | Refuses, and says to remove the sync first | M | 3 |
| A single folder of the device as a location | A Folder from Files | The whole storage only. Favorites do for the rest | S | Later |
| SD cards, USB drives | Through the system's folder picker | None. `runtime/Places.kt` knows the main storage only | M | 20 |
| Notice that passwords stay on the device | In Add Location | None | S | Later |

## Vaults

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Make, unlock, lock, remove, rename | `Features/Vaults/` | `ui/vaults/` | – | Same |
| "This folder is a vault", with Unlock | `VaultHere.swift` | `VaultScreens.kt` | – | Same |
| Add an existing vault from a list of locations | `AddVaultView.swift` | Only by opening its folder | S | Later |
| Password kept, then opened with | Face ID or Touch ID, each time | Nothing: an empty field is enough. The password is in the Keystore | M | 13 |
| A kept password opens the vault for syncs while Ferry is closed | No. The sync waits | Yes, it is what the switch says | M | Differs; the owner decides |
| Vault settings: lock after, keep password, cipher, format | `VaultDetailView.swift` | None. A password once kept cannot be let go without removing the vault | S | 13 |
| All vaults in one list, Lock All Vaults | `VaultsView.swift` | None. Vaults are among the locations | S | 13 |
| Password strength | `PasswordStrength.swift` | At least 8 characters | S | Later |
| Cipher and "lock after" when making one | Yes | Defaults only | S | Later |
| Unaudited notice | Yes, when making one and in the list | When making one | S | Later |
| Change a vault's password | None | None | M | Later, both |

## Git and GitHub

In this branch Android has none. The branch `android` has screens for each row marked "written": checked by
file and by its words, not read line by line or run.

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Clone from an address or from GitHub | `Features/Git/AddRepositoryView.swift` | Yes: `AddRepositoryScreen.kt` | – | Same |
| Branch and Sync at the top of a folder | `RepositoryBar.swift` | Yes: `RepositoryBar.kt` | – | Same |
| Changes, stage, commit, discard, put back | `ChangesView.swift`, `DiffView.swift` | Yes: `ChangesScreen.kt`, `DiffScreen.kt` | – | Same |
| History, branches | `HistoryView.swift`, `BranchesView.swift` | Yes: `HistoryScreen.kt`, `BranchesScreen.kt` | – | Same |
| Both have changed: push to a new branch | `ConflictExitView.swift` | Yes: `ConflictExitScreen` in `BranchesScreen.kt` | – | Same |
| Pull requests | `PullRequestsView.swift` | Yes: `PullRequestScreens.kt` | – | Same |
| GitHub sign-in, settings | `GitHubSignIn.swift`, `GitSettingsView.swift` | Yes: `GitHubSignInScreen.kt`, `GitSettingsScreens.kt` | – | Same |
| Cloning while the app is left | "Keep Ferry open until it is done" | Goes on, with a notification, by its own words | M | *iOS*, later |

## Viewers and editor

| Kind of file | iOS/iPadOS: `Features/Viewers/ViewerRegistry.swift` | Android: `ui/viewers/Viewers.kt` | Size | Rank |
|---|---|---|---|---|
| Pictures, with zoom | Yes | JPEG, PNG, GIF, WebP, HEIC, AVIF, BMP | – | Same |
| SVG, TIFF, raw photos | SVG its own viewer; the rest as the system can | Another app | S | Later |
| PDF | Yes | Yes. No zoom, no search, none with a password | S | 6 |
| Sound and video, played from the server | Yes. Picture in picture | Yes. Pauses when Ferry is left | S | Later |
| Text and code | Editor, with colors and line numbers | Plain, to read and copy. An unknown extension goes to another app | L | 24 |
| Very large text | Read page by page | *Not checked* beyond what the core's small read allows | S | Later |
| Markdown | Shown as a page, with the source beside it | Source only | M | 12 |
| HTML | Shown as a page, scripts off, two switches | Source only | M | 12 |
| Office documents | Quick Look | Another app | – | Platform |
| Anything else | Quick Look, then Share | Another app | – | Platform |

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Swipe to the next file, "3 of 20" | `ViewerScreen.swift` | None | M | 6 |
| Slideshow in the viewer | Yes | None | S | 21 |
| Share, Get Info | Both | Share | S | 7 |
| How far a file has been fetched | A bar with the size | A turning circle | S | 6 |
| Editing, find and replace, undo, extra keys, unsaved text kept | `Features/Editor/` | None | L | 24 |

## Settings, App Lock, Welcome, Help, Diagnostics

| Setting or screen | iOS/iPadOS | Android: `ui/settings/SettingsScreen.kt` | Size | Rank |
|---|---|---|---|---|
| Device name, used in conflict copies | Yes | None | S | 16 |
| Theme: system, light, dark | Yes | Follows the phone | S | 16 |
| Accent color | Eleven, or the system's | The wallpaper's colors | – | Differs by platform |
| Default view, icon size, folders first, hidden files | Yes | None | S | 4 |
| Decorative Animations | Yes | None, and nothing to switch off | – | 23 |
| Ask before large transfers on mobile data | Yes, on the branch `git` | Nothing is asked until the app calls `askBeforeLargeTransfers()` and shows `TransferRecord.mobileData` | S | 16 |
| Transfers at once | Yes, on the branch `git` | The core obeys it once `git` is merged. No setting | S | 16 |
| Remote thumbnails | Yes, on the branch `git` | The core obeys it once `git` is merged. No setting, and no thumbnails yet | S | 16 |
| Thumbnail cache size | Yes | None | S | 5 |
| Keep recents, how many | Yes | None | S | 16 |
| Show Vaults' Encrypted Files | Yes | None. *Not checked* whether any would be listed | S | Later |
| One-Tap Sync | Yes | None | S | 8 |
| Lock vaults after; Lock All Vaults Now | Yes | None. The core's 10 minutes hold | S | 13 |
| Notifications: overdue, approval, conflicts, failed, locked vault | A switch for each | Android's own page for Ferry; one group for all of these | S | 16 |
| Notification when a background sync finishes | Yes | Yes | – | Same |
| Locations and connections | `PlacesView.swift` | Connections, to open and to remove. No locations | S | 19 |
| Git and GitHub | Yes | Yes | – | Same |
| Files access, running while asleep | – | Yes | – | Platform |
| App Lock: biometrics, passcode or PIN, lock after, blank in the app switcher | `Features/AppLock/` | None | L | 13 |
| Welcome | Three steps. `Features/Welcome/` | None. Opens on Browse, which asks for files access | M | 23 |
| Help: 18 pages, search, links from screens | `Features/Handbook/` | None | M | 18 |
| Background Activity | `Features/Diagnostics/BackgroundRunsView.swift` | None | M | 23 |
| Self-test, database check, log, diagnostic report | `Features/Diagnostics/`, `DiagnosticsView.swift` | None | M | 23 |
| Export the configuration (no import on either) | `DatabaseSection.swift` | None | S | 23 |
| Version, Acknowledgments | Yes | Yes | – | Same |

## Notifications, automation, sharing

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Overdue, needs approval, conflict, failed, sign-in, locked vault, finished | `Services/Notifications/` | `runtime/Notices.kt` | – | Same |
| Buttons on them | Sync Now, Review, Open, Unlock | Sync Now, Review Changes, Look at Them. None to unlock | S | 9 |
| "Finished with problems" after a background sync | None found | Once, until a run goes well | S | *iOS*, soon |
| Overdue when Ferry got no time at all | Set in advance with the system | At the next background start | S | Later |
| Progress while Ferry is left | Live Activity, for runs somebody started | A notification, for any run or copy, with Stop | – | Platform |
| Shortcuts and automation | Eight actions. `Services/Intents/` | None. SPEC §21.2 is not built | M | 22 |
| Links `ferry://` | `Services/Notifications/FerryLink.swift` | None | S | 22 |
| Long press on the app's icon | Syncs, Recents, Transfers | None | S | 22 |
| Widgets on the home screen | None. The widget extension holds the Live Activity only | None | M | Later, both |
| Share files into Ferry | Extension: a place at once, or Decide in Ferry | Opens Ferry and asks where | – | Same act |
| Share text or a link into Ferry | Yes | Does nothing | S | 2 |
| Decide later about something shared | Yes. Kept until decided | Cancel drops it. The other app still has it | S | Later |
| Share out, several files | Yes | Yes | – | Same |
| Open a file from another app in Ferry | Only a Google client file | None | S | Later, both |

## Look, feel and accessibility

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Screen reader | A spoken line for each row; the start and end of runs are said | Labels on buttons and headings, status in words. Runs are not announced. *Not checked* with TalkBack | M | 23 |
| Password never read aloud | The system's field | Bullets only. `PasswordField` | – | Same |
| Largest text size | *Not checked* here; an audit test exists | *Not checked* | S | 23 |
| Reduce Motion | Followed | Nothing of Ferry's own moves | – | Same |
| Keyboard shortcuts | About 30: folder, sidebar, tree, slideshow | None of Ferry's own | M | 23 |
| Haptics | Transfer done or failed, sync finished, saved, path copied | Only what Android gives a long press | S | 23 |
| Moving ferry, drawings on empty lists | `SyncStatusStrip.swift` | None | S | 23 |
| Colors from the wallpaper | – | `ui/FerryTheme.kt` | – | Platform |
| Themed icon | *Not checked* | Yes, a one-color layer | – | Platform |
| Predictive back | – | Switched on in the manifest. *Not checked* on every screen | – | Platform |
| Light and dark | Yes | Yes | – | Same |
| Languages | English | English, all in `strings.xml` | – | Same |

## What Android has and iOS lacks

Only what iOS could have. The rest is in the next table.

| Feature | Android | What iOS would need | Size |
|---|---|---|---|
| Notification that a background sync left files undone | `runtime/Notices.kt` | The same check when a run ends | S |
| Delete says how many files and how much a folder holds | `ui/browse/FolderScreen.kt` | The core's folder size, asked before the question | S |
| The sync's row in a folder opens the sync | `ui/browse/FolderScreen.kt` | Make the line under the path bar a button | S |
| Open in Another App as its own button | `ui/viewers/ViewerScreen.kt` | A button beside Share | S |
| Cloning goes on when the app is left | Branch `android` | A continued task, as for a sync | M |
| Vault opened for background syncs by its kept password | `ui/vaults/VaultsModel.kt` | A decision first: iOS keeps the password behind Face ID on purpose | M |

## What can only be on one platform

| Feature | Where | Why it cannot match |
|---|---|---|
| iCloud Drive: whole drive, Ferry's folder, Download Now, Remove Download | iOS | Apple offers it to Android apps in no form |
| Show in Files, A Folder from Files, Use All of On My iPhone | iOS | They belong to the Files app. Android needs none: other apps see the same folders |
| Quick Look for office documents | iOS | A part of iOS. Android hands them to another app |
| Live Activity, Dynamic Island | iOS | Android's form is the progress notification |
| Shortcuts app, Siri | iOS | Android's form is a request from an automation app (SPEC §21.2) |
| All Files Access: every folder, synced while closed | Android | iOS gives an app its own folder, and others only when chosen |
| A schedule Ferry can promise | Android | iOS decides when a closed app gets time |
| Changes noticed while closed | Android | iOS does not start an app for them |
| Running while the phone sleeps, notification groups | Android | iOS has no such settings for an app |
| Colors from the wallpaper | Android | iOS does not give them to an app |
| Asking for the local network with a sentence of Ferry's own first | Android 17 | iOS shows its own question, with Ferry's words in it |

## iPhone and iPad: two panes

SPEC §16.1, "Two panes", is the owner's word for all three. What the iPhone and iPad app lacks of it, read from
`Features/Browse/BrowseRoot.swift` on 2026-12-29 and not run:

| Wanted | iPad today | iPhone today | Size |
|---|---|---|---|
| Two panes at all, one above the other when upright | Side by side only | One pane | L |
| Each pane a whole Ferry: files, players, syncs, Git, forms, each with its own way back | Folders. A file covers both | – | L |
| The choice Automatic, Side by Side, One Above the Other, remembered for each shape of window | None | – | M |
| A divider that is dragged, with Swap Panes, Enlarge This Pane and Show One Pane | *Not checked* | – | M |
| Copy to and Move to the other pane's folder in one tap; Open in Other Pane | Dragging. The rest *not checked* | – | S |
| Two players at once, each with a button that silences it | *Not checked* | – | S |

## Not checked

- Nothing was run on either platform. Everything marked *not checked* above needs a device.
- The Git screens on the branch `android`, beyond their files and their words.
- Behavior after Ferry was ended by the system, TalkBack, the largest text sizes, and split screen on Android.

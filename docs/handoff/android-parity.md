# Handoff: android parity

What the iPhone and iPad app does and the Android app does not, the other way round, and what both do
differently. The owner's rule: functionality stays the same on every platform. "They obviously don't need
to look the same, but they need to act the same when possible."

This is a working list. Change a row in the commit that changes the feature.

**How it was made.** Read from the code on 2026-12-29, in the branch `android-wide` at `6a568c8`: the Swift
under `apple/` and all of `android/app/src/main`. Nothing was built or run for it. "Has" means the code is
there, not that it was tried on a device. What could not be settled that way says *not checked*.

The order of the work, with what is unproven first, is in [android.md](android.md), "What is next".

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
| 5 | Thumbnails, then the Icons view | M | **Done** 2026-12-30 |
| 6 | Swipe to the next file in the viewer. Open a file at once from Favorites, Recents and search | M | **Done** 2026-12-30 |
| 7 | Get Info, Duplicate, New File, Compress, Extract, opening a zip, and Select on long press | M | **Done** 2026-12-30 |
| 8 | Sync from a folder in one tap, with Stop, Options and Undo | M | **Done** 2026-12-30 |
| 9 | Preview Changes at any time, run details, Pause for one folder, more actions on a sync's row | M | **Done** 2026-12-30 |
| 10 | Git and GitHub | L | **Written**, and in part walked. GitHub has never run. See `android.md` |
| 11 | The options of a sync that are missing: several folders, mode afterwards, safety limits, named Wi-Fi, Tailscale | M | **Done** 2026-12-30 |
| 12 | Markdown and HTML shown as pages | M | **Done** 2026-12-30 |
| 13 | App Lock, and fingerprint or face for vaults | L | **Done** 2026-12-30. Not tried with a real finger or face |
| 14 | Drag and drop | M | **Done** 2026-12-29 between folders, panes and locations; out to other apps 2026-12-30. Neither files from another app nor files to one: tried |
| 15 | Path bar, the "last known contents" banner with Try Again, the folder's count and free space | S | **Done** 2027-01-01 |
| 16 | Settings: appearance, recents, vault locking, each notification, device name | M | **Done** 2027-01-01 |
| 17 | A conflict's own screen: preview, Open, line comparison, a question before a version is deleted | M | **Done** 2027-01-01 |
| 18 | Help | M | **Done** 2027-01-01, with pages of its own |
| 19 | Servers found on the network, a server's own certificate, connection details | M | **Done** 2027-01-01, but for an S3 server's own certificate, which needs the core |
| 20 | SD cards and USB drives | M | **Done** 2027-01-01: seen, browsed, copied to and from, taken out. Syncing them needs the core first. Never tried with a real card |
| 21 | Slideshow and Tree views | M | **Done** 2027-01-01 |
| 22 | Links, icon shortcuts, automation from other apps | M | **Done** 2027-01-01 |
| 23 | Welcome, Diagnostics, keyboard shortcuts, haptics, decoration | M | **Done** 2027-01-01, except the export of the configuration, which the core does not have. Nobody has listened to it with TalkBack |
| 24 | Text editor | L | The owner's word is there, 2027-01-01: after 0.13.0 |
| 25 | Everything in [android-catch-up.md](android-catch-up.md) | L | Found by reading both apps again, 2027-01-01. **Where it and the tables below disagree, it is right** |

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
| Two panes, Show Two Panes, Close Pane | Two whole Ferrys, on iPhone too. `Features/Root/{WindowView,WindowPlan,PanePlan,PaneDeck,PaneView}.swift` | Two whole Ferrys, on phones too. `ui/wide/Panes.kt`, `PanePlan.kt`, `Shell.kt` | – | Same |
| Opens where it was left after a relaunch | `App/Restoration.swift` | In a wide window the last place, after Ferry was ended too. On a phone the back stack only, as far as Android restores it | S | Later |
| Several windows | Declared in `Info.plist` | One activity. *Not checked* in split screen | M | Later |
| Badge on Syncs | What needs a person | The same kind of count, plus runs that failed or left problems. `runtime/Syncs.kt` | S | Later |
| Badge on the app's icon | Count of approvals and conflicts. `Services/Notifications/Notifier.swift` | Android's own dot for notifications | – | Differs by platform |

## Browsing

### Views and lists

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| List view | `Features/Browse/FolderViews.swift` | `ui/browse/FolderScreen.kt` | – | Same |
| Icons view, three sizes | `FolderViews.swift` | `ItemCell` in `ui/browse/FolderItems.kt` | – | Same |
| Tree view | `FolderTree.swift` | `ui/browse/FolderTree.kt`, `TreeRows.kt` | – | Same |
| Slideshow of a folder, with a chosen pace and full screen | `FolderSlideshow.swift` | `ui/browse/FolderSlideshow.kt`. No moving film seen in it yet: the emulator cannot decode one | – | Same |
| View and sort remembered for each folder | `FolderModel.swift` | `ui/browse/FolderModel.kt` | – | Same |
| Sort by name, date, size, kind; folders first | `FolderScreen.swift` | `ui/browse/FolderSort.kt` | – | Same |
| Thumbnails | `Services/ThumbnailStore.swift` | `runtime/Thumbnails.kt`, `ui/browse/FileIcon.kt`. Not of office documents: Android draws none | – | Same |
| Show or hide hidden files | Menu; remembered for each location | The same | – | Same |
| Path bar: tap a folder above, long press copies the path | `FolderViews.swift` | `ui/browse/FolderHead.kt`. In a short pane, and on a phone on its side, the folders above are behind the title, as on iPhone, with Copy Path under them. At the top of a place there is no path to show | – | Same |
| Item count, hidden count, free space, "Read-only" under the list | `FolderViews.swift` | The same, in one line | – | Same |
| Pull to refresh | Yes | Yes | – | Same |
| Swipe actions: Delete and Move, Rename | `FolderViews.swift` | None. All are in the row's menu | S | Later |
| Recent folders on the Browse home | `BrowseHomeView.swift` | None. In Recents only | S | Later |
| Favorites: reorder, remove from the home list | Drag, swipe | Neither. Remove only in the folder that holds it | S | Later |
| Tapping a favorite or recent file | Opens the file | Opens the file; a long press has Show in Folder | – | Same |
| Remove one entry from Recents | Swipe | Clear Recents only | S | Later |

### File actions

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Copy, Move, Rename, Delete, Share, Favorites | `ItemActions.swift` | `FolderScreen.kt`, `FolderActions.kt` | – | Same |
| Delete says how much a folder holds | Yes, files and size. `ItemActions.swift` | Yes, files and size. `DeleteDialog` | – | Same |
| Copy and Move open at the selection's own folder | `DestinationPicker.swift` | Start at the list of locations | S | 7 |
| Recent folders in that list | Yes | No. Favorites, then locations | S | 7 |
| New Folder | Yes | Yes | – | Same |
| New File: text, Markdown, HTML | `NameSheet.swift` | In a folder's menu | – | Same |
| Paste from other apps | `Clipboard.swift` | None | S | Later |
| Add from Files…, Add from Photos… | `FolderScreen.swift` | None. Sharing to Ferry is the only way in | S | Later |
| Get Info: size of a folder, dates, path, sync, checksum | `InfoSheet.swift` | `ui/browse/InfoSheet.kt` | – | Same |
| Duplicate | Yes | Yes | – | Same |
| Compress, Extract | Yes | Yes | – | Same |
| Open a zip as a folder | `Features/Viewers/ArchiveScreen.swift` | `ui/browse/ArchiveScreen.kt` | – | Same |
| Copy Link (SPEC §17.1) | None | None | S | Later, both |
| Rename selects the name without its extension | Yes. `NameSheet.swift` | The whole name, nothing selected | S | Later |
| Open in another app | Through Share | A button of its own in the viewer | S | *iOS*, later |

### Selecting, gestures, search

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Select several, select all | Yes | Yes, from the folder's menu | – | Same |
| Start selecting from a long press | Select in the long-press menu | The same | – | Same |
| Actions on a selection | Copy, Move, Delete, Compress, Share; for one also Rename, Duplicate, Get Info | Share, Copy, Move, Delete, Compress. For one, its row's menu | S | Later |
| Drag and drop: between folders, panes and locations, and with other apps | `BrowseDrop.swift` | `ui/wide/Drops.kt`, `runtime/CarriedFiles.kt`. A folder does not go to another app | – | Same |
| Search below a folder, as you type | `Features/Search/` | `ui/browse/SearchScreen.kt` | – | Same |
| Search the whole location from inside a folder | A choice under the search field | None. Go to the top first | S | 7 |
| Actions on a search result, Show in Folder | Long-press menu | None. Tap only | S | 7 |

### Status, empty and offline

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Status of each file in a sync | A symbol, "synced" included | A word in the row, and nothing when synced | – | Differs on purpose |
| How the folder's sync is doing | A line under the path bar that opens the sync | A row that opens the sync | – | Same |
| Turning symbol on the row of a folder that is syncing | Yes | None | S | 8 |
| Not on this device: dimmed, opens from its source | Yes | The word only | S | 2 |
| All shares of a server: only what a share allows is offered | `ShareLevel.swift` | Yes | – | Same |
| "Choose One Share" when a server does not list its shares | A button on the error | Words only | S | 3 |
| Offline: old contents dimmed, a banner, Try Again | `Shared/Files/ListStates.swift` | The same. A refused sign-in has its Sign In in the banner too | – | Same |
| Empty folder | Says why (hidden files, bucket), offers Add Files | The same. Add Files is in the folder's menu too | – | Same |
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
| Sync Now on a folder a sync has, and Stop | Yes, in the folder's own menu and on its row | `ui/syncs/QuickSyncItems.kt`, in both | – | Same |
| Sync to ‹folder› in one tap, and where it goes | `QuickSyncViews.swift`, Settings › One-Tap Sync | `runtime/QuickSync.kt`, Settings › One-Tap Sync | – | Same |
| Notice after one tap: Options, Cancel | Yes | Yes | – | Same |
| A sync that is off, or behind a locked vault | Turn On and Sync; Unlock and Sync, everywhere | The same, from a folder's menu. On a sync's own screen, Turn On and Sync; no Unlock button there | S | Later |
| Mirror to the device… | On a server's folder | None. New Sync with Mirror does it | S | Later |
| Several other folders | Add Another Folder…, then and later | The same | – | Same |
| Name before starting | In Options | On the form | – | Same |
| Skip Folders before the first run | Yes | Yes | – | Same |
| Warning that another sync shares a folder | A line on the form | A question when it starts | – | Same act |
| What is chosen survives a swipe or Back | Asks to use Cancel | Back leaves at once | S | Later |

### Options

| Option | iOS/iPadOS: `NewSyncView.swift` | Android: `ui/syncs/OptionsScreen.kt` | Size | Rank |
|---|---|---|---|---|
| Name, file changed in both folders, names not synced | Yes | Yes | – | Same |
| Only on Wi-Fi, only while charging; its own conditions, or the default | Yes | Yes | – | Same |
| Mode, after the sync is made | Yes | Yes. It says first that the next run waits for the person | – | Same |
| Named Wi-Fi networks | `SyncWhenSections.swift` | `ui/syncs/WifiNamesScreen.kt`. Asks for the location only there, and once more for while Ferry is closed. *Not checked* against a real network | – | Same |
| Only with Tailscale, not in Low Power Mode | Yes | Yes; Battery Saver | – | Same |
| Sync .git Folders, Skip Large Files | Yes; any size in MB | Yes; one of six sizes | – | Same act |
| Review the first run | Yes | Yes, on the form too | – | Same |
| Ask before removing more than a percentage | 5 to 100 | 5, 10, 25, 50, 75 or 100 | – | Same act |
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
| Save anyway, for a server that is off now | Yes | Save It Anyway, for Later | – | Same |
| Edit a connection, change its password | `ConnectionEditSheet.swift` | Yes: Settings, or a location's menu. `ui/connections/ConnectionScreen.kt`. | – | Same |
| Connection details: test, shares, locations on it, last answered | `ConnectionDetailView.swift` | `ui/connections/ConnectionScreen.kt` | – | Same |
| Test, line by line | `ConnectionReportView.swift` | `ui/connections/ReportRows.kt` | – | Same |
| A server's own certificate | Shown with its fingerprint; Trust This Certificate | The same for WebDAV, `ui/connections/Certificates.kt`. S3 waits for the core | S | Later |
| Servers found on the network | `ServerFinder.swift` | `runtime/ServerDiscovery.kt`, on Add Location. Never tried with a server that announces itself on a real network | – | Same |
| SMB sign-in as nobody (anonymous) | Yes | Yes | – | Same |
| S3: prefix, bucket in the host name | Yes | A folder instead of the prefix; the other is decided by the endpoint | S | Later |
| Home and away address | Yes | Yes | – | Same |
| Tailscale | Marked on each location; "is off", with Open Tailscale | "Is off", in words | S | 9 |
| Google Drive | Setup guide, sign-in, account, storage. `DriveSetupView.swift` | Yes. `ui/drive/`. Never seen running, and never with Google | – | Same |
| Location details: rename, kind, folder, free space | `Features/Locations/LocationDetailView.swift` | `ui/places/LocationScreen.kt` | – | Same |
| Removing something in use | Says what goes with it, then removes all of it. `Shared/Setup/RemovalPlan.swift` | The same. `runtime/RemovalPlan.kt` | – | Same |
| A single folder of the device as a location | A Folder from Files | The whole storage only. Favorites do for the rest | S | Later |
| SD cards, USB drives | Through the system's folder picker | They add themselves. `runtime/Volumes.kt`. Not synced yet: the core first | M | Later |
| Notice that passwords stay on the device | In Add Location | None | S | Later |

## Vaults

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Make, unlock, lock, remove, rename | `Features/Vaults/` | `ui/vaults/` | – | Same |
| "This folder is a vault", with Unlock | `VaultHere.swift` | `VaultScreens.kt` | – | Same |
| Add an existing vault from a list of locations | `AddVaultView.swift` | Only by opening its folder | S | Later |
| Password kept, then opened with | Face ID or Touch ID, each time | Fingerprint or face, each time; without one the password is typed | – | Same |
| A kept password opens the vault for syncs while Ferry is closed | No. The sync waits | A switch of its own, off at first (SPEC §10.5) | M | Differs; the owner decides |
| Vault settings: lock after, keep password, cipher, format | `VaultDetailView.swift` | `ui/vaults/VaultSettingsScreen.kt` | – | Same |
| All vaults in one list, Lock All Vaults | `VaultsView.swift` | Lock All Vaults Now, in Settings › App Lock and Vaults. Vaults are among the locations | – | Same act |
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
| PDF | `Features/Viewers/`, SPEC §22.10 | `ui/viewers/pdf/`. All of it but Recognize Text, Notes Beside It and a selection over more than one page; the words of a page from Android 15, or with Google's update of the system | – | Same |
| Sound and video, played from the server | Yes. Picture in picture | Yes. Pauses when Ferry is left | S | Later |
| Text and code | Editor, with colors and line numbers | Plain, to read and copy. An unknown extension goes to another app | L | 24 |
| Very large text | Read page by page | *Not checked* beyond what the core's small read allows | S | Later |
| Markdown | Shown as a page, with the source beside it | `ui/viewers/PageViewer.kt`, by the iPhone app's own rules, until the core does it for both | – | Same |
| HTML | Shown as a page, scripts off, two switches | `ui/viewers/PageViewer.kt`; the switches are in a menu, and scripts bring the internet with them | – | Same, but for that |
| Office documents | Quick Look | Another app | – | Platform |
| Anything else | Quick Look, then Share | Another app | – | Platform |

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Swipe to the next file, "3 of 20" | `ViewerScreen.swift` | `ui/viewers/ViewerScreen.kt`, `Neighbors.kt` | – | Same |
| Slideshow in the viewer | Yes | `ui/viewers/ViewerSlideshow.kt` | – | Same |
| Share, Get Info | Both | Share; Get Info from the file's row | S | Later |
| How far a file has been fetched | A bar with the size | A turning circle | S | 6 |
| Editing, find and replace, undo, extra keys, unsaved text kept | `Features/Editor/` | None | L | 24 |

## Settings, App Lock, Welcome, Help, Diagnostics

| Setting or screen | iOS/iPadOS | Android: `ui/settings/SettingsScreen.kt` | Size | Rank |
|---|---|---|---|---|
| Device name, used in conflict copies | Yes | `runtime/Device.kt`; at first the maker and model | – | Same |
| Theme: system, light, dark | Yes | `ui/settings/AppearanceScreen.kt` | – | Same |
| Accent color | Eleven, or the system's | The wallpaper's colors | – | Differs by platform |
| Default view, icon size, folders first, hidden files | Yes | `ui/settings/AppearanceScreen.kt` | – | Same |
| Decorative Animations | Yes | `ui/settings/AppearanceScreen.kt` | – | Same |
| Ask before large transfers on mobile data | Yes | `TransferQuestions` in `ui/transfers/TransfersScreen.kt`; `ui/settings/FileRows.kt` | – | Same |
| Transfers at once | Yes | `ui/settings/FileRows.kt` | – | Same |
| Remote thumbnails | Yes | `ui/settings/FileRows.kt` | – | Same |
| Thumbnail cache size | Yes | `ui/settings/FileRows.kt` | – | Same |
| Keep recents, how many | Yes. What was listed before is still shown once switched off | `ui/settings/RecentRows.kt`. Hidden at once | S | *iOS* |
| Show Vaults' Encrypted Files | Yes | Not needed: the list of places leaves those out | – | Platform |
| One-Tap Sync | Yes | Yes | – | Same |
| Lock vaults after; Lock All Vaults Now | Yes | `ui/settings/SecurityScreen.kt` | – | Same |
| Notifications: overdue, approval, conflicts, failed, locked vault | A switch for each | `ui/settings/NotificationsScreen.kt`: a switch and a channel of Android for each | – | Same |
| Notification when a background sync finishes | Yes | Yes | – | Same |
| Locations and connections | `PlacesView.swift` | One page for both. `ui/places/` | – | Same |
| Git and GitHub | Yes | Yes | – | Same |
| Files access, running while asleep | – | Yes | – | Platform |
| App Lock: biometrics, passcode or PIN, lock after, blank in the app switcher | `Features/AppLock/` | `runtime/AppLock.kt`, `ui/lock/` | – | Same |
| Welcome | Three steps. `Features/Welcome/` | Three steps, after a fresh install only. `runtime/Welcome.kt` | – | Same |
| Help: 18 pages, search, links from screens | `Features/Handbook/` | `ui/help/`, `assets/help/`. Also links from a page to a screen, and a page opened at the words that were found | S | *iOS*, later |
| Background Activity | `Features/Diagnostics/BackgroundRunsView.swift` | `ui/diagnostics/WakesScreen.kt`. Also why Android ended Ferry | – | Same |
| Self-test, database check, log, diagnostic report | `Features/Diagnostics/`, `DiagnosticsView.swift` | `ui/diagnostics/`. The self-test leaves out what belongs to the platform | – | Same |
| Export the configuration (no import on either) | `DatabaseSection.swift` has the button, and it fails: the core cannot do it | None, and no button | M | Waits for the core |
| Version, Acknowledgments | Yes | Yes | – | Same |

## Notifications, automation, sharing

| Feature | iOS/iPadOS | Android | Size | Rank |
|---|---|---|---|---|
| Overdue, needs approval, conflict, failed, sign-in, locked vault, finished | `Services/Notifications/` | `runtime/Notices.kt` | – | Same |
| Buttons on them | Sync Now, Review, Open, Unlock | Sync Now, Review Changes, Look at Them. None to unlock | S | 9 |
| "Finished with problems" after a background sync | None found | Once, until a run goes well | S | *iOS*, soon |
| Overdue when Ferry got no time at all | Set in advance with the system | At the next background start | S | Later |
| Progress while Ferry is left | Live Activity, for runs somebody started | A notification, for any run or copy, with Stop | – | Platform |
| Shortcuts and automation | Eight actions. `Services/Intents/` | Four requests, by broadcast or plug-in: one sync, everything due, status, lock vaults (SPEC §21.2). Tasker and its like themselves not tried | – | Same |
| Links `ferry://` | `Services/Notifications/FerryLink.swift` | `runtime/FerryLink.kt`, and three shortcuts on the icon | – | Same |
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
| Screen reader | A spoken line for each row; the start and end of runs are said | The same. `ui/browse/FolderKeys.kt`. *Not heard* with TalkBack: the emulators have none | – | Same |
| Password never read aloud | The system's field | Bullets only. `PasswordField` | – | Same |
| Largest text size | *Not checked* here; an audit test exists | Looked at on the main screens, Welcome, Diagnostics, Notifications and the top of a conflict. *Not checked* elsewhere | S | Rest open |
| Reduce Motion | Followed | Followed: Android's Remove Animations | – | Same |
| Keyboard shortcuts | About 30: folder, sidebar, tree, slideshow | The same, with Ctrl. `ui/wide/Keys.kt` | – | Same |
| Haptics | Transfer done or failed, sync finished, saved, path copied | The same, without “saved”, which needs the editor | – | Same |
| Moving ferry, drawings on empty lists | `SyncStatusStrip.swift` | `ui/common/`. None at pull to refresh | – | Same |
| Colors from the wallpaper | – | `ui/FerryTheme.kt` | – | Platform |
| Themed icon | *Not checked* | Yes, a one-color layer | – | Platform |
| Predictive back | – | Switched on in the manifest. *Not checked* on every screen | – | Platform |
| Light and dark | Yes | Yes | – | Same |
| Languages | English | English, all in `strings.xml` | – | Same |

## What Android has and iOS lacks

Only what iOS could have. The rest is in the next table.

| Feature | Android | What iOS would need | Size |
|---|---|---|---|
| Open in Another App as its own button | `ui/viewers/ViewerScreen.kt` | A button beside Share | S |
| Cloning goes on when the app is left | Branch `android` | A continued task, as for a sync | M |
| Vault opened for background syncs, by a switch of its own | `ui/vaults/VaultSettingsScreen.kt` | A decision first: iOS keeps the password behind Face ID on purpose | M |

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

Built on 2026-12-29 and 30: SPEC §16.1, with "Two panes on iPhone and iPad: where they differ". How, and what was not
tried: [ios-panes.md](ios-panes.md).

## Not checked

- Nothing was run on either platform. Everything marked *not checked* above needs a device.
- The Git screens on the branch `android`, beyond their files and their words.
- Behavior after Ferry was ended by the system, TalkBack, the largest text sizes, and split screen on Android.

# Handoff: Android on wide windows

The sidebar of the Android app, and what folding, turning and resizing do to it. The rules are in SPEC §16.1,
"On Android". What Android still lacks against the iPhone and iPad is in [android-parity.md](android-parity.md).

## What exists

All in `android/app/src/main/kotlin/com/roadwaffle/ferry/ui/wide/`:

| File | What it does |
|---|---|
| `WindowPlan.kt` | The widths, as one pure function: sidebar or tabs, how wide, two folders or one, card or whole screen |
| `Shell.kt` | What is open: three stacks of screens (the place, a second folder, short tasks), and which of them a route goes to. Remembers the sidebar, the folded list of syncs and the last place |
| `Layout.kt` | Puts them in the window. The stacks stand at one place in the tree at every width, which is why a fold loses nothing |
| `Sidebar.kt`, `SidebarRow.kt`, `SyncsSummary.kt`, `StatusStrip.kt` | The sidebar |
| `Card.kt`, `Bar.kt`, `Folds.kt`, `Keys.kt` | A task's card; the bar's first button and Back; the hinge; the keyboard |

`FerryRoot.kt` keeps the routes. Its graph is built once for each stack, with a `Navigator` in place of
navigation's own controller. The Activity handles changes of size itself (`configChanges` in the manifest).

## To add a screen

- A place (a folder, a repository) needs nothing: it opens in the stack it was opened from.
- A short task (a form, a picker) goes in the list of task routes in `Shell.route`. It is then a card on a wide window.
- `navigationIcon = { BackButton(onBack) }` gives the right button at every width: back, close, or show the sidebar.
- `contentPadding = readable()` on its list keeps lines and forms from growing too wide.

## Git beside the sidebar

- Cloning, GitHub's sign-in and the Git settings are cards. A repository and everything under it (changes, history,
  branches, pull requests) are places: they take the room of the folder.
- A repository stands among the Locations, as on the iPad, with its branch beneath. It is a folder inside another
  place, which the core marks as hidden, so `PlacesState.listed` asks for repositories as well.
- Its menu offers Open Repository alone. That shows its folder first and the repository over it, so that the sidebar
  marks the right row and Back leads to the files.
- The Git screens were written for a phone. Their lists and forms now keep to `readable()`; a diff has the whole width.
- **None of this was seen on a wide window.** Look at: a pull request opened from a notification while a card is open;
  GitHub's code page coming back to its card; cloning from Add Location; the two bars at the top of a folder.

## To run it

`make android-foldable` starts an emulator of its own, `ferryfold`, beside the usual one.
`make android-walk-wide` walks it and leaves pictures of every size in `android/build/wide/`. It needs no server.
`make android-foldable-stop` ends it. `scripts/android/foldable.sh half` half-opens it.

## What surprised

- A `BackHandler` that is composed only in a wide window comes after the screen's own when the phone is unfolded,
  and then goes first: Back left Ferry in the middle of a selection. It is always there now, and only enabled.
- Android leaves the fold out of what it reports while `wm size` overrides the screen's size.
- A Fold is as wide as a tablet when it is open. It is called "This Phone" because it has a hinge sensor or is made
  for calls (`isTablet` in `runtime/Places.kt`). The emulator shows only the second sign. Not seen on a real one, and
  a tablet that makes calls is called a phone too.

## Not proven

- On a real folding phone. Everything was seen in an emulator with Android 17.
- With TalkBack switched on. The labels and the order were read from what Android reports to it.
- Editing a connection and signing in again: unit tests over the real core, with no server. Not seen on a device.
  To see it, with `make stores-up`: add the Samba share, change the account's password in the form to a wrong one,
  open the folder, press Sign In…, and type the right one. Then the notification: a sync whose sign-in is refused
  should post "needs you to sign in again", and a tap on it should open the connection.
- Google Drive beside the sidebar, and as a card: `make android-drive-walk FORM=unfolded` is written for it and has
  not run yet. Nothing here has met Google.

## Editing a connection

`ui/connections/ConnectionScreen.kt` is the page of one connection; `ConnectionFormScreen` is its form as well, with
`editing`. The form never shows the stored password: left empty it stays, and Guest removes it. What the form does not
ask about (an S3 prefix, the bucket's address style, a pinned certificate) is carried in `ConnectionForm.Kept`, or a
save would lose it. After a save the page tests the connection by itself, which is what clears "Needs sign-in".
The shares cannot be chosen anew while a sync or a vault keeps its place by them; the form says so, as on iOS.

A Google Drive has none of this: it signs in with its account. `ConnectionRoute` shows a Drive's account screen
instead, so whoever opens a connection by its number (the notice "needs you to sign in again", a row in Settings, a
sync's folder) need not know its kind. Removing any connection goes through `DriveSignIns.remove`, which takes a
Drive's sign-in and client ID along.

## What comes next

**Sorting (rank 4).** The core does it and keeps it for each folder, but nothing on Android asks. In `FolderModel`:
`page.view.sort` is the order in force; `core.setFolderView(location, path, FolderViewSettings(...))` keeps another,
after which `BrowseMode.CACHE_ONLY` lists again. As on iOS (`FolderModel.swift`, `setSort`): choosing the order in force
turns it round, Date and Size begin with the most, and Folders First is a switch. It belongs at the end of the folder's
"More" menu. Change the state at once and send one change after the other: two quick choices once acted on the old
setting (SPEC §27, 2026-12-23).

**Two folders side by side.** `Shell` has the second stack (`beside`, `openSecond`, `closeSecond`), `WindowPlan` says
from which width (720 dp), `Bar.kt` has its close button and Back, and `Layout.kt` draws it. Nothing opens it yet, and it
has never been looked at. What is left:

- "Show Two Panes" and "Show One Pane" in the folder's menu, where the plan allows it. The second opens at the same
  folder. A tap on a location in the sidebar opens in the first.
- Dragging rows, by the rules of `DropPlan` in `apple/Ferry/Features/Browse/BrowseDrop.swift`: within a location they
  move, onto another location they copy; on the folder they are in, on themselves or inside themselves, nothing; one job
  for each location they come from. Damaged files and shares are not dragged. A folder, a pane, and a location or
  favorite folder in the sidebar take a drop. Use `ferry.transfers` as the menus do, so that a name that is taken is
  asked about in the same way.
- Copy To… and Move To… should offer the other pane's folder first.

After those, the ranks of `android-parity.md` in order, but App Lock and fingerprint for vaults (13) comes directly
after rank 9, because it protects data.

## How it was tested, 2026-12-29

The app of 0.9.0 passed `make android-walk-wide` (every step, in two parts, because the script stopped once by its own
mistake) and `make android-walk` in full, in an emulator with Android 17 on the Mac. The wide walk needs `adb`,
Python 3 and the emulator only. It deletes `/sdcard/Ferry` first and refuses anything but an emulator.

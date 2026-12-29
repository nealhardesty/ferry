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
- The sidebar's place for repositories is marked in `Sidebar.kt`: under Favorites, before Recents.

## To merge with the branch `android` (Git)

`repositories(ferry, nav, back)` and `openRepository` take a `NavController`: give them `nav.controller`. In
`Shell.route`, `AddRepositoryRoute` and `GitSettingsRoute` are tasks and `RepositoryRoute` is a place.

- A cloned repository is a folder inside another place, which the core marks as hidden, so the list left it out after
  a restart. `listed` in `PlacesState` is mended on `android`. The sidebar reads the same list and gets repositories
  with it.
- A repository's row in the sidebar and in Browse should offer **Open Repository**, not Rename and Remove. Both use
  `LocationMenu` in `ui/browse/BrowseHome.kt`. Not done yet.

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
- Two folders side by side: not written yet.

# Handoff: ios-browse

Browse, Operations, Transfers, the viewers, the editor, the player, thumbnails, search under a
folder and Recents for the iOS app. Written 2026-12-22.

## What exists

Everything is under `apple/Ferry/`.

| Where | What |
|---|---|
| `Core/BrowseCore.swift` | The Browse half of `CoreClient`: folder views, recents, favourites, the queue, thumbnails, the player, open and save, new files, imports, zips |
| `Core/LiveCore+Browse.swift` | Each call forwarded to the generated `Core`. Two seams remain; see below |
| `Core/PreviewWorld.swift`, `PreviewWorld+Queue.swift`, `PreviewSeed.swift`, `PreviewContent.swift`, `PreviewCore+Browse.swift` | A file system and a transfer queue in memory, with sample files for seven locations, faults, an offline location, a read-only one, clash questions, pause, resume and cancel |
| `Features/Browse/` | Browse home (favourites, locations, recents), the folder screen (list and icons, sort, hidden files, selection, path bar, every state of SPEC §16.4), item menus, the name sheet, the destination picker, Get Info, drag and drop, the iPad sidebar and two panes |
| `Features/Transfers/` | The Transfers sheet, a job's detail and its failures, the clash sheet with "apply to the rest", the compact indicator in Browse's toolbar |
| `Features/Viewers/` | The registry (one line per viewer), the paging viewer with slideshow, images, PDF, Quick Look, Markdown and HTML in a web view with scripts off, inside a zip |
| `Features/Editor/` | The text editor: encoding and line endings kept, syntax colouring, line numbers, find and replace, go to line, save with the changed-underneath check, read-only pages for a file over 5 MB |
| `Features/Player/` | Film and music from the loopback address: register, renew, recover on foreground, release |
| `Features/Search/` | Search under a folder: debounced, streaming, cancellable, this folder or the whole location |
| `Features/Recents/` | The Recents place |
| `Shared/Files/` | `FileNames`, `FileKind`, `FileFormat`, `FileIcon`, `KindIcon`, `ListStates` |
| `Services/` | `ThumbnailMakerService` (Quick Look thumbnails handed to the core), `ThumbnailStore` (memory cache), `DocumentInteraction` (the share sheet) |

Shared files I edited: `Core/CoreClient.swift` (`BrowseCore` in the protocol line),
`Core/PreviewCore.swift` (`world`, and `browse` answered by it), `Features/Root/RootView.swift`
(Browse mounts `BrowseRoot`; `.modifier(BrowseHost())`), `App/FerryApp.swift` (the stand-in
switch), `Resources/Info.plist` (the exported type rows are dragged as), `scripts/ios/common.sh`
and `strings.py` (`IOS_BUILD_DIR`).

## How to run it

```
make ios-build && make ios-test
make ios-test ONLY=FerryTests                       # every unit test
make ios-test ONLY=FerryTests/BrowseLiveTests       # Browse over the real core and a device folder
make ios-test ONLY=FerryUITests/BrowseFlowTests     # the seven flows, over the stand-in
```

Launch arguments (debug builds only; a person never sets them):

- `-FerryPreviewCore YES`: the app over `PreviewCore` and its sample files. The app also does
  this by itself when it is only the host of the unit tests.
- `-FerryBrowse 1:Photos`: open a folder (`<location>:<path>`). `-FerryIcons YES` with it: as
  icons; `-FerryPanes YES`: two panes. `-FerryView 1:Photos/Fog.png`: open a file;
  `-FerryEdit YES` with it: in the editor. `-FerryTransfers YES`: the Transfers sheet.
  `-FerryPlace recents`: start in another place.

Last run, 2026-12-22, in a private copy of the tree (HEAD plus Browse's files) on a simulator of
my own (iPhone 18 Pro Max, iOS 27.3): `FerryTests`, 160 tests in 23 suites, all passed (every
agent's unit tests, Browse's among them); `FerryUITests/BrowseFlowTests`, 7 of 7 passed; a build
with warnings as errors passed. The interface tests ran on the iPhone simulator only.

`IOS_BUILD_DIR=<dir>` moves derived data, so two builds of one checkout do not collide.

## For whoever works beside Browse

- **`\.vaultGate`** (`Features/Browse/VaultGate.swift`): Browse asks for a vault to be unlocked
  through it. ios-setup supplies the real sheet in `SetupBridge`; without one Browse falls back
  to a plain password sheet.
- **`\.browseSetup`** (`BrowseHomeView.swift`): `addConnection`, the closure behind Browse
  home's Add Connection row. Also supplied by `SetupBridge`.
- **`BrowseServices`** (environment, made by `BrowseHost`): `open(_:among:editing:)` shows any
  file in the viewer; `pane.show(ref)` takes Browse to a folder; `showsTransfers = true` shows
  Transfers; `unlocking` asks for a vault.
- **Reusable views:** `LoadingState`, `ErrorState`, `ListBanner` (`Shared/Files/ListStates.swift`),
  `KindIcon` and `FileIcon` (with thumbnails), `ItemMarkView`, `DestinationPicker`, `NameSheet`,
  `ShareSheet`, `TransfersIndicator`.
- **`PreviewWorld`** (`PreviewCore().world`): `fail(_:with:)`, `setOffline`, `touch(_:content:)`
  (a change behind the app's back), `pace`, `listDelay`, `settle()`. `PreviewCore.files` reads
  which vaults are locked from `PreviewSetup` before every call, so locking a vault in the setup
  stand-in locks its files here.
- **A viewer is one type and one line** in `ViewerRegistry.table`.

## What is real, and what is the stand-in only

Proven against the real core by `BrowseLiveTests` (a device folder): listing, sort, hidden files,
per-folder view settings, new folder, new file, rename, search, open in place, save, the
changed-underneath check, the conflict copy, queued copy with a clash question, compress, listing
a zip, opening one entry of it, queued delete.

Forwarded to the real core but **not run against it by me**: favourites, recents, move,
duplicate, extract, pause and resume, working copies of remote files (`open_file` /
`save_working_copy`), vault files, thumbnails, the loopback player. The player has only ever
played the stand-in's generated sound.

## The two seams left in `LiveCore+Browse.swift`

1. **Imports.** The core has no queued import of a file handed over by a picker or a drop.
   `importFile` uploads each at once with `upload`, numbering the name if it is taken. It shows no
   progress in Transfers and cannot be paused. Wanted: `queue_import(local_paths, to)`.
2. **Saving more than 1 MB with no working copy** (a device file opened in place, or a vault's
   file held in memory). `save_small` stops at 1 MB, so `saveThroughUpload` checks the file
   itself and uploads through a scratch file with complete file protection, removed at once.
   For a vault that is decrypted bytes on disk for the length of the upload. Wanted: a save from
   bytes without the limit, or `open_file` giving a device file a working copy id.

Also absent from the core, and so from the app: Markdown rendering (`render_markdown`; the app
renders a common subset itself in `MarkdownHTML.swift`), sync overlay marks on rows (the row
draws `mark` when the core sends one), thumbnails for remote files (only device files get one),
whether an item is a favourite (the menu always says "Add to Favourites").

## The iPad layout

A pane on iPad is **not** a `NavigationStack`. The split view's detail column adopts a stack as
its own: once it had pushed a folder, a second pane asked for from that folder never appeared,
and two stacks side by side poured both their toolbars into one bar. So the column's bar is
hidden, a pane shows the newest of `BrowsePane.path`, and `FolderScreen` and `ArchiveScreen` draw
a bar of their own when `\.paneChrome.inline` is set (back, title, search, the folder menu,
close). The price: no edge swipe to go back on iPad, and search there is a plain field without
the scope picker. iPhone keeps the ordinary stack.

## What is not done

- **The editor is not Runestone** (SPEC §22.2 names it). It is a `UITextView` with
  pattern-based colouring. No tree-sitter, no code folding, no bracket matching. `EditorModel`
  and the screens do not depend on which it is.
- No draft kept on disk while editing: unsaved text lives in memory, and a crash loses it.
- Lines always wrap; there is no switch.
- An animated GIF and an SVG go to Quick Look.
- Views are List and Icons. No columns, no gallery.
- Background audio is declared for Read Aloud only (SPEC §22.10). Music stops when the app leaves the
  foreground, because `PlaybackSession` pauses it; whether it should go on is not decided.
- No ⌘R to sync (Syncs is not mine).
- Drag out to another app gives the first file only.
- The iPad layout and drag and drop between panes were looked at in the simulator, not used
  with a pointer or a hardware keyboard.
- Nothing was run on a device.

## What surprised me

- **Generated records are immutable.** UniFFI's Swift records are `let` throughout. A stand-in
  that wants to change one keeps its own mutable draft and freezes it (`PreviewWorld.Draft`).
- **An identifier on a container replaces its children's.** `.accessibilityIdentifier` on the
  folder screen's root landed on the list, the path bar and every hidden shortcut button, and the
  list's own identifier was gone. Put identifiers on leaves.
- **Menu and dialog buttons carry no identifiers** to XCUITest. The interface tests find them by
  what they say.
- **Hidden keyboard-shortcut buttons are real buttons** to VoiceOver and to tests. A test asking
  for "Delete" found the shortcut, not the swipe action. They are now hidden from accessibility.
- **A `TextField`'s `selection` binding is ignored until the field is editing.** Setting it in
  `onAppear` did nothing; it is set a moment after focus lands.
- **Two test runs on one simulator kill each other** ("crashed with signal kill before
  establishing connection"). Each agent needs a simulator of its own: `xcrun simctl create`.
- **The unit tests' host app and a test's own `LiveCore` share one database.** With more work
  at launch the test's core met "database is locked". The host now runs over the stand-in.
- **A fresh simulator's keyboard swallows the first keys typed** while it shows its swipe-typing
  introduction; a rename test typed "Cha.txt". `defaults write com.apple.keyboard.preferences
  DidShowContinuousPathIntroduction -bool true` inside the simulator stops it.
- **`print` from the app shows only with `simctl launch --console-pty`**; with `--console` it
  sits in a buffer.
- **zsh does not split `$FILES`.** `swift-format … $FILES` from a zsh prompt formats nothing and
  says nothing. Use `make ios-fmt`, or bash.

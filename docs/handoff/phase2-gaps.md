# Handoff: phase 2 gaps (iOS)

2026-12-23. Everything here is in `apple/`, `scripts/ios/release-check.sh` and two documents
(ARCHITECTURE §14, SPEC §27). The core was not touched.

## 1. Every phase 2 line, against the code

"Tested" means a test in `apple/FerryTests` or `apple/FerryUITests` that fails if the thing
breaks. "Stand-in" means the test runs over `PreviewCore`; "real core" means `LiveCore` on the
simulator.

| Roadmap line | State | Where it is proved, and what is not |
|---|---|---|
| Xcode project, `make xcframework`, `ios-*`, TestFlight pipeline | Built and tested | Already ticked. `make ios-release-check` now also refuses a background mode with no task behind it, a missing iCloud container key, and missing licence notices |
| Browse: Favourites, Locations, recent folders; folder screen with path bar | Built and tested | `BrowseFolderTests`, `BrowseFlowTests` (stand-in), `BrowseLiveTests` (real core, device folder) |
| Views: list and icons; view and sort remembered per folder | Built and tested | `BrowseFolderTests.viewSettings`; `BrowseLiveTests` proves it survives in the real database |
| Hidden files: one switch per location, on by default | Built and tested | `BrowseFolderTests.hiddenFiles`. New: Ferry's own files are never part of it (`OwnFilesTests`) |
| Add Connection, with Bonjour servers offered first | Built and tested, **permission prompt not seen** | Was partly: found servers were only inside the SMB form. Now the top section of Add Location. `ServerFinderTests` (stubbed browser), `GapFlowTests.testAServerFoundOnTheNetworkFillsInTheForm` (stand-in). The real `NWBrowser` and the Local Network prompt need a device and a network with an SMB server |
| Viewers through the registry: Quick Look, rendered Markdown, sandboxed HTML, highlighted source | Built and tested | Was partly: the HTML viewer had a CSP and scripts off but no content rules. Now `WebSandbox`; `WebSandboxTests` proves with a loopback listener that a page reaches nothing, scripts on. GIF and SVG viewers added |
| The editor (Runestone): text, Markdown, HTML and code | Built and tested, **VoiceOver editing is thin** | Was a `UITextView` with pattern colouring. Now Runestone 0.5.2. `EditorLanguageTests`, `EditorDraftTests`, `EditorModelTests`, four interface tests type in it. See §4 |
| `ferry-ops`, the loopback player | Built and tested | Already ticked; not re-audited |
| Favourites and recents; settings; theme, accent, default view | Built and tested | `SetupModelTests`, `SetupFlowTests.testASettingSurvivesARelaunch` (real core) |
| **iCloud Drive** as a Swift backend | **Partly** | See §3. Ferry's own folder: built, tested over a pretend container with the real core. The picked rest: works as any picked folder does. Placeholders, Download Now, Remove Download: built and tested against the stand-in drive only. **Nothing has met a real iCloud account.** The sync engine does not know about iCloud |
| Syncs screen, New Sync, detail, preview, run detail | Built and tested | Already ticked |
| Keep on This Device, Keep in Sync, Don't Sync This with placeholders that open the source | Built; **placeholder rows tested over the stand-in only** | The three entries were there. New: a placeholder row opens its source where it is kept, is dimmed, says so to VoiceOver, and offers Sync This Again. `PlaceholderTests`. Whether the real core ever returns a row with `source` set after Don't Sync This was not exercised here |
| Triggers: manual and on open | Built and tested | Already ticked |
| Target picker's three choices with the two labels | Built and tested | `SyncsModelTests`, `SyncsFlowTests`. Ferry's iCloud folder is now the one target labelled "Syncs in the background", which is a promise phase 3 has to keep: nothing runs in the background today, and the Syncs screen says so |
| Local thumbnails from the system service | Built and tested | `ThumbnailTests` |
| Drive's own thumbnails | **Missing** | The core never asks Drive for `thumbnailLink` and exposes no thumbnail call. Seam in §5 |
| Welcome; handbook's first pages; string catalogue | Built and tested | 13 handbook pages; `make ios-strings-check`. Welcome now offers iCloud when an account is signed in |
| List states (SPEC §16.4) and wording (SPEC §22.4) | Built and tested | `BrowseFolderTests`, the accessibility audit tests |

## 2. What was built

- **Editor** (`Features/Editor/`): `CodeTextView.swift` wraps Runestone; `EditorLanguages.swift`
  maps extensions to sixteen grammars and grammar names to colours; `EditorDrafts.swift` keeps
  unsaved text. Line numbers, soft wrap with a switch (`editor.wrap`), the matching bracket,
  the system find bar with replace, go to line, a scrolling key row (tab, outdent, indent, undo,
  redo, brackets), undo. **Saving is untouched**: `EditorModel.save` still goes through
  `save_small`/`begin_save` with the changed-underneath check.
- **Drafts**: typing is written 1.2 s after it stops, and at once when the app leaves the
  screen, to `Application Support/Drafts/<sha256>.json` (complete protection, not backed up,
  the name says nothing). At launch, unlocked, Ferry says "Unsaved changes to …" (Open, Discard,
  Later); the editor then offers Restore and puts nothing back unasked. Removed on save, revert
  and discard. **A vault's file never has a draft on disk**: `EditorDrafts.mayKeepOnDisk` is
  false for a vault, anything with a vault in its parents, and any location it cannot find; such
  drafts live in `MemoryDrafts`, which is emptied when any vault locks.
  `EditorDraftTests.vaultEditWritesNothing` edits a vault file and reads every byte of the
  drafts folder for the typed text.
- **HTML sandbox** (`Features/Viewers/WebViewers.swift`): a non-persistent web view, scripts
  off, a compiled content rule list that always blocks `file:` and blocks `http(s)`, `ws(s)`,
  `ftp` unless the user turns on "Load pictures and styles from the internet". The page is not
  loaded until the rules are in force; if they cannot be compiled, scripts are forced off.
- **GIF and SVG viewers** (`GraphicViewers.swift`): frames decoded one at a time, a pause
  button, paused under Reduce Motion; an SVG drawn as an image inside the sandbox, source one
  tap away.
- **iCloud** (`Services/ICloud/`): §3.
- **Browse**: placeholders open their source (`BrowseServices.openSource`, `FolderRef.viaPlaceholder`);
  Ferry's own files hidden by the core's mark, `BrowseItem.isFerryInternal` (`Shared/Files/OwnFiles.swift`; no names on the app's side any more); several rows dragged out give every
  file (`draggedRows(of:)`); paste (`Clipboard.swift`); free space in the folder's footer;
  Command R (run this folder's syncs), Command V, Command Shift T, Space; haptics when a
  transfer, a sync run or a save ends; the place and folder the app was left in
  (`App/Restoration.swift`, never a vault's folder); quick actions on the icon
  (`App/QuickActions.swift`).
- **Add Location**: `Features/Connections/ServerFinder.swift`.
- **Info.plist**: `UIBackgroundModes` and `BGTaskSchedulerPermittedIdentifiers` removed, with a
  comment naming the identifiers for phase 3. `UIApplicationShortcutItems` added.
- **About › Acknowledgements**: `Resources/Acknowledgements.txt`.

## 3. iCloud Drive: what it is and is not

The core has no seam for a store written in Swift (`PlatformStore` is a proof with one method;
`LocationKind::ICloud` answers "not built"). So iCloud is **a device folder by its real path**:

- `SetupSession.addICloudFolder()` adds `…/Mobile Documents/iCloud~com~roadwaffle~ferry/Documents`
  as a `device` location with no bookmark, and `reopenICloud()` re-points it at launch if the
  container has moved. Offered in Welcome and Add Location only when
  `FileManager.ubiquityIdentityToken` is set.
- A picked folder in iCloud Drive is the picked folder it always was (security-scoped bookmark).
- `FolderModel` notices that a device location's path is under `Mobile Documents`, and then:
  shows each file's state (in iCloud, downloading, uploading, upload failed); gives a
  `.Name.icloud` stand-in the name and true size of its file; offers Download Now and Remove
  Download; opening a file that is not here downloads it first. A file still uploading is never
  evicted.
- `-FerryICloud pretend|absent` (debug builds) swaps in `PreviewICloudDrive`, which evicts and
  downloads files in a folder of the app's own, so the screens can be walked on a simulator.

Not done, each a hole and not a detail:

1. **No file coordination.** The core reads and writes these files with plain file calls. SPEC
   §8.2 says "through the system's file coordinator".
2. **The sync engine does not know.** A sync with an iCloud folder as a side will see a file
   that is not downloaded as whatever the file system shows: on a system that uses `.icloud`
   stand-ins, a small hidden file with another name, which it would copy as such. On current
   systems (dataless files) reading it downloads it, silently and for every file. Neither was
   tried. **Do not point a sync at an iCloud folder until the core seam exists.**
3. **No change notices** from iCloud (`NSMetadataQuery`); the folder polls states every 2 s
   while something is moving, and otherwise refreshes like any device folder.
4. **No iCloud conflict versions** (`NSFileVersion`).
5. With hidden files switched off, a `.icloud` stand-in is hidden by the core and so not listed.

## 4. Runestone: what adopting it cost

It built first time under Xcode 27.3 with Swift 6 and warnings as errors; nothing blocked it.

- **Size**: the release executable is 46,155 KB (`make ios-release-check`, 2026-12-23, unsigned,
  device slice), the editor's sixteen grammars included. Not measured without them. SQL (25 MB of generated
  source) and Ruby (14 MB) are deliberately not linked.
- **Accessibility**: Runestone has none. The text is one element, `editor.text`, whose value is
  the first 20,000 characters. VoiceOver can read it and type into it; it cannot move through it
  line by line. This is worse than the `UITextView` it replaced.
- **Tests**: XCUITest will not `typeText` into it ("no keyboard focus"); tests type through the
  app (`FlowTestCase.typeInEditor`).
- **Notices**: MIT asks for them; they ship. The Rust crates' notices do not ship at all, which
  is older than this work and wants its own make target.

## 5. Core seams this work needs

| Seam | Why |
|---|---|
| The full `PlatformStore` of ARCHITECTURE §6.1 and §7.2: list, stat, read, write, move, delete, with true sizes for files not downloaded, a "download" and an "evict", and change notices | iCloud as a real backend: coordination, the engine's view of placeholders, conflict versions |
| `*.icloud` in the engine's built-in ignore list until then, or a refusal to use an iCloud path as a sync side | So a sync cannot copy stand-ins or pull a whole library down |
| A thumbnail call for stores that have their own (`thumbnailLink` on Drive) | Drive's own thumbnails |
| Search hits marked `isFerryInternal`, and `hiddenCount` not counting such rows | A folder's rows are marked by the core now and the app hides them by that mark alone. Search hits are not marked (`ops.rs` sets `false`), so with hidden files included a search can still find `.ferry-id`; and the app corrects the hidden count with a second cached listing, right for the first 200 rows of a folder |
| A row's `source` set for what Don't Sync This left out, proven by a core test | The app side is done and tested only against the stand-in |

## 6. How to run

```
make ios-build                 # simulator
make ios-test ONLY=FerryTests  # unit tests
make ios-test ONLY=FerryUITests/GapFlowTests
make ios-release-check         # then make ios-build again: it leaves the device slice only
make ios-run                   # add: -FerryICloud pretend, to walk iCloud without an account
```

When the core is mid-edit by someone else: `scripts/ios/project.sh && scripts/ios/app.sh build`
builds the Swift side against the core as last built.

## 7. Surprises

In SPEC §27, dated 2026-12-23: the cargo lock, the device-only slice after a release check,
identifiers handed down by containers, Runestone and XCUITest, modifiers on a `Group`, the
iOS 27 multi-row drag, proving a content rule list with a listener, literals in release
binaries, and the shared simulator container.

## 8. Asked of the supervisor

- ROADMAP §3 rows for the two `⚠ V-nn` marks in SPEC §27 (VoiceOver in the editor; several rows
  dropped on another app on a device), and for iCloud on a real account.
- SPEC §19.2 "Declared so far" still lists "the background modes and task identifiers";
  ARCHITECTURE §12's capabilities row says Background Modes. The capability may stay on the app
  ID; Info.plist no longer declares a mode. Those sections were not mine to edit.
- A signed archive must be proved again: the Info.plist changed (background modes out, quick
  actions in) and two packages were added. Only the unsigned release build was checked here.

## 9. The core fix, adopted (docs/handoff/core-fix.md)

- The `Turns` gate in `LiveCore.browse` is gone; a vault's listings go straight to the core.
- `StaleFolders` is gone. A folder screen lists again, `cacheThenRefresh`, on `folderChanged`
  for exactly its (location, folder), and on `missed`. It no longer lists again on every
  `syncRunFinished`.
- Rows are hidden by `isFerryInternal`, whatever the hidden-files switch says. `.ferryignore`
  is never marked. The stand-in core marks `.ferry-id` and `.ferry-trash`.
- `files.ferry-own` and `location.hidden` have words (`FerryError+Words.swift`).
- Found on the way: `setSort` twice in a row could act on the old setting when a refresh was
  under way (the new `folderChanged` from the at-once file calls made it happen every time in
  `BrowseLiveTests`). A changed setting is now read back at once.
- `make ios-test TIMES=<n>` runs each chosen test n times.

## 10. The engine fix, adopted (docs/handoff/engine-fix.md)

- A damaged file (`BrowseItem.isDamaged`: a vault file cut short, SPEC §10.4) is drawn with a
  warning glyph and "Damaged" where its size would be, in the list and the grid, and is read
  out as damaged. Tapping it shows Get Info, which says what it is. Its menu offers Get Info,
  Rename and Delete only; the Move swipe is not offered; it is left out of a drag.
  `VaultLiveTests` "A vault file cut short is a damaged row" proves it against the real core
  by cutting an encrypted file short on disk.
- Not done for damaged rows: the selection toolbar still offers Copy, Move, Share and Compress
  when a damaged row is among the selected; the core refuses and its words are shown.
- `scripts/bindings/apple.sh` now reads its library and generator from `CARGO_TARGET_DIR` when
  that is set, and from `core/target` otherwise. Before, it built where the variable said and
  read `core/target`, so the bindings could come from an older library.

## 11. The simulator and the external disk (2026-12-23, afternoon)

From some time after midday a process inside the simulator could not open files on the
external disk: `open()` never returned. `xcodebuild test` then ends with "The test runner hung
before establishing connection", because the app waits in dyld on
`apple/build/DerivedData/Build/Products/Debug-iphonesimulator/PackageFrameworks/…`. No cause was
found (SPEC §27 has what was seen). The tests in this handoff after that point were run with
that one folder moved to the internal disk and a symbolic link left in its place:

```
B=apple/build/DerivedData/Build/Products/Debug-iphonesimulator
cp -Rp $B/PackageFrameworks/. <a folder on the internal disk>/ && mv $B/PackageFrameworks $B/PackageFrameworks.ext
ln -s <that folder> $B/PackageFrameworks
```

The link is in a generated, ignored folder and is not part of the repository. `make clean`
removes it. If the tests hang at their start on this Mac, this is the first thing to look at;
a restart of the Mac probably clears it and was not tried.

## 12. The final runs (2026-12-23, evening; the last ended 00:15 on the 24th)

| What | Tree | Result |
|---|---|---|
| `make ios-release-check` | `46b3fa4` + the test helpers | Fit to archive. Executable 46,155 KB. Unsigned, device slice |
| `make lint ios-lint ios-build ios-test`, first | `46b3fa4` | lint, ios-lint, ios-build passed. Tests: 287 passed, 2 failed, 1 skipped. Both failures were test helpers (a menu not scrolled; a switch not flipped once in a long run) |
| the same, second | + first helper fix | 287 passed, 2 failed, 1 skipped: the helper fix itself scrolled visible items away |
| the same, third | `ae8f143` | lint, ios-lint, ios-build passed. The tests hung on a key of the simulator's keyboard (SPEC §27) and were stopped by hand |
| `make ios-test` | `d39ec8f` (v0.2.0) + the time limit in `app.sh` | **289 passed, 0 failed, 1 skipped** (249 unit, 41 interface; iPhone 18 Pro, iOS 27.3). The skip is the test that needs a server with a certificate of its own |

| `make lint ios-lint ios-build ios-test`, fourth | `5d8c8f8` | lint, ios-lint, ios-build passed. 288 passed, 1 failed, 1 skipped: a test asked for a menu's Delete before the menu was up and was given the swipe action's |
| **the same, fifth: the gate as written, in one command** | `cd91466` | **All four passed. 289 passed, 0 failed, 1 skipped** (249 unit, 41 interface; iPhone 18 Pro, iOS 27.3; ended 04:30 on the 24th) |

Every run after 16:00 on the 23rd had the `PackageFrameworks` link of §11 in place.
`make ios-release-check` was last run before the skipping-vault words and the test helpers of
the fourth and fifth runs; nothing since touched what it checks, but it was not run again.

## 13. The engine rules, adopted (docs/handoff/engine-rules.md)

- A sync waiting with `locked.skipping_unreadable:hub|target` says "Waiting for a vault to be
  unlocked normally", with its own symbol and its own advice (`SyncWaiting.isSkipping`), and the
  sync's screen offers "Unlock “name” Normally", which opens the ordinary unlock sheet.
- A vault's row and screen say "Unlocked, skipping unreadable entries"
  (`VaultStatus.stateWords`); the vault's screen explains that syncs wait and offers
  "Unlock Normally…".
- Tested by words only (`SyncsModelTests`). **No test drives a skipping vault**: the app itself
  never unlocks that way (`LiveCore` always passes `skipUnreadable: false`), so the state can
  only come from outside it, and neither button has been tapped against a real skipping vault.

# UI audit: "the UI must not get in the way"

Written by `ui-audit`, 2026-12-27, branch `simpler-setup`. Read-only: no code was changed, nothing
was built, run or tested. Every finding below was read in the code named beside it; none was seen on
a screen. Where a finding rests on a chain of code that was read but not run, it says so.

**How it was done.** Four readers each read one area of `apple/Ferry/Features/**` and
`apple/Ferry/Shared/**` in full (Browse, viewers, editor, transfers, share; Syncs, conflicts, trash,
root; connections, locations, vaults, welcome; Settings, app lock, diagnostics, handbook,
notifications, intents, and the error path into `core/crates/ferry-ffi`). A fifth swept the
vocabulary for group J. The findings that rank highest were then read again by the author of this
file. Files not read in full are named at the end.

**Line numbers** are from the working tree while `ios-simpler` was editing `apple/`. Treat them as
±10 in `FolderScreen.swift`, `LocationDetailView.swift`, `RemovalPlan.swift` and anything else that
agent has open. `A/` means `apple/Ferry/`; `C/` means `core/crates/`.

**The rule, by number** (cited as "Breaks: 2, 7"):

1. Every action lives where the person already is: the row, its context menu, a swipe, the "…" menu,
   the toolbar. Not buried in Settings or below a scroll.
2. An action that is offered is never then refused. It does the thing, handling dependents and
   consequences in one clear confirmation, or it is shown unavailable with the reason beside it.
3. Few taps and screens, good defaults, nothing asked that could be decided or changed later.
4. Confirmation and review only for what is dangerous or cannot be undone.
5. Words are the person's, not the implementation's.
6. Nothing covers what the person is looking at; status is quiet and where they look.
7. An error says what happened and offers the next step as a button. It is never a dead end.
8. Empty states and first runs lead somewhere useful in one tap.

**What `ios-simpler` is already doing** is left out, except where a part of it is missing from the
tree as read. Those are marked **(simpler: gap)**. Its removal work has landed as
`A/Shared/Setup/RemovalPlan.swift` (one question, dependents first) on Browse's location rows, the
folder "…" menu, and the three detail screens. Its sync-row removal had not landed when this was
read.

**Size**: S is under a day, M is a few days, L is a week or more. "Core" says whether Rust changes.

---

## A. Offered, then refused; errors that are dead ends

### A1. Removing a location or connection is still refused when one of its syncs is under an hour old, after the sync has already been removed **(simpler: gap)**

- **Where:** `A/Shared/Setup/RemovalPlan.swift:61-90` (plan), `:171-194` (`carryOut`), `:274-296`
  (`remove`). Core: `C/ferry-ffi/src/locations.rs:308-313` (`remove_location` starts with
  `refuse_hidden_location`), `:346` (`UNUSED_FOLDER_GRACE_MS = 60 * 60 * 1000`), `:448-472`
  (`sweep_sync_folders`), `C/ferry-ffi/src/syncs.rs:875` (`remove_sync` sweeps with `all = false`),
  `C/ferry-ffi/src/folders.rs:346-356`.
- **Today:** make a sync onto a folder inside a location, then within the hour remove that location
  or its connection. The question says "Remove Location and 1 Sync". `carryOut` removes the sync;
  the core's sweep skips the sync's hidden folder because it is younger than an hour; `carryOut`
  then calls `removeLocation` on that hidden folder with `try`, and the core refuses with
  `location.hidden`. The alert: "That folder belongs to a sync or a vault." / "Remove the sync or
  the vault that uses it, and it goes with it." / `location.hidden` / **OK**. The sync is gone, the
  location is still there, and nothing says so. This is the owner's own sequence (add, try, remove
  at once). Read in code, not run.
- **Breaks:** 2, 7.
- **Fix:** `carryOut` never calls `removeLocation` on a hidden child: removing the parent already
  takes its unused sync folders with it (`locations.rs:330`, "by the database's own rule"). The
  vault branch already uses `try?` (`:182`); the location and connection branch does not (`:188`).
- **Size:** S. Core: none needed. A single `remove_*_cascade` call in the core, done in one
  database transaction, is the durable fix (M, core) and also settles A2's half-done state.

### A2. A removal that fails half way says nothing of what already went, and shows nothing while it works **(simpler: gap)**

- **Where:** `A/Shared/Setup/RemovalPlan.swift:171-194`, `:274-296`.
- **Today:** after the one confirmation, a running sync is cancelled and waited for, then N core
  calls run one after another with no progress and no disabled state on the row. If call N fails,
  calls 1 to N−1 are done. Any remaining `location.in-use`, `connection.in-use` or `vault.in-use`
  (kind Conflict; `C/ferry-ffi/src/locations.rs:326`, `connections.rs:772`, `vaults.rs:711`)
  reads: "The file changed while Ferry was working on it." / "Try again." / `location.in-use` /
  **OK**.
- **Breaks:** 2, 5, 6, 7.
- **Fix:** the row shows "Removing…". On failure the alert says "Removed 2 syncs. “NAS” is still
  here: something started using it just now." with **Try Again**, which rebuilds the plan and asks
  again.
- **Size:** S in the app; M with the core cascade of A1.

### A3. Every failed action ends in an alert with one button, "OK", and prints the internal code

- **Where:** `A/Shared/Setup/ProblemView.swift:69-83` (`problemAlert`: `Button("OK", role: .cancel)`
  and `Text(verbatim: code)`), used at 23 sites, among them `A/Features/Syncs/SyncsHost.swift:117`,
  `SyncDetailView.swift:32`, `NewSyncView.swift:68,828`, `PlanPreviewView.swift:196`,
  `A/Features/Conflicts/ConflictsView.swift:45`, `A/Features/SyncTrash/SyncTrashView.swift:207`,
  `A/Features/Connections/AddConnectionView.swift:175`, `ConnectionDetailView.swift:33`,
  `A/Features/Locations/SetupSheets.swift:34`, `A/Features/Vaults/VaultsView.swift:97`,
  `A/Features/Welcome/WelcomeView.swift:54`. Hand-made copies of the same alert:
  `A/Features/Browse/FolderScreen.swift:369-381`, `A/Features/Transfers/TransfersView.swift:56-65`.
- **Today:** the title is the headline, or "Could not rename “x”", "Could not delete", "Could not
  move", "Could not add the files", "Could not change Favourites", or "That did not work". The body
  is advice that names a step the person must then go and find, then a line such as `vault.locked`
  or `store.unreachable`. The advice strings (`A/Core/FerryError+Words.swift:45-76`): "Sign in
  again." "Unlock it, then try again." "Refresh the folder and try again." "Try again. If it keeps
  happening, share the report from Settings, Diagnostics." "Sign in to iCloud and turn on iCloud
  Drive in the Settings app, then try again." "Allow it for Ferry in the Settings app, under
  Camera…" (`A/Features/Connections/DriveSetupView.swift:388-396`). None has a button. SPEC §16.4
  and §22.4 put the code under Details.
- **Breaks:** 7, 5.
- **Fix:** `Problem` gains an optional action, chosen from the error's kind and code and shown as
  the alert's second button: **Unlock** (locked: presents the unlock sheet, then repeats what was
  asked), **Sign In** (auth: the connection's sign-in), **Try Again** (retryable or unreachable),
  **Open Settings** (permission, camera, iCloud), **Share Report** (internal). The code moves to the
  existing `ErrorDetails` disclosure. The two hand-made alerts use the same helper.
- **Size:** M. Core: none.

### A4. A refusal without its own sentence is shown in the words of its kind, which are wrong for most of them

- **Where:** `A/Core/FerryError+Words.swift:17-42` (headline), `:45-76` (advice). Seven codes have
  their own words; every other Conflict says "The file changed while Ferry was working on it." /
  "Try again.", every other Unsupported says "This location cannot do that." / "Choose a different
  location for this."
- **Today**, some of what a person can meet:
  - A name taken on the server after the list was read (`files.exists`,
    `store.conflict.already_exists`): "Could not rename “x”" / "The file changed while Ferry was
    working on it. Try again."
  - Running a sync that is switched off (`sync.sync_disabled`): "This location cannot do that." /
    "Choose a different location for this."
  - Adding a place the sync already has (`sync.overlap`, from `SyncDetailView.swift:136`): "The file
    changed while Ferry was working on it."
  - A database from a newer Ferry (`db.schema.too-new`) on the could-not-start screen: "This
    location cannot do that."
  - `transfers.system.busy`: "The file changed…", though the core has better words
    (`C/ferry-ffi/src/codes.rs:331-335`).
  - Quota is one headline for two causes: "There is no room left, or the service asked Ferry to slow
    down."
- **Breaks:** 5, 7.
- **Fix:** `headline` and `advice` ask the core's `errorWords(code:)` first (already used by
  `A/Shared/Syncs/SyncWords.swift:390`), then fall back to the kind. The core's `CODES` table gains
  rows for `*.in-use`, `location.is-vault`, `db.duplicate`, `db.schema.too-new`,
  `sync.sync_disabled`, `sync.no_target`, `sync.overlap`, `files.exists`. The full list is in "Core
  refusals" at the end.
- **Size:** S in Swift, S in the core (table rows).

### A5. "Edit" is offered on files that cannot be saved; "Save" then does nothing and says nothing

- **Where:** `A/Features/Browse/ItemActions.swift:219` (Edit shown whenever `kind.isText`),
  `A/Features/Editor/EditorView.swift:318` (`model.isEditing = context.editing`),
  `A/Features/Editor/EditorModel.swift:66` (`canEdit` = loaded, not paged, not `readOnly`), `:182`
  (`guard canEdit … else { return false }`).
- **Today:** on a read-only file, or one large enough to be paged: long-press › "Edit" opens an
  editable text view with "Save". Typing enables Save; tapping it does nothing. "Done" › "Save
  changes to “x”?" › "Save" also does nothing. On a paged file "Next Page" drops what was typed.
  When a save does fail (`EditorView.swift:162-169`): "Not saved. Your changes are still here." with
  only **Try Again**, which can never work on a place that does not take writes.
- **Breaks:** 2, 7.
- **Fix:** "Edit" appears only when the place can be written and the file is not read-only or paged;
  otherwise the menu shows "Edit" unavailable with "Read-only" or "Too large to edit" under it. The
  failed-save banner and the "Save changes?" dialog gain **Save a Copy To…** (the destination
  picker).
- **Size:** S for the gating, M with Save a Copy. Core: none.

### A6. Rename from a search result, or from a row inside an expanded folder, moves the file into the folder on screen

- **Where:** `A/Features/Browse/FolderModel.swift:387-394`
  (`to: FileNames.join(self.ref.path, name)`), reached from the item menu in
  `A/Features/Search/SearchResultsView.swift:19` and `A/Features/Browse/FolderTree.swift:40`.
- **Today:** long-press a hit at `Sub/Deep/a.txt` › "Rename" › type `b.txt` › "Rename". The core is
  asked to rename `Sub/Deep/a.txt` to `<folder on screen>/b.txt`; its rename "renames or moves a
  file or folder inside one location" (`C/ferry-ffi/src/files.rs:1092`), so the file leaves its
  folder. The sheet's "That name is already taken here." is judged against the folder on screen, not
  the file's own. Read in code, not run.
- **Breaks:** 2 (it does something other than what was asked). A correctness bug.
- **Fix:** join with the item's own parent folder and check the name against that folder.
- **Size:** S. Core: none.

### A7. The folder menu's "Sync Now" is offered for a sync that is switched off, and "Stop Sync" when it cannot stop **(simpler: gap)**

- **Where:** `A/Shared/Syncs/QuickSync.swift:92-111` (`offer` never reads `enabled`),
  `A/Features/Syncs/QuickSyncViews.swift:101-118`, core `C/ferry-ffi/src/sync_runs.rs:1372-1379`.
- **Today:** a folder of a switched-off sync shows "Sync Now" with "Off" under it. Tapping it runs
  into `sync.sync_disabled`: "This location cannot do that." / "Choose a different location for
  this." / `sync.sync_disabled` / OK. The keyboard's Command R filters on enabled
  (`A/Features/Browse/FolderScreen.swift:745`); the menu does not. The link dialog "Run “name”
  now?" (`SyncDetailView.swift:152-158`) has the same hole. "Stop Sync" calls `syncs.cancel(id)`,
  which does nothing until the app holds the run's handle; the Syncs row disables Cancel then, this
  item does not.
- **Breaks:** 2, 5.
- **Fix:** for an off sync the item reads "Turn On and Sync Now" and does both. "Stop Sync" adopts
  the running run first, or shows "Starting…" unavailable.
- **Size:** S. Core: none.

### A8. In a locked vault the folder menu shows a dead line telling you to unlock **(simpler: gap)**

- **Where:** `A/Features/Syncs/QuickSyncViews.swift:129-139`, `A/Shared/Syncs/QuickSync.swift:59-65`.
- **Today:** "Unlock “name” to Sync This", a `nosign` icon, `.disabled(true)`.
- **Breaks:** 2, 7.
- **Fix:** a live "Unlock “name”…" that presents the unlock sheet and then carries on to the sync
  offer.
- **Size:** S. Core: none.

### A9. "Add Another Place…" lets you choose a folder the sync already uses, then refuses

- **Where:** `A/Features/Syncs/SyncFolderPicker.swift:26,155-159,175-178`,
  `A/Features/Syncs/SyncDetailView.swift:136`, core `C/ferry-ffi/src/syncs.rs:885-912`.
- **Today:** `taken` only changes a vault's subtitle to "Already a side of this sync."; other taken
  places look ordinary. Choosing one calls `addSyncTarget`; the core answers `sync.overlap`; the
  alert is "The file changed while Ferry was working on it." / "Try again." / `sync.overlap`.
- **Breaks:** 2, 5, 7.
- **Fix:** taken places show "Already in this sync" and cannot be chosen; the picker runs
  `checkSyncFolders` before it closes and says "These folders overlap." inline, as New Sync does.
- **Size:** S. Core: none.

### A10. Editing a Google Drive connection opens a form whose Save can never be enabled

- **Where:** `A/Features/Connections/ConnectionDetailView.swift:101` ("Edit…" for every kind),
  `A/Features/Connections/ConnectionFormModel.swift:164-165` (`missing` for Drive is always "Google
  Drive is added by signing in."), `:195-196` (`canSave` needs `missing == nil`).
- **Today:** Edit… › "Edit Connection" with a Name field and a greyed Test. Type a new name: Save
  stays grey for good. A Drive connection cannot be renamed anywhere.
- **Breaks:** 2.
- **Fix:** when editing, Drive's `missing` is nil so the name saves; or the detail screen carries
  the name as an inline field and Drive has no "Edit…".
- **Size:** S. Core: none.

### A11. WebDAV over http://: "Save Anyway" closes the dialog and saves nothing

- **Where:** `A/Features/Connections/ConnectionFormView.swift:91-98` (the button calls
  `model.acceptPlainHTTP()` with the default `forLater: false`),
  `A/Features/Connections/ConnectionFormModel.swift:327-330,365-369`.
- **Today:** an http:// address with a user name; the test says "The server is not answering"; tap
  "Save It Anyway, for Later" › "This password would travel unencrypted" › "Save Anyway". The dialog
  closes; `save(forLater: false)` meets `guard canSave`, false after an unreachable test, and
  returns. Nothing is saved, nothing is said. A second tap on "Save It Anyway, for Later" works.
  Read in code, not run.
- **Breaks:** 2.
- **Fix:** the dialog remembers which save asked and passes `forLater` through.
- **Size:** S. Core: none.

### A12. "Export the Configuration…" is offered and always refused

**Settled on 2027-01-02:** the button is gone; Settings › Backup takes its place ([ios-backup.md](ios-backup.md)).

- **Where:** `A/Features/Diagnostics/DatabaseSection.swift:79-92,108-121`,
  `A/Core/LiveCore+Setup.swift:168-170` (`throw NotBuilt.error("configuration.export")`).
- **Today:** tap › "Exporting the configuration arrives in a later build." / "Nothing was written."
  The footer still promises "Locations, connections, syncs and settings, without any password or
  key."
- **Breaks:** 2.
- **Fix:** remove the section until the core can do it.
- **Size:** S. Core: none.

### A13. The Move and Copy picker offers places that will refuse, and its New Folder fails silently

- **Where:** `A/Features/Browse/DestinationPicker.swift:159-183`.
- **Today:** "Copy Here" / "Move Here" is enabled on a read-only place (`canWrite` is never read);
  the job then fails in Transfers. It is disabled with no reason when the folder is the source or is
  inside what is being moved (`:175`). "New Folder" › "Create" sets `model.problem` on a model no
  alert is bound to: the spinner stops, the sheet stays, nothing is said.
- **Breaks:** 2, 7.
- **Fix:** one footer line beside the button gives the reason ("Already here", "A folder cannot go
  inside itself", "“NAS” is read-only"); the picker shows its own errors; a folder just made is
  entered.
- **Size:** S. Core: none.

### A14. Read-only places: controls go grey or vanish, and the reason is at the bottom of the list

- **Where:** `A/Features/Browse/FolderScreen.swift:438,452,476` (New Folder, New File, Add…
  disabled), around `:635,658` (the selection bar's Move, Delete, Compress),
  `A/Features/Browse/FolderViews.swift:18,36` (swipes absent),
  `A/Features/Browse/ItemActions.swift:247,266,324` (menu items absent). The only reason on screen
  is "Read-only" in the list footer (`FolderViews.swift:353-358`). An empty read-only folder has no
  footer and still offers "Add Files" (`FolderViews.swift:474-480`), which fails with "Could not add
  the files". The keyboard's Command N, Shift Command N and Command Delete
  (`FolderScreen.swift:707-760`) do not read `canWrite`: they raise the name sheet or the delete
  confirmation and then an error.
- **Breaks:** 2.
- **Fix:** a "Read-only" mark in the header beside the path; menus say "This place is read-only" as
  a caption, as the selection bar already does for damaged files ("Damaged: delete or rename only");
  no "Add Files" on an empty read-only folder; the three shortcuts check first.
- **Size:** S. Core: none.

### A15. A stopped run can only be approved; there is no way to say no, and "not enough room" offers only "Approve and Run"

- **Where:** `A/Features/Syncs/PlanPreviewView.swift:101-108,161-194`,
  `A/Features/Syncs/SyncDetailView.swift:202-208`, `A/Features/Root/RootView.swift:54-56`,
  `A/Shared/Syncs/SyncWords.swift:256-259`.
- **Today:** "Nothing has been changed. If this is what you meant, approve it. If not, go back: the
  run stays stopped." One button, "Approve and Run". Going back leaves the sync "Needs approval",
  its row button "Review", the detail screen without "Run Now" or "See What a Run Would Do", and the
  Syncs badge counting it. For the guard "‹place› needs 4 GB for this run and has 1 GB free." the
  one offer is still "Approve and Run". Each guard is words only: no way to see just the files that
  would be removed, or to open the folder that is "unexpectedly empty".
- **Breaks:** 7, 2.
- **Fix:** a second button, "Don't Run", that clears the stopped run and returns the sync to
  normal. One step per guard: "Show the 214 Files", "Open ‹place›", "Leave Something Out…", and for
  no room "Run Anyway" as the secondary.
- **Size:** M. Core: probably a call to clear a pending approval (only `forget_approval` on delete
  was found, `C/ferry-ffi/src/sync_runs.rs:1206`). What an approved no-room run does was not traced.

### A16. "Delete Sync and Empty Its Trash" is offered while a side cannot be reached, then refused

- **Where:** `A/Features/Syncs/SyncDetailView.swift:170-178,308-318`, core
  `C/ferry-engine/src/engine/ops.rs:288-327`.
- **Today:** the option is hidden only for a vault opened "skipping unreadable entries". Emptying
  opens each side's store, so an offline server or a locked vault fails the whole delete: "The
  server is not answering." / "Ferry will try again when it can be reached." (it will not) or "This
  is locked." / "Unlock it, then try again." The sync is still there.
- **Breaks:** 2, 7.
- **Fix:** when a side is locked or not answering, the option is shown unavailable with the reason
  in the dialog's message, and "Delete Sync, Leave Its Trash" is the offer.
- **Size:** S. Core: none.

### A17. "Needs sign-in" has no Sign In button in Browse, on a sync, or on a vault's unlock sheet

- **Where:** `A/Shared/Files/ListStates.swift:27-52` (`ErrorState` takes one optional retry),
  `A/Features/Browse/FolderScreen.swift:174,279-285`; `A/Features/Syncs/SyncDetailView.swift:247-258`
  (no "sign in" string anywhere under `Features/Syncs` or `Shared/Syncs`);
  `A/Features/Vaults/VaultWords.swift:59-64` shown in `UnlockVaultView.swift:86-91`.
- **Today:** on an expired sign-in a folder shows "Could not open “Photos”" / "The sign-in was not
  accepted." / "Sign in again." / **Try Again**. With cached rows: "The sign-in was not accepted.
  Showing what was here last time." / **Try Again**. A missing folder: "That file or folder is no
  longer there. Refresh the folder and try again." with a pointless Try Again. A sync that failed on
  sign-in shows words, the code and "Run Now". Unlocking a vault whose storage needs sign-in: "The
  place this vault is stored needs you to sign in again." / "Its files are on NAS. Open that
  connection and sign in." The connection's screen is Settings › Locations › Connections › NAS.
  SPEC §16.4 promises "the connection's name and a Sign In button".
- **Breaks:** 7.
- **Fix:** `ErrorState` and the list banner take an action by kind: **Sign In** (opens that
  connection's sign-in), **Unlock**, **Connection Settings** for not answering, **Go Up** or
  **Remove from Favourites** for not found. The sync's status section and the unlock sheet get the
  same **Sign In to NAS…**.
- **Size:** M. Core: none.

### A18. Things that fail and say nothing at all

- A favourite file that cannot be opened: the tap does nothing
  (`A/Features/Browse/BrowseHomeView.swift:263-265`, `guard let … try? … else { return }`).
  `BrowseHomeModel.failure` is set (`:48`) and no view reads it.
- A drop onto a sidebar location or favourite: every error swallowed
  (`BrowseHomeView.swift:292-312`); a drop on a locked vault or a read-only place looks accepted.
- A drop from another app onto a folder row: `A/Features/Browse/ItemActions.swift:121`, `try?`.
- "Lock" in a location's menu: `BrowseHomeView.swift:172`, `try?`.
- Photos that fail to load during "Add from Photos…" are dropped; a failed file-picker result is
  ignored (`FolderScreen.swift:127`).
- "Extract All" in a zip: `A/Features/Viewers/ArchiveScreen.swift:149-155` uses `try?`, opens
  Transfers whether or not anything was queued, and `extracting` is never reset, so the button
  stays grey until the screen is left. It is also offered on read-only places.
- "Open" on a conflict's version: `A/Features/Conflicts/ConflictsView.swift:232-244` lists the
  parent with `try?` and returns silently if the file is not found.
- "Open" on the unsaved-text alert: failure swallowed (`A/Features/Browse/BrowseServices.swift:319-322`).
- Paste with nothing usable on the clipboard: nothing (`A/Features/Browse/FolderModel.swift:480-484`).
- "Go to Line" with a number out of range: nothing (`A/Features/Editor/EditorView.swift:102-108`).
- "Create" with an empty name in the sync folder picker: nothing
  (`A/Features/Syncs/SyncFolderPicker.swift:338-350`).
- "Unlock with Face ID from now on" at unlock: `try?` on the update
  (`A/Features/Vaults/UnlockVaultModel.swift:73-81`).
- Clearing the log: `try?` (`A/Features/Diagnostics/LogSection.swift:71`). Recents "Clear": failure
  swallowed (`A/Features/Recents/RecentsView.swift:42`).
- A second conflict tapped while one is being settled: dropped by `guard resolving == nil`
  (`A/Features/Conflicts/ConflictsModel.swift:57-58`) while its buttons stay live.
- **Breaks:** 7, 2.
- **Fix:** one quiet notice line (the bottom strip already exists) that every one of these reports
  through, with the next step where there is one; favourites reuse Recents' "no longer there ›
  Remove"; the conflict list disables every card while one resolves.
- **Size:** M in total, each S. Core: none.

### A19. Disabled with no reason beside it

| Control | Site | Disabled when | What is shown |
|---|---|---|---|
| "Start Syncing" | `A/Features/Syncs/NewSyncView.swift:412-416` | a folder is missing, or the name was cleared under More Options | the reason only as an accessibility hint; the summary still shows "New sync" as if named (`:355`) |
| "Save" in Edit Sync | `NewSyncView.swift:824` | empty name | nothing |
| "A New Folder in Ferry" | `NewSyncView.swift:272` | first folder not chosen | nothing |
| "Only on Wi-Fi" | `NewSyncView.swift:667-668` | networks are named | nothing |
| "Cancel" / "Stop" on a run | `A/Features/Syncs/SyncsView.swift:180`, `SyncRow.swift:269`, `A/Features/Root/SidebarPlaces.swift:196`, `SyncStatusStrip.swift:229` | the app has no handle yet | nothing; three other screens drop the button instead (I7) |
| "Keep the One in ‹place›" | `A/Features/Conflicts/ConflictsView.swift:205` | that side has no file | only the tile says "No file here" |
| "Add" on a new connection | `A/Features/Connections/ConnectionFormView.swift:74-78` | not yet tested | the reason is at the bottom of the form (`:325-334`): "A connection is added once its test passes." |
| "Create Vault" | `A/Features/Vaults/CreateVaultView.swift:142-165` | the acknowledgement switch is off | "Read the notice and switch on the acknowledgement." (C6) |
| "Share…" in the selection bar | `A/Features/Browse/FolderScreen.swift:676` | a folder is selected | nothing; folders have no Share at all |
| "Lock All Vaults Now" | `A/Features/Settings/SettingsScreens.swift:238` | no vault is unlocked | nothing |
| Name field of a vault's inside location | `A/Features/Locations/LocationDetailView.swift` ≈70 | always | nothing |

- **Breaks:** 2.
- **Fix:** one caption line under each ("Choose both folders first", "Give it a name", "Starting…",
  "Nothing is unlocked", "Folders cannot be shared: compress first", "Named on the vault's
  screen").
- **Size:** S. Core: none.

### A20. "Select" on a search result or a row inside an expanded folder enters a mode where nothing can be selected

- **Where:** `A/Features/Browse/ItemActions.swift:318-323`.
- **Today:** it sets `isSelecting` and `selection = [item.path]`, but the selected items are
  filtered from the top folder's rows, so the bar reads "Select Items" with every button disabled.
  Search results have no selection at all; nested rows have `selectionDisabled`
  (`A/Features/Browse/FolderTree.swift:44`).
- **Breaks:** 2.
- **Fix:** hide "Select" there, or make selection work in results and nested rows.
- **Size:** S to hide. Core: none.

### A21. Recents calls every failure "That is no longer there"

- **Where:** `A/Features/Recents/RecentsView.swift:142-149` (`catch { missing = place }`), `:52-60`.
- **Today:** with the server off, tap a recent file › "That is no longer there" › "Remove from
  Recents" / "Cancel". The file is there; the server is not.
- **Breaks:** 5, 7.
- **Fix:** read the error's kind: not answering gets "The server is not answering" and **Try
  Again**; locked gets **Unlock**; only not-found offers removal.
- **Size:** S. Core: none.

### A22. New Vault offers "The top of the location" where it will be refused; Add Existing Vault's refusals have no buttons

- **Where:** `A/Features/Vaults/CreateVaultView.swift:62-65`, `CreateVaultModel.swift:113` (the
  choice is forced only once, in `prepare()`, not when the Location changes),
  `A/Features/Vaults/VaultWords.swift:39-43,115-121`, `AddVaultView.swift:20-38`.
- **Today:** choose a location with a vault already at its top, fill everything in, "Create Vault" ›
  "There is already a vault in that folder." / "Add it as an existing vault, or choose another
  folder for the new one." In Add Existing Vault: "There is no vault in that folder." / "…Check the
  folder, or create a new vault there."; with no locations, "Add the folder or server that holds the
  vault first, as a location."; and the footer "If the vault is in a folder further down, open that
  folder in Browse instead". None has a button. "That vault is already in Ferry."
  (`vault.already-added`) has no "Open It".
- **Breaks:** 2, 7, 8.
- **Fix:** "The top of the location" is unavailable with "A vault is already there" whenever one
  is; each refusal carries its button (**Add It Instead**, **New Vault Here**, **Add Location…**,
  **Browse for It…**, **Open It**).
- **Size:** S to M. Core: none.

### A23. The share sheet's "Try Again" closes the sheet

- **Where:** `A/Services/DocumentInteraction.swift:29` (`ErrorState(…) { dismiss() }`).
- **Today:** "Could not get the file ready" / headline / advice / **Try Again**, which dismisses.
- **Breaks:** 7.
- **Fix:** it retries; "Cancel" closes.
- **Size:** S. Core: none.

### A24. Issues, failed runs and waiting plans say what to do and give no button to do it

- **Where:** `A/Features/Syncs/SyncIssuesView.swift:68-85,173-209`,
  `A/Features/Syncs/RunDetailView.swift:221-247,456-507`, `PlanPreviewView.swift:200,269-278`.
- **Today:** an issue says "Run the sync again. If it comes back, leave the file out of the sync or
  move it." and offers only "Show Its Folder". A failed run says "…Run it again when the cause is
  dealt with." with no Run. Failed items under "File by file" have no action. A waiting plan: "This
  sync is waiting. There is no plan until it can look at both sides." with a button only for a
  locked vault; otherwise pull to refresh is the one retry. There is no "Retry Failed Files"
  anywhere; the retry is a whole "Run Now" two screens back.
- **Breaks:** 7, 1.
- **Fix:** **Run Again** on the failed run, the waiting run and the Issues toolbar; per row **Leave
  Out of This Sync** and **Show Its Folder**; **Try Again** in the plan's bottom bar.
- **Size:** S to M. Core: none.

### A25. When Ferry cannot start there is only "Try Again", often under the wrong words

- **Where:** `A/Features/Root/RootView.swift:177-196`.
- **Today:** "Ferry could not start" / headline / advice / Details / **Try Again**. No tab bar, so
  no Settings, no log, no report, though `DiagnosticReport.gather` is written to work with a broken
  core (`A/Features/Diagnostics/DiagnosticReport.swift:92-94`). For `db.schema.too-new`: "This
  location cannot do that." / "Choose a different location for this." For `db.unreadable`: "The
  data did not arrive intact." / "Try again. If it keeps happening, check the file at its source."
- **Breaks:** 7, 5.
- **Fix:** **Share Diagnostic Report** and **Share Log** on that screen, and sentences for the
  `db.*` codes ("This copy of Ferry is older than its data. Update Ferry.").
- **Size:** M. Core: table rows only.

### A26. Settings › Notifications: six switches work while notifications are off or never asked

- **Where:** `A/Features/Settings/NotificationSettingsView.swift:12-37`.
- **Today:** the top row says "Notifications are off for Ferry, so a late or stopped run is shown
  only on its row here." with "Open Ferry’s Settings"; the six switches under "Tell me when" stay
  live and do nothing. "its row here" is the sync form's sentence on the wrong screen. The button
  opens Ferry's page in the Settings app (`A/Features/Syncs/SyncWhenSections.swift:167`), not its
  notification page.
- **Breaks:** 2, 5.
- **Fix:** the switches are unavailable with the reason; the sentence fits the screen; the button
  uses `UIApplication.openNotificationSettingsURLString`.
- **Size:** S. Core: none.

### A27. App lock: a forgotten PIN is a dead end; the switch is offered on a device with no passcode

- **Where:** `A/Features/AppLock/LockScreenView.swift:104-132,144-186`,
  `A/Features/Settings/SettingsScreens.swift:147-178,265-281`.
- **Today:** the lock screen shows "Ferry is locked" / "Enter your Ferry PIN." and, after wrong
  tries, "Too many wrong tries. Try again in 0:59." Nothing says what to do if it is forgotten; that
  is said only before the PIN is set (`A/Features/AppLock/PinSheet.swift:131-138`). With no device
  passcode, the "App lock" switch flips and snaps back with "This device has no passcode. Set one in
  the Settings app first: the app lock needs something to ask for." and no button. (Which result the
  system gives on such a device was not run.)
- **Breaks:** 7, 2.
- **Fix:** "Forgot the PIN?" on the lock screen showing the same "There is no reset…" text and
  what to do; the switch is unavailable up front with the reason and **Open Settings**.
- **Size:** S. Core: none.

### A28. Moving a sync's folder into Files is refused while it syncs **(simpler: gap)**

- **Where:** `A/Shared/Syncs/FolderVisibility.swift:95-99,175-183,202-206`, shown through
  `A/Shared/Setup/PlaceWhereViews.swift:47`.
- **Today:** "Show in Files (Move to On My iPhone)" › confirm "Move to On My iPhone" › if a run is
  under way: "“name” is syncing this folder." / "Wait for it to finish, or stop it, then move the
  folder." / OK. `.notMovable`: "This folder cannot be moved from here." with nothing further.
- **Breaks:** 2, 7.
- **Fix:** the one confirmation says "It is syncing now: the run is stopped first and carries on
  afterwards" and does that. Where a folder cannot be moved the item is unavailable with why.
- **Size:** S to M. Core: none.

### A29. Smaller refusals

- A connection kind marked "Arrives in a later build" is still a live link into a full form whose
  Test then says "This kind of connection arrives in a later build."
  (`A/Features/Connections/AddConnectionView.swift:108-113`,
  `ConnectionReportView.swift:94`). Fix: `.disabled(!setup.isBuilt(kind))`. S. Whether any kind is
  unbuilt today was not checked.
- Editing an SMB connection can save with Share emptied: `canSave` returns true when editing
  without `needsShare` (`A/Features/Connections/ConnectionFormModel.swift:195-199`). S. Whether the
  core rejects it was not traced.
- A pinned certificate that changed: the advice "forget the pinned one and test again" names a
  button that is on another screen (`ConnectionReportView.swift:99-103`; "Forget This Certificate"
  is only in `ConnectionFormView.swift:281-292`). Fix: **Show the New Certificate…** under the
  report. S to M.
- Run detail spins for ever if its sync is gone (`A/Features/Syncs/RunDetailView.swift:94-100`
  falls through to `LoadingState()`); other screens say "This sync is no longer there". S.
- Get Info on a folder spins for ever when its size cannot be measured
  (`A/Features/Browse/InfoSheet.swift:139-142`, `try?`). Fix: "Could not be measured" and **Try
  Again**. S.
- "Put Back All N Items of This Day" blames every failure on one cause and names no file:
  "N items put back. M stayed in the trash: something is already where each was."
  (`A/Features/SyncTrash/SyncTrashView.swift:67-88`; every `catch` counts as "stayed"). Fix: keep
  each error, mark the rows that stayed with their reason and **Try Again**; for a file in the way
  offer **Put Back as a Copy**. S.
- A trashed file's place taken (`sync.trash.in-the-way`) has words and no "Put Back as a Copy". S.
- A save error in the connection form is a row at the very bottom of the form
  (`ConnectionFormView.swift:60-65`) with no scroll to it, while "Add" is in the toolbar. S. Whether
  it is on screen needs a look.
- "This build of Ferry cannot open this kind of connection yet."
  (`ConnectionDetailView.swift:56`), "Enter your Google client ID first."
  (`DriveSignInModel.swift:299`), "You are signed in, but Drive could not be added as a location." /
  "Try again from the account below." (`DriveSignInModel.swift:277-278`): words, no button.

---

## B. Actions buried, or missing from where the person is

### B1. A sync's row offers a fraction of what its screen does; Delete is at the bottom of that screen **(simpler: not landed when read)**

- **Where:** row menu `A/Features/Syncs/SyncsView.swift:168-203`; swipe `:120-131`; sidebar
  `A/Features/Root/SidebarPlaces.swift:170`; delete `A/Features/Syncs/SyncDetailView.swift:118-123`.
- **Today:** swipe: "Turn Off" / "Turn On" only. Long-press: "Cancel Run" / "Run Now", "Edit",
  "Turn Off" / "Turn On". Delete is row › scroll past status, "When it runs", "Places", five links
  and the switch › "Delete Sync…" › "Delete Sync". `EditButton` (`SyncsView.swift:26`) reorders
  only. Not in the menu at all: Rename, "See What a Run Would Do", History, Conflicts, Trash,
  "Review the Plan", Unlock, Delete.
- **Breaks:** 1, 3.
- **Fix:** `SyncRowMenu` (the sidebar row shares it) gains Rename…, Review or Preview, History,
  Trash (with its size), Unlock ‹vault› when one is locked, and a destructive Delete Sync… that
  raises the existing dialog, hoisted to `SyncsHost`. A trailing swipe "Delete" and `.onDelete` in
  edit mode do the same. Rename is an alert with one field; the title on the sync's screen is
  tappable.
- **Size:** S. Core: none.

### B2. Settings › Locations and Settings › Vaults rows have no actions; Remove is last on a connection's and a vault's screen **(simpler: gap)**

- **Where:** `A/Features/Locations/PlacesView.swift:116-149` (locations), `:59-75` (connections),
  `A/Features/Vaults/VaultsView.swift:32-54` (swipe is Lock/Unlock only);
  `A/Features/Connections/ConnectionDetailView.swift:169-182`,
  `A/Features/Vaults/VaultDetailView.swift:188-194`. `.locationActions` is applied only at
  `A/Features/Browse/BrowseHomeView.swift:166`.
- **Today:** removing a connection is Settings › Locations › scroll to "Connections" › the
  connection › scroll to the bottom › "Remove Connection…" › confirm: six taps and two scrolls.
  Test is four taps, Edit seven, and none is reachable from Browse. On a vault's screen Remove sits
  below Name, Locking, "Where it is" and every notice card. The location screen keeps it "near the
  top, never below a scroll" (`LocationDetailView.swift` ≈76) and SPEC line 1898 asks the same of
  the other two.
- **Breaks:** 1.
- **Fix:** `PlacesView` rows take `.locationActions`; a connection row gets a menu and swipe (Test,
  Edit…, Sign In Again, Remove Connection…); a vault row gets Unlock or Lock, Open, Rename…, Remove
  from Ferry…. On both detail screens Remove moves to a toolbar "…" menu. Browse's location menu
  gains "Connection Settings…" and "Test Connection".
- **Size:** S. Core: none.

### B3. The viewer can only Share and Get Info

- **Where:** `A/Features/Viewers/ViewerScreen.swift:63-78`.
- **Today:** deleting the photo on screen is Done › find the row › long-press › Delete › confirm.
  No Delete, Rename, Move, Copy, Favourite or "Show in Folder". A file opened from Recents or a
  favourite has no route to its folder.
- **Breaks:** 1.
- **Fix:** the viewer's "…" carries the row's own menu; Delete moves on to the next page; "Show in
  Folder" closes the viewer and goes there.
- **Size:** M. Core: none.

### B4. A sync's folders cannot be changed: the first never, the second only by add-then-remove

- **Where:** `A/Features/Syncs/NewSyncView.swift:760-837` (`SyncEditView`: name, mode, when,
  options), `A/Features/Syncs/SyncDetailView.swift:63-88,356-360`.
- **Today:** Edit shows no folders. To point a sync somewhere else: "Add Another Place…" › picker ›
  "…" on the old one › "Remove From Sync" › confirm. "Remove From Sync" is hidden when there is one
  other place. The first folder has no control anywhere, so the way is delete and make again, losing
  history and the trash list.
- **Breaks:** 1, 3.
- **Fix:** "Change Folder…" in each place's "…" on the sync's screen, the first included, with one
  confirmation: "Its next run starts fresh: nothing is deleted."
- **Size:** M. Core: probably none (`SyncDraft` already carries `hubLocationId`); not traced.

### B5. "When it runs" is read-only, and the default conditions cannot be changed anywhere

- **Where:** `A/Features/Syncs/SyncScheduleSection.swift:16-40,110,141`,
  `A/Features/Syncs/NewSyncView.swift:684-686`; no conditions row under `A/Features/Settings`.
- **Today:** rows such as "When Ferry opens" and "The default conditions: only on Wi-Fi" are plain
  labels. The footer: "Runs when you start it. Edit the sync to give it a schedule." with no button.
  A schedule is Edit › scroll past Name and three mode cards › "On a Schedule" › value › Save (5 to
  7 taps). Wi-Fi-only off is Edit › scroll further › "This Sync Has Its Own Conditions" on › "Only
  on Wi-Fi" off › Save. "Wi-Fi only" as the default is written into two strings; to let syncs use
  mobile data you flip two switches on every sync.
- **Breaks:** 1, 3.
- **Fix:** the section's rows are the controls (a schedule picker and the switches inline, saved at
  once). Settings gains "Sync Conditions" for the default, and both strings read the stored value.
- **Size:** M. Core: the key exists (`A/Core/PreviewSetup.swift:240`); a write path was not checked.

### B6. "Left Out" cannot leave anything out

- **Where:** `A/Features/Syncs/RunDetailView.swift:617-623` (`SyncExclusionsView`). SPEC line 1541
  lists a "Choose What Syncs" screen that is not in `apple/Ferry`.
- **Today:** the empty state: "Everything syncs" / "To leave a folder or a file out of this sync,
  use Don't Sync This on it in Browse." No button. Patterns are elsewhere (Edit › "Filters" ›
  "Patterns, one per line", `A/Features/Syncs/NewSyncView.swift:689-709`).
- **Breaks:** 1, 8.
- **Fix:** "Choose What to Leave Out…" on this screen opens the sync's folders with a switch on
  each; the patterns are listed and editable here too.
- **Size:** M to L. Core: a tree with sizes may need a call.

### B7. The trash has no selection, no "put everything back", no look at a file, no row menu, and is one per sync

- **Where:** `A/Features/SyncTrash/SyncTrashView.swift:217-271`, `TrashRow` `:280-316`.
- **Today:** each row has "Put Back". The only bulk action is "Put Back All N Items of This Day",
  per place and per day, shown only when a day has more than one entry. No swipe, no menu, no
  select, no "delete this one for good", no opening a trashed file before choosing. Reaching it is
  row › scroll › "Trash". There is no trash for the whole app.
- **Breaks:** 1, 3.
- **Fix:** Select with **Put Back** and **Delete for Good** in a bottom bar; "Put Back Everything"
  beside "Empty…" in the toolbar; swipes; tap to preview; "Trash" in the sync row's menu (B1).
- **Size:** M. Core: deleting one entry and previewing may need a call.

### B8. A second folder or share on a server you already added means typing the server in again

- **Where:** `A/Features/Connections/ConnectionDetailView.swift:128-149` (shares are plain
  `LabeledContent`), `:151-167` ("Locations on it" has no add).
- **Today:** "List the Shares" shows the other shares, untappable. A second share or folder of the
  same NAS is Add Location › SMB › address, user and password again.
- **Breaks:** 1, 3.
- **Fix:** tap a share › "Add as Location", using the stored sign-in; "Add Another Folder…" under
  "Locations on it"; the same from Browse's location menu.
- **Size:** M. Core: a second share needs the core to copy a connection with its stored secret (the
  app cannot read it back); a second folder on the same share needs none.

### B9. A vault's password cannot be changed

- **Where:** `A/Features/Vaults/VaultDetailView.swift`, `VaultDetailModel.swift` (whole files): the
  password operations are keep, forget and unlock. The unlock error "Its password was changed
  somewhere else. Type the new one." (`UnlockVaultModel.swift:107-109`) implies it is done
  elsewhere.
- **Breaks:** 1 (the action does not exist).
- **Fix:** "Change Password…" on the vault's screen and in its row menu: current, new, new again.
- **Size:** M. Core: a new call (none found in the Swift core protocols). Not in ROADMAP as far as
  a search for "change password" shows.

### B10. Retrying a failed transfer is one screen down, the row gives no reason, and "Clear Finished" throws the retry away

- **Where:** `A/Features/Transfers/TransfersView.swift:93-106` (row: "Finished with problems ·
  date"; swipe: "Remove from List"), `:278-291` ("Try the Failed Items Again" on the detail), `:44`
  ("Clear Finished": one tap, removes failed jobs too), `:255-266` ("From" and "To" are plain
  text), `:321-326` ("The list of failed items is not kept after Ferry restarts." and a code).
- **Breaks:** 1, 7, 5.
- **Fix:** **Try Again** and the first failure's sentence on the failed row; "Clear Finished" keeps
  what failed; "To" is a "Show in Folder" button.
- **Size:** M. Core: keeping the failed list across a restart needs it.

### B11. "Background App Refresh is off" is said only three screens deep in Diagnostics

- **Where:** `A/Features/Diagnostics/BackgroundRunsView.swift:14,23-33,130`, the only reads of
  `backgroundRefreshStatus`.
- **Today:** with refresh off, the sync form, the list and the sync's screen say nothing. Settings ›
  Diagnostics › Background Runs says: "With Background App Refresh off for Ferry, iOS never wakes
  it: nothing syncs while Ferry is closed except from a Shortcuts automation. Turn it on in Settings
  › General › Background App Refresh." with "Open Ferry’s Settings". The route
  `AppDestination.backgroundRuns` exists and nothing sends it.
- **Breaks:** 1, 6, 7.
- **Fix:** the same sentence and button under the schedule on the sync form, and on a scheduled
  sync's row or screen whenever refresh is off.
- **Size:** S. Core: none.

### B12. Setting up the Shortcuts automation is a text recipe with no button to Shortcuts

- **Where:** `A/Features/Syncs/SyncWhenSections.swift:67,79`,
  `A/Features/Handbook/Pages/handbook-nightly.md:21-27`. No `ShortcutsLink` or `shortcuts://`
  anywhere in `apple/`.
- **Today:** the switch "Run From Shortcuts’ “Run What Is Due”" › "How to make a nightly run
  dependable" › a sheet of prose › leave Ferry, open Shortcuts, Automation, New Automation, Time of
  Day, add the action, Save.
- **Breaks:** 1, 3.
- **Fix:** an "Open Shortcuts" button beside the switch with the two lines of what to pick there.
- **Size:** S. Core: none.

### B13. Sharing the log or a diagnostic report is five taps at the bottom of a long form

- **Where:** `A/Features/Diagnostics/LogSection.swift:36-55`,
  `A/Features/Settings/DiagnosticsView.swift:73-90`,
  `A/Features/Diagnostics/DiagnosticReport.swift:271-288`.
- **Today:** Settings › Diagnostics › scroll past Self-Test, Run, Now, Background Runs, Database,
  Last start, Configuration › "Export Log…" (which asks nothing, despite the "…") › "Writing the
  log…" › a new row "Share “ferry-log-….txt”" › share sheet. The report is the last row of all, and
  its self-test section reads "not run in this session" unless "Run Self-Test" was tapped first.
- **Breaks:** 1, 3.
- **Fix:** one "Share Log…" that writes and presents the share sheet; the report runs the self-test
  itself; both sit at the top under "If something keeps going wrong", and on every error's Details
  (A3).
- **Size:** S to M. Core: none.

### B14. Handbook pages send the person on long walks and cannot link into the app

- **Where:** no link syntax in any `A/Features/Handbook/Pages/*.md`; no `openURL` in
  `A/Features/Handbook/*.swift`. `SetupSession.settings(named:)`
  (`A/Features/Locations/SetupSession.swift:515-534`) already maps names to screens.
- **Today**, the paths written out as prose:
  - `handbook-background.md:51`, `handbook-nightly.md:33`: "Settings › Diagnostics › Background Runs"
  - `handbook-notifications.md:19`: "Settings › Notifications"
  - `handbook-troubles.md:42-44`: "Settings, then Diagnostics" … "open **Diagnostic Report** there"
  - `handbook-app-lock.md:15`: "In Settings, Security, …"
  - `handbook-connections.md:110`: "Open it in Settings and choose **Sign In Again**"
  - `handbook-connections.md:114`: "listed in Settings under Locations, where each can be tested,
    renamed, edited and removed"
  - `handbook-connections.md:129`, `handbook-vaults.md:29`: "**Show storage locations**, in
    Settings under Files and Transfers"
  - `handbook-vaults.md:44`: "In Settings, Vaults, choose **Add Existing Vault**"
  - `handbook-sync.md:47`: "the place you choose in Settings, One-Tap Sync"
  - `handbook-background.md:19`, `handbook-nightly.md:23`: "Open the sync, choose Edit, and look
    under When"
- **Breaks:** 1. Each path is also a sign that the action itself is buried.
- **Fix:** handbook pages take `ferry://settings/<name>` links and each of those sentences becomes
  a button.
- **Size:** M. Core: none.

### B15. Rows whose only action is a swipe; places with no way to remove or to reach the folder

- **Where:** favourites (`A/Features/Browse/BrowseHomeView.swift:126-132`, swipe "Remove"),
  recents (`A/Features/Recents/RecentsView.swift:96-102`), finished transfers
  (`A/Features/Transfers/TransfersView.swift:98-104`); "Recent Folders" on Browse home
  (`BrowseHomeView.swift:191-207`) has no remove at all; zip entries have no menu (no Share, no
  extract-one, `A/Features/Viewers/ArchiveScreen.swift`); search results have no swipes and no drag
  (`A/Features/Search/SearchResultsView.swift:15-21`).
- **Breaks:** 1; with a pointer there is nothing to right-click.
- **Fix:** a context menu on each: Open, Show in Folder, Remove (and "Open in Second Pane" on iPad).
- **Size:** S. Core: none.

### B16. Renaming a location or a vault is an unlabelled field on its Settings screen that saves only on Return

- **Where:** `A/Features/Locations/LocationDetailView.swift` ≈68-74 and `rename()` ≈283-292;
  `A/Features/Vaults/VaultDetailView.swift:104-109`; the device name,
  `A/Features/Settings/SettingsView.swift:78-83,136-139,165-170`. Browse's location menu
  (`A/Shared/Setup/RemovalPlan.swift` ≈315-336) has Show in Files, visibility and Remove; no Rename.
- **Today:** Settings › Locations › the location › the field › type › Return. Edit it and tap Back:
  nothing is saved and nothing says so. The device name is lost the same way if the Settings sheet
  is swiped down.
- **Breaks:** 1, 2, 3.
- **Fix:** "Rename…" in the row's menu (an alert with one field); fields on detail screens save
  when focus leaves or the screen closes.
- **Size:** S. Core: none.

### B17. A damaged file's Info says what to do and has only "Done"

- **Where:** `A/Features/Browse/ItemActions.swift:23-26`, `A/Features/Browse/InfoSheet.swift:60-69`.
- **Today:** tap › Info: "Condition: Damaged" / "This file was cut short and cannot be opened. It
  can be renamed or deleted." / Done. Then long-press › Delete › confirm.
- **Breaks:** 1, 7.
- **Fix:** **Delete…** and **Rename…** in that section. Info in general can carry the item's main
  actions.
- **Size:** S. Core: none.

### B18. Things that are in Settings and belong on what they affect

- "Show storage locations" (`A/Features/Settings/SettingsScreens.swift:350-359`) changes Browse's
  list and is set under Files and Transfers. It belongs in Browse's locations menu.
- The One-Tap Sync destination (`A/Features/Syncs/QuickSyncViews.swift:222-250`) decides what "Sync
  to ‹place›" does and can be changed only in Settings. The folder menu's sync item should have
  "Sync to Somewhere Else…" beside it. **(simpler: check)**
- Notification kinds are global only: there is no "tell me when this one finishes" on a sync.
- "Lock All Vaults Now" is in Settings › Security only; Browse's Vaults header is where the
  person is. Whether Browse has its own was not read.
- **Breaks:** 1. **Size:** S each. Core: none.

### B19. Small missing things

- An off sync's row has an empty space where Run would be (`A/Features/Syncs/SyncRow.swift:261-262`,
  `A/Features/Root/SidebarPlaces.swift:187-188`). Fix: a "Turn On" capsule there. S.
- A vault's "Encrypted files: ‹location›" is plain text (`A/Features/Vaults/VaultDetailView.swift:150-153`)
  and Browse hides that location, so the encrypted folder cannot be reached from the vault. Fix: a
  link, with Show in Files where it applies. S.
- Removing a Google Drive connection leaves the Google account signed in with no way to sign it
  out: `carryOut` calls only `removeConnection`; "Sign Out…" lives on the connection's screen
  (`A/Features/Connections/DriveAccountSection.swift:37-39`), which is now gone; the wizard offers
  an orphaned account only "Sign In Again" or "Add Its Drive as a Location"
  (`A/Features/Connections/DriveSetupView.swift:587-597`). Fix: removing the last connection of an
  account signs out in the same confirmation ("…and signs Ferry out of name@gmail.com"); "Sign Out"
  on the wizard's account rows. S. **(simpler: gap)**
- Folders have no Share (`A/Features/Browse/FolderScreen.swift:676`). Fix: "Compress and Share". S.
- There is no copy and paste of files inside Ferry: `A/Features/Browse/Clipboard.swift` reads the
  system pasteboard only, so Command C then Command V between folders or panes does nothing. "Copy"
  and "Move" in the item menu open a picker and carry no "…". Fix: Command C puts Ferry rows on the
  pasteboard (the drag type exists), Command V copies, Option Command V moves; the menu items read
  "Copy To…" and "Move To…". M.
- SPEC §17.1 lists "Copy Link", "Share on Network" and a separate "Open In"; none is in the code
  read. ROADMAP was not checked for them.

---

## C. Too many steps; questions that need not be asked

### C1. Adding a server is "Test Connection", then "Add"; typing a name afterwards greys Add again

- **Where:** `A/Features/Connections/ConnectionFormModel.swift:183-199` (`testedAndUnchanged`
  compares the whole draft, name included), `ConnectionFormView.swift:74-78,325-334`.
- **Today:** fill the form; "Add" is grey; the reason is at the bottom of a long form. Tap "Test
  Connection", wait, tap "Add". Type a Name after the test passes and "Add" greys out until you
  test again.
- **Breaks:** 3, 2.
- **Fix:** "Add" is live as soon as the required fields are in: it tests and, if the test passes,
  adds; if not, it shows the report with "Save It Anyway, for Later". The name is left out of the
  comparison.
- **Size:** S to M. Core: none.

### C2. The SMB form shows ten controls for three answers; "Folder" is free text that can throw the connection away

- **Where:** `A/Features/Connections/ConnectionFormView.swift:37-56,119-194`,
  `ConnectionFormModel.swift:343-354`.
- **Today:** always on screen: Address, Away address, Port (445), Sign in as, User name, Password,
  Domain, Share, Name, Folder. Needed: Address, User name, Password. S3 shows nine (Endpoint,
  Region, "Bucket name in the host name", Bucket, Prefix, Access key ID, Secret access key, Name,
  Folder), with both "Prefix" and "Folder". "Folder" (prompt "The top") cannot be browsed; a typo
  fails only at Add, after the test passed, and the connection just saved is removed again.
- **Breaks:** 3, 5, 7.
- **Fix:** Away address, Port, Domain, the host-name switch and Name go under one closed "More
  Options"; Folder leaves the form (start at the top; a folder inside can be made a favourite or a
  location from Browse).
- **Size:** S. Core: none.

### C3. Move and Copy always start at the list of locations

- **Where:** `A/Features/Browse/DestinationPicker.swift:36` (`path = []`).
- **Today:** moving a file into the folder next door, three levels down: long-press › "Move" ›
  location › folder › folder › folder › the sibling › "Move Here": about eight taps. No recent
  destinations; only Favourites.
- **Breaks:** 3.
- **Fix:** the picker opens in the folder the item is in, with the last few destinations listed
  above Favourites.
- **Size:** S to M. Core: none.

### C4. Conflicts are settled one at a time, each costing a scan of both sides

- **Where:** `A/Features/Conflicts/ConflictsView.swift:68-89,195-207`, core
  `C/ferry-engine/src/engine/ops.rs:365-400` (each resolve opens both stores and walks both).
- **Today:** no "Keep All from ‹place›", no "Keep Both for All", no selection. Forty conflicts are
  forty taps and forty scans.
- **Breaks:** 3.
- **Fix:** a toolbar "Settle All…" menu (Keep All in ‹first place›, Keep All in ‹second place›,
  Keep Both for All) with one confirmation naming the count.
- **Size:** M. Core: a batch resolve.

### C5. Filing a shared item takes a walk through the picker every time

- **Where:** `A/Features/Share/ShareInboxSheet.swift:21,47-60`.
- **Today:** "Choose Where…" › location › folders › "Save Here". The sheet lists no favourite and
  no last-used place, though the extension keeps `last`. If the save fails on an item that had no
  place, the text is "Could not save to " with nothing after it (`destination?.label ?? ""`).
- **Breaks:** 3, 5, 7.
- **Fix:** the last place and the favourites as one-tap rows, "Choose Another…" below; the error
  names the place and offers **Unlock** or **Choose Another…**.
- **Size:** S to M. Core: none.

### C6. New Vault: a required acknowledgement switch, Cipher and "Lock after" asked up front, Create at the very bottom

- **Where:** `A/Features/Vaults/CreateVaultView.swift:96-107,117-128,142-165`,
  `CreateVaultModel.swift:93`.
- **Today:** nine controls. "Create Vault" is disabled until the switch "I will keep a second copy
  of what I put in this vault" is on. Cipher ("AES-GCM" / "AES-CTR with HMAC") has a correct
  default; "Lock after" can be changed later on the vault's screen. SPEC §10.6 and §10.7 ask that
  the notice be stated; no requirement for a switch was found.
- **Breaks:** 3, 4, 5.
- **Fix:** keep the notice, drop the switch; Cipher and Lock after go under "Advanced"; Create is in
  the toolbar too. (Dropping the switch is a product decision.)
- **Size:** S. Core: none.

### C7. "This folder holds a Cryptomator vault" leads to a form that asks only for a name; the Settings route is eight taps

- **Where:** `A/Features/Locations/SetupSheets.swift:35-44` (alert: "Add the Vault" / "Not Now"),
  `A/Features/Vaults/AddVaultView.swift:20-38,85-94`.
- **Today:** alert › "Add the Vault" › "Add Existing Vault" screen (name prefilled) › "Add" ›
  unlock sheet › password › "Unlock". From Settings: Settings › Vaults › + › "Add Existing Vault" ›
  Location › a location › "Add" › "Unlock". The picker starts at "Choose" even when exactly one
  location holds a vault. While browsing (`A/Features/Vaults/VaultHere.swift:184-216`) it is
  "Unlock" › password.
- **Breaks:** 3.
- **Fix:** the alert's button is "Unlock" and goes straight to the password with the suggested
  name. "Add Existing Vault" looks in every location on opening and lists the vaults it finds as
  one-tap rows.
- **Size:** S to M. Core: none.

### C8. "Add Another Place…" uses an older picker that leads with the hidden folder

- **Where:** `A/Features/Syncs/SyncDetailView.swift:131-138` presenting
  `A/Features/Syncs/SyncFolderPicker.swift:19-217`; compare `NewSyncView.swift:249-317`.
- **Today:** New Sync takes a place in one tap and tucks "Hidden from Other Apps" under "More
  Choices on This Device". This sheet shows "New on this device" with "Hidden from Other Apps"
  first ("Only Ferry can see these files. They are NOT in the Files app."), has no "A New Folder in
  Ferry", and every place needs a push and then "Use All of “X”". "New Folder" › "Create" reloads
  the list; the new folder must then be tapped and "Use “X”" chosen
  (`SyncFolderPicker.swift:308-313`).
- **Breaks:** 3, 5. **(simpler: gap)**
- **Fix:** this sheet uses New Sync's list: one tap takes the whole place, the chevron goes inside,
  the visible folder comes first; a folder just made is entered.
- **Size:** M. Core: none.

### C9. Notification permission is never asked unless the person finds a row and taps it

- **Where:** `A/Features/Syncs/SyncWhenSections.swift:76-81,117-157,202-206` (`request()` only
  from the row's button, `:125`), `A/Services/Notifications/Notifier.swift:33-34,52-53`.
- **Today:** New Sync › When › a schedule › a row appears below: "Tell Me When a Run Is Late or
  Needs Me…". If it is not tapped the sync saves, nothing is ever asked, and every notice is taken
  and thrown away. `handbook-notifications.md:29` says "Ferry asks when you first give a sync a
  schedule".
- **Breaks:** 3, 8.
- **Fix:** saving a sync that runs by itself, while permission has never been asked, asks.
- **Size:** S. Core: none.

### C10. Small extra taps

- "Don't Sync This" needs a fourth tap: long-press › "Don't Sync This" › "Keep the Copies" › the
  sheet stays on "Left out. The copies were kept." until "Done"
  (`A/Shared/Syncs/SyncEntry.swift:219-232,276-279`). Fix: close on success and say it in the
  bottom strip. S.
- Renaming a sync: long-press › "Edit" › the field › "Save", through a form that holds every other
  option (`A/Features/Syncs/NewSyncView.swift:784-789`). Fix in B1. S.
- The sticky strip opens the sync's screen, not what needs the person: tapping "‹name› is waiting
  for you. Nothing was changed" sets `path = [.detail(id)]`
  (`A/Features/Root/SyncStatusStrip.swift:84-91`); "Review the Plan" is one more tap. The sidebar's
  hand goes straight to the plan (`A/Features/Root/SidebarPlaces.swift:200-203`). Fix: the strip
  carries the route (the plan, the issues, the failed run). S. **(simpler: gap)**
- After adding a server or a folder from Browse you are back where you were and must find the new
  row (`A/Features/Locations/SetupSheets.swift:61-64`); Welcome opens the new place
  (`A/Features/Welcome/WelcomeModel.swift:105-108`). Fix: open it. S.
- The Drive wizard waits for "Done" after "Drive connected"
  (`A/Features/Connections/DriveSetupView.swift:430-436`). Fix: finish by itself unless the publish
  warning is showing. S. **(simpler: check)**
- "Open" on the unsaved-text alert opens the file read-only with a banner and a second "Restore"
  (`A/Features/Browse/BrowseServices.swift:313-318`, `A/Features/Editor/EditorView.swift:147-161`).
  Fix: restore straight into the editor. S.
- A wrong vault password empties the field (`A/Features/Vaults/UnlockVaultModel.swift:112-115`),
  after the strength meter recommended "Four or more unrelated words". Fix: keep the text, select
  it. S.
- Changing the PIN finds the current PIN wrong only after the new one was typed twice
  (`A/Features/AppLock/PinSheet.swift:235-240,255-258,287-297`): 18 digits again. Setting a first
  PIN: cancel the device's confirmation after both entries and both are retyped (`:259-273`). Fix:
  check the current PIN, and confirm with the device, first. S.
- Opening a vault from Settings › Vaults: row › "Unlock…" › password › "Unlock" › back on the
  detail › "Open in Browse" (`A/Features/Vaults/VaultsView.swift:33-35`,
  `VaultDetailView.swift:79-94`). Fix: an unlock started there ends in the vault; "Open" in the
  row's actions. S.
- Welcome is four taps to skip (Get Started › Continue › Skip for Now › Start Using Ferry), with no
  Skip on the first two steps; the name step is prefilled with what iOS gives, "iPad" or "iPhone"
  (`A/Features/Welcome/WelcomeView.swift:156-177`, `WelcomeModel.swift:25`). SPEC lines 1751 and
  2206 ask for the name at first launch. Fix: Skip on every step; the name becomes an optional field
  on the first screen. S, with a SPEC edit.
- The folder "…" menu is about twenty items with "Show Two Panes" last
  (`A/Features/Browse/FolderScreen.swift:416-556`): Select, New Folder, New File ▸, Add from
  Files…, Add from Photos…, Paste, Transfers, four views, Icon Size, four sorts, Folders First,
  Show Hidden Files, Favourites, the sync items, Show in Files, Show Two Panes. "Paste" appears
  only if the clipboard had something when the menu was built. Fix: view and sort in their own
  button or submenu; Two Panes in the pane bar; Paste always there, unavailable with "Nothing to
  paste". S.
- The name-clash sheet's "Apply to the rest of this job" is off by default
  (`A/Features/Transfers/TransfersView.swift:364`), so fifty clashes need the switch found first;
  the two sides are "Arriving" and "Already There" with size and date but not which is newer. Fix:
  say "newer" on one; ask "…and for the other 49?" in the buttons. S.

---

## D. Confirmations: needless ones, and missing ones where something is lost

### D1. Settling a conflict promises "trash for 30 days" whatever the sync's settings; with trash off, one tap deletes for good

- **Where:** `A/Features/Conflicts/ConflictsView.swift:212-229` (fixed text), shown again at
  `ConflictDetailView.swift:204-210`. Trash days are 1 to 365 and "Move Removed Files to Trash" can
  be off (`A/Features/Syncs/NewSyncView.swift:725-729`). The core passes `sync.use_trash` into the
  resolve (`C/ferry-engine/src/engine/ops.rs:548`) and without trash the apply path deletes
  (`engine/apply.rs:1086`).
- **Today:** "The version you do not keep goes to trash, where it stays for 30 days. Keep Both
  renames one beside the other." With trash off, "Keep the One in …" deletes the other version for
  good: no confirmation, and a sentence saying the opposite. Wording read; the deletion read in
  code, not run.
- **Breaks:** 4, 5.
- **Fix:** the sentence is built from the sync's settings. With trash off the two Keep buttons are
  destructive and ask once: "The other version is deleted for good."
- **Size:** S. Core: none.

### D2. New Sync, Edit Sync and the editor's revert throw work away with no question

- **Where:** `A/Features/Syncs/NewSyncView.swift:47-50,813-815` (no `interactiveDismissDisabled`
  anywhere under `Features/Syncs`); `A/Features/Editor/EditorView.swift:256-262` ("Revert to
  Saved"), `:158` ("Discard the Kept Changes").
- **Today:** a half-written filter list or schedule is dropped by a downward swipe or Cancel.
  "Revert to Saved" discards every unsaved edit and the kept draft at once.
- **Breaks:** 4 (the missing kind).
- **Fix:** the sheet cannot be swiped away once something changed and asks "Discard Changes?" only
  then. Revert is undoable, or asks once.
- **Size:** S. Core: none. Whether undo recovers a revert needs running.

### D3. The delete confirmation says "This cannot be undone." even where the store has a trash

- **Where:** `A/Features/Browse/FolderScreen.swift:356-368`. SPEC §9.1: "On Drive, the store's
  trash is used."
- **Today:** "Delete “x”?" / "This cannot be undone." / Delete / Cancel, for every place. There is
  no undo and no Ferry trash for deletes made in Browse.
- **Breaks:** 5, 4.
- **Fix:** worded by place: "It goes to Google Drive's trash." or "This cannot be undone." Where it
  goes to a trash, deleting one item needs no confirmation.
- **Size:** S. Core: the core must say whether a store trashes, if it does not already. Not
  checked against the Drive backend.

### D4. One tap, no question, and something useful is gone

- "Clear Finished" in Transfers removes failed jobs and their retry
  (`A/Features/Transfers/TransfersView.swift:44`).
- "Clear" in Recents wipes the list (`A/Features/Recents/RecentsView.swift:42`).
- Deleting or resetting a sync while it runs: `SyncDetailView.swift:311` and
  `QuickSyncViews.swift:68` call `removeSync` without stopping the run, and the core's
  `delete_sync` has no running check (`C/ferry-engine/src/engine/ops.rs:288-293`). What the run in
  flight then does was not judged. `RemovalPlan.carryOut` does stop and wait.
- **Fix:** Clear Finished keeps what failed; Recents' Clear is undoable from the strip; deleting a
  running sync stops it first and the dialog says so.
- **Size:** S. Core: none.

### D5. The removal question leaves out two things it does

- **Where:** `A/Shared/Setup/RemovalPlan.swift:117-147`.
- **Today:** removing a connection ends "Ferry only forgets these. No file is deleted or changed
  anywhere." The saved password is deleted too (the screen's footer says so,
  `A/Features/Connections/ConnectionDetailView.swift:173-179`; a row action never shows that
  footer). Dependent syncs are removed with `emptyTrash: false`; the question does not say their
  trash folders stay on both sides.
- **Breaks:** 4.
- **Fix:** add "Its saved password is deleted from this device." and "What these syncs moved to
  trash stays where it is."
- **Size:** S. Core: none. **(simpler: gap)**

### D6. Confirmations that could go

- "Clear the log?" / "Clear the Log" (`A/Features/Diagnostics/LogSection.swift:68-78`) and "Clear
  the history of background runs?" / "Clear History"
  (`A/Features/Diagnostics/BackgroundRunsView.swift:115-123`): nothing of the person's is lost.
- The acknowledgement switch on New Vault (C6).
- A mode change makes the next run stop for approval ("Review" › "Approve and Run"), two more taps
  after Save. Whether the first-run rule (`ba74cad`) now covers this was not traced.
- **Size:** S.

---

## E. Words and names

### E1. A connection that was tested, and has synced, says "Not tested yet" (reported by the owner)

- **Where:** `A/Shared/Setup/PlaceLabels.swift:48` (`.unknown: "Not tested yet"`), shown at
  `A/Features/Locations/PlacesView.swift:69,134-135` and
  `A/Features/Connections/ConnectionDetailView.swift:44`.
- **Today:** the Add form will not add a connection until "its test passes" (C1). The test of the
  unsaved form returns its own report (`C/ferry-ffi/src/connections.rs:634`, `state: Ok`), but the
  connection is then saved with state Unknown (`connections.rs:1076` asserts exactly that), so the
  row reads "Not tested yet" seconds after a passing test. The state is meant to become "Connected"
  when a store of that connection next answers (`C/ferry-ffi/src/reach.rs:108-112`, through
  `registry.rs:330`), and a failure of a kind other than sign-in or not-answering never changes
  it. Why the owner's NAS still said it after a sync ran was **not established by reading**: it is
  on the hands-on list.
- **Breaks:** 5 (it states something untrue about what the person did).
- **Fix:** a connection added after a passing test is saved as "Connected" (the app passes the
  result, or tests the saved one at once). Unknown is shown as nothing at all, or "Not checked
  yet"; never "Not tested".
- **Size:** S. Core: S (accept the state at save), or none if the app re-tests.

### E2. Internal codes are printed as ordinary text

- In every alert (A3).
- On a sync: under "Could not run" in monospace (`A/Features/Syncs/SyncDetailView.swift:250`);
  failed items show `store.unreachable · ×3` (`RunDetailView.swift:243-246,469-473`); each issue
  ends "In ‹place› · first seen 2 days ago · name_not_allowed" (`SyncIssuesView.swift:213-214`).
- Shortcuts and Siri: "“%@” could not finish (%@)." (`A/Services/Intents/IntentActions.swift:40`),
  "Ferry could not do that (%@)." (`FerryIntents.swift:499`).
- Background Runs: "Could not run: %@", "Failed: %@", "iOS refused: %@" with `not_permitted`,
  `too_many_pending` (`A/Features/Diagnostics/BackgroundRunsView.swift:277,332,356`).
- Transfers after a restart (`A/Features/Transfers/TransfersView.swift:321-326`).
- **Breaks:** 5.
- **Fix:** the core's words first; the code under Details only.
- **Size:** S. Core: none.

### E3. "Add Connection" and "Add Location" name the same sheet

- **Where:** `A/Features/Browse/BrowseHomeView.swift` ≈180, ≈222 (button "Add Connection");
  `A/Features/Connections/AddConnectionView.swift:125` (title "Add Location");
  `A/Features/Locations/PlacesView.swift:26,91` ("Add Location"). `PlacesView.swift:79` has to
  explain: "A connection is a server or an account. Each location above is a folder on one." A new
  server makes one connection and one location with the same name
  (`ConnectionFormModel.swift:343-349`), renamed separately afterwards in two places.
- **Breaks:** 5.
- **Fix:** see J. One verb for the sheet. Renaming the only location on a server renames the
  server; the word "connection" is shown only where a server has two or more locations.
- **Size:** S. Core: none.

### E4. A vault's storage shows as a location called "Papers (encrypted files)" in Settings and in pickers

- **Where:** `A/Features/Locations/PlacesView.swift:11-12` (filters by kind only),
  `A/Features/Vaults/CreateVaultModel.swift:60,156`; `SetupSession.swift` ≈463 has
  `hiddenStorageLocations`, which no view in that area reads. Browse hides it.
- **Breaks:** 5.
- **Fix:** hide it in `PlacesView` and the vault pickers as Browse does; show it on the vault's own
  screen.
- **Size:** S. Core: none.

### E5. Diagnostic text on daily screens

- Location screen: "On disk" reads "in Ferry's Documents (the Files app shows it), at its top,
  there" (also "2 down", "not there now", "in an app container's Documents that is not Ferry's
  present one": English literals, not localised); "Folder" shows `Documents` in monospace, the very
  name the owner called unfriendly; "Kind". `A/Features/Locations/LocationDetailView.swift`
  ≈100-107, ≈122-133; strings at `A/Shared/Setup/PlaceWhere.swift:177-206`. SPEC line 1902 asks for
  the on-disk line here.
- Vault screen: "Its keys are not in memory. Only the password opens it."
  (`A/Features/Vaults/VaultDetailView.swift:222-232`); "Format: Cryptomator, format 8",
  "Identifier" (a UUID), "Cipher" (`:149-173`).
- Info: "Checksum › Calculate" does not say which checksum (`A/Features/Browse/InfoSheet.swift`).
- **Breaks:** 5.
- **Fix:** the plain sentence stays ("In the Files app, under On My iPad › Ferry"); the rest goes
  under a closed "Details". "Locked. Only the password opens it."
- **Size:** S. Core: none. A small SPEC edit.

### E6. Stopping a run yourself leaves a sticky warning: "‹name› needs a look"

- **Where:** `A/Shared/Syncs/SyncStrip.swift:72-75` (`.failed` and `.doneWithIssues` both become
  "needs a look", warning triangle, `stays: true`), `A/Features/Syncs/SyncsSession.swift:390-396,
  420-434`; a cancelled run is recorded as failed with code `cancelled`
  (`A/Shared/Syncs/SyncWords.swift:449-451`).
- **Breaks:** 6, 5.
- **Fix:** a run the person stopped says "‹name›: stopped" for three seconds and goes.
- **Size:** S. Core: none if the app reads the last run's code. Assumes the finish event carries
  `.failed` for a cancel, as the Swift comment says. **(simpler: gap)**

### E7. Implementation words in what a person reads

| String | Site |
|---|---|
| "‹place› does not carry the marker this sync left in it." | `A/Shared/Syncs/SyncWords.swift:254` |
| "Whether iOS gives Ferry the name while Ferry runs in the background has not been established…" | `A/Features/Syncs/SyncWhenSections.swift:322` |
| "Patterns work as in a .gitignore file…"; "Include .git Folders" | `A/Features/Syncs/NewSyncView.swift:707,696` |
| "Run From Shortcuts’ “Run What Is Due”" | `SyncWhenSections.swift:67` |
| "A vault of this sync is unlocked skipping unreadable entries." | `A/Shared/Syncs/SkippingNotice.swift:29` |
| "Forgotten", "Stop tracking" | `SyncWords.swift:292,313` |
| "This is locked. Showing nothing new." | `A/Shared/Files/ListStates.swift:112` |
| "^[N other item] here is not a picture or a film." (reads "3 other items here is not…") | `A/Features/Browse/FolderSlideshow.swift:157` |
| "The list of failed items is not kept after Ferry restarts." | `A/Features/Transfers/TransfersView.swift:321` |
| "Something went wrong inside Ferry." / "Ferry made a mistake." | `A/Core/FerryError+Words.swift:41`, `C/ferry-ffi/src/codes.rs` |
| "Export Log…" (asks nothing) | `A/Features/Diagnostics/LogSection.swift:36` |

- **Breaks:** 5. **Size:** S. Core: none. Nautical words are in J.

### E8. The handbook says things the app no longer does

- `handbook-app-lock.md:49`, `handbook-troubles.md:48`: "Ferry keeps no log yet…" / "A log arrives
  in a later build." The log exists.
- `handbook-app-lock.md:15`: "**Use a PIN for Ferry**"; the button is "Use a Ferry PIN…"
  (`A/Features/Settings/SettingsScreens.swift:205`).
- `handbook-notifications.md:29`: says Ferry asks by itself (C9).
- `handbook-vaults.md:29`: "A location that holds a vault cannot be removed while the vault is in
  Ferry." Untrue with `RemovalPlan`.
- `handbook-connections.md:114`: Settings as the place to remove.
- `docs/handoff/ios-browse.md` (2026-12-22) still says the editor is not Runestone.
- **Size:** S.

### E9. Strings and code left from the refusing removal **(simpler: gap)**

- `A/Features/Locations/LocationDetailView.swift` ≈16 (`confirmsRemove`, never set), ≈172-183,
  ≈227-246 ("In use, so it cannot be removed yet:"), ≈296-307 ("Something still uses this
  location." / "Remove the vault or sync that uses it first.").
- `A/Features/Connections/ConnectionDetailView.swift:18,184-191,226-238` ("A location is still on
  this connection." / "Remove its locations first.").
- `A/Features/Vaults/VaultDetailView.swift:11,197-207`, `VaultDetailModel.swift:79-84`,
  `VaultWords.swift:46-48` ("A sync still uses this vault." / "Remove it from the sync first.").
- `A/Resources/Localizable.xcstrings`: "In use by ^[%lld location](inflect: true). Remove those
  first; nothing on the server is touched by any of this." has no source.
- `A/Core/FerryError+Words.swift:49`: the advice for `location.hidden` still tells the person to
  remove things by hand.
- **Size:** S. Unreferenced as read; the files were mid-edit.

### E10. Welcome's words

- The name step shows an iPhone symbol on iPad (`A/Features/Welcome/WelcomeView.swift:81`; `:101`
  switches).
- "A NAS or computer (SMB), an S3 bucket, WebDAV or Nextcloud." (`:118`) leaves out Google Drive,
  which the sheet offers.
- **Size:** S.

---

## F. Things that cover or interrupt

### F1. Success reported by a modal "OK"

- Putting a file back from trash: "Put Back" › alert "“name” is back where it was." › OK, every
  time; five files are ten taps. Emptying alerts "N items removed for good." on top of its own
  confirmation. `A/Features/SyncTrash/SyncTrashView.swift:81-85,120,139,201-206`.
- Moving a folder into Files: an alert titled "Done" › OK
  (`A/Shared/Syncs/FolderVisibility.swift:202-206`). **(simpler: gap)**
- "Don't Sync This": the sheet stays for "Done" (C10).
- **Breaks:** 6, 3.
- **Fix:** the row leaves the list and the bottom strip says it for three seconds.
- **Size:** S. Core: none.

### F2. "Later" lasts only until Ferry next comes to the front

- **Where:** `A/Features/Share/ShareInboxModel.swift:40` (`putOff = false` on every collect),
  `A/Features/Browse/BrowseServices.swift:433-443,478-492`.
- **Today:** the "Shared to Ferry" sheet cannot be swiped away and "Later" brings it back at the
  next foregrounding. The alert "Unsaved changes to “x”" (Open / Discard / Later) returns the same
  way.
- **Breaks:** 6.
- **Fix:** after "Later", a quiet row on Browse home ("1 shared item waiting", "Unsaved text in x")
  and nothing is presented again.
- **Size:** M. Core: none.

### F3. Other covers

- "Extract All" opens the Transfers sheet over the archive (`A/Features/Viewers/ArchiveScreen.swift:149-155`).
  The progress ring already shows it.
- Notifications are shown as banners over the top while Ferry is open
  (`A/App/AppRuntime.swift:223-227`, `[.banner, .list]`), when the status strip already says the
  same. Use the list only.
- "Looking for servers…" spins for ever; after six seconds it adds "…If Ferry was not allowed to
  use the local network, allow it in Settings › Privacy & Security › Local Network." with no button
  and no stop (`A/Features/Connections/ServerFinder.swift:105-120`). Fix: stop at "None found ·
  Look Again", with **Open Settings**.
- A settings change the core refuses snaps back with nothing on that screen; a row appears at the
  bottom of the Settings root and stays until Ferry restarts
  (`A/Features/Settings/SettingsView.swift:126-130`, `SettingsStore.swift:78,96-98,123-126,136-138`:
  `error` is never cleared).
- The name-clash sheet rises over whatever is on screen
  (`A/Features/Transfers/TransfersView.swift:430-444`). It is needed; a mark on the ring with
  "Answer…" would be quieter.
- The HTML preview keeps two switches across its top ("Allow scripts in this file", "Load pictures
  and styles from the internet", `A/Features/Viewers/WebViewers.swift:33-44`); they belong in "…".
- The slideshow's "…is not a picture or a film" note lies over the top of the picture
  (`A/Features/Browse/FolderSlideshow.swift:157`).
- A handbook link opens a sheet over the Settings sheet
  (`A/Features/Handbook/HandbookLink.swift:39`).
- **Breaks:** 6. **Size:** S each. Core: none.

---

## G. Empty states and first runs

### G1. New Sync with no location, or with the server not yet added, is a dead end

- **Where:** `A/Features/Syncs/NewSyncView.swift:135-139`.
- **Today:** under "Sync this": "There is no location yet. Add one in Browse, then come back." No
  button. Neither list has "Add a Server…", so a server not yet added means Cancel › Browse › add ›
  back › start again.
- **Breaks:** 8, 7, 3.
- **Fix:** "Add a Server or Account…" and "A Folder on This Device…" at the end of both lists,
  presented over New Sync and returning with the new place chosen.
- **Size:** M. Core: none.

### G2. Empty states with no button

- "Everything syncs" on Left Out (B6).
- A folder holding only hidden files: "Nothing aboard yet" / "This folder holds only hidden files.
  Show them from the menu." / Add Files (`A/Features/Browse/FolderViews.swift:464-467`). Fix:
  **Show Hidden Files**.
- Recents and Transfers: `A/Shared/EmptyPlace.swift` takes no action. Fix: an optional button
  (Recents: "Browse").
- A search with no results in "This Folder" shows the system's empty view with no "Search all of
  ‹location›"; a partial failure says "Part of this could not be searched." with no **Try Again**
  (`A/Features/Search/SearchResultsView.swift`).
- Add Existing Vault with no locations (A22).
- **Breaks:** 8. **Size:** S each. Core: none.

---

## H. iPad, keyboard and pointer

### H1. Return never submits, and focus is never placed, in the connection and vault forms

- **Where:** `A/Features/Connections/ConnectionFormView.swift` (no `.onSubmit`, `.submitLabel` or
  `@FocusState`); `A/Features/Vaults/CreateVaultView.swift:47-50,77-80`;
  `A/Features/Vaults/AddVaultView.swift:54`; `A/Features/Welcome/WelcomeView.swift:12`
  (`nameFocused` declared, never set).
- **Today:** with a keyboard, Return in Address, User name or Password does nothing; forms open
  with no field focused; in New Vault "Next" on the name does not move on, and Return in "Password,
  again" does not create.
- **Fix:** a focus chain per form, `.onSubmit` on the last field, the first empty required field
  focused on opening.
- **Size:** S. Core: none.

### H2. On iPad, search cannot reach the whole location, has no Command F, and its field is not focused

- **Where:** `A/Features/Browse/FolderScreen.swift:102-106` (the scopes hang off `.searchable`,
  whose bar is hidden in panes), `:223-249` (the pane's own field). SPEC §22.8 lists Command F;
  `FolderShortcuts` has none.
- **Today:** tap the magnifier, a plain field appears, tap it again to type. No "This Folder /
  ‹location›" choice.
- **Fix:** a two-part scope control beside the pane's field, focus on opening, Command F.
- **Size:** S. Core: none.

### H3. Browse's shortcuts mostly need Select mode first, and many are missing

- **Where:** `A/Features/Browse/FolderScreen.swift:707-760`.
- **Today:** Command I, Space and Command Delete act on the selection, which is empty unless Select
  is on, and the only shortcut into it is Command A. None for Rename, Move, Copy, Duplicate, Share,
  Select, Back or Go Up. SPEC §17.5: "every action is reachable from a keyboard". The viewer has no
  arrow-key paging (`A/Features/Viewers/ViewerScreen.swift`).
- **Fix:** a click or the arrow keys select a row without Select mode; Return renames, Command D
  duplicates, Shift Command M moves, Command Up goes to the enclosing folder, Command [ goes back;
  left and right arrows page the viewer.
- **Size:** M. Core: none. How focus behaves needs a device.

### H4. No keyboard shortcuts anywhere in Syncs

- **Where:** no `keyboardShortcut` under `A/Features/Syncs`, `Conflicts`, `SyncTrash` or `Root`.
  Command R exists only on a Browse folder (`FolderScreen.swift:748`).
- **Fix:** Command N for New Sync, Command R on a sync, Delete, Return for "Approve and Run",
  Command Period to stop.
- **Size:** S. Core: none.

### H5. On iPad with the sidebar closed nothing shows a transfer

- **Where:** `TransfersIndicator` is in the navigation toolbar
  (`A/Features/Browse/FolderScreen.swift:319`) and the sidebar's toolbar
  (`A/Features/Browse/BrowseRoot.swift:312`); the pane's own bar (`FolderScreen.swift:194-254`) has
  Back, title, Search, "…" and Close.
- **Today:** a failed transfer, or one waiting for an answer, shows nothing until "…" ›
  "Transfers".
- **Fix:** the indicator in the pane bar. **Size:** S. Read in code, not run. **(simpler: check,
  given the single sidebar)**

### H6. Pointer

- Rows whose only action is a swipe (B15) have nothing to right-click.
- Hover is declared only on grid cells and path crumbs.
- **Size:** S.

---

## I. Screens that do the same job differently

| # | The job | Here | There | Fix |
|---|---|---|---|---|
| I1 | A sync waiting on a locked vault | list row: "Unlock" (`A/Features/Syncs/SyncRow.swift:284-290`); sync's screen: "Unlock “X”" and "Run Now" (`SyncDetailView.swift:253-258`) | sidebar row: a play button that starts a run which ends waiting, then "‹name›: Waiting for a vault to be unlocked" for three seconds (`A/Features/Root/SidebarPlaces.swift:184-221`); row menu and folder menu: no Unlock (A8) | one function, "the button for this state", used by all four **(simpler: gap)** |
| I2 | Counting what needs the person | iPhone tab badge: needs approval and conflicts (`A/Features/Root/RootView.swift:54-56`) | iPad sidebar: needs approval, failed, overdue, issues; conflicts only as words (`SidebarPlaces.swift:244-250`) | one function **(simpler: gap)** |
| I3 | Picking a sync's folder | New Sync: one tap, visible folder first (`NewSyncView.swift:249-317`) | "Add Another Place…": pushes, hidden folder first (C8) | one picker |
| I4 | A Cryptomator vault found | while browsing: "Unlock" › password; cancelling takes the vault out again (`A/Features/Vaults/VaultHere.swift:184-232`) | after adding a location: alert › name form › Add › unlock; cancelling leaves the vault added (C7) | one path |
| I5 | Where Remove sits | location screen: second section, "never below a scroll" | connection and vault screens: last (B2); Settings rows: nowhere (B2); sync: bottom (B1) | row menu and toolbar "…" everywhere |
| I6 | Slideshow | folder's Slideshow: the chosen pace (2/4/8/15 s), full screen, keeps the screen awake (`A/Features/Browse/FolderSlideshow.swift`) | viewer's "Slideshow": fixed 4 s, images only, neither (`A/Features/Viewers/ViewerScreen.swift:99-107`) | the viewer's button starts the folder's |
| I7 | Cancel while a run has no handle | disabled: list row, row menu, sidebar, strip | absent: `SyncDetailView.swift:196`, `RunDetailView.swift:129`, `PlanPreviewView.swift:182` | always there; "Starting…" beside it |
| I8 | A file row | folder list: swipes, drag, selection, refreshes after an action | search results: menu only, and a deleted or moved hit stays until the query changes, then errors on tap (`A/Features/Search/FolderSearchModel.swift`) | results reuse the folder's row and drop hits when a change arrives |
| I9 | Leaving things out | Browse: "Don't Sync This"; a sync's "Left Out" list | Edit › "Filters" › "Patterns, one per line" | one screen, one name (B6, J) |
| I10 | Something gone | Recents: alert, "Remove from Recents" | a favourite that is gone: nothing (A18); a recent folder that is gone: the folder's error screen | one behaviour |
| I11 | Renaming | files: a sheet with the stem selected, Return saves | location, vault, device: a bare field (B16); sync: the Edit form (C10); Drive connection: cannot (A10) | "Rename…" with one field everywhere |
| I12 | After a notice says "open Settings" | notifications, Wi-Fi name, background refresh: "Open Ferry’s Settings" | camera, local network, iCloud, device passcode: prose only | a button each (A3) |

---

## J. Terminology

The owner: "not sure where we ever decided on 'Crossings' as a synonym for syncs. Let's be
consistent with all of our terminology… Lets just use the most obvious for all terms and clean
everything up." And: "the graphics and such are fine, but let's always stick with the simplest non
embellished terms to avoid confusion for now."

"Crossings" comes from SPEC §22.6 ("A little whimsy" in the working tree; its setting is
"Embellishments"): "The name supplies the theme: crossings, ports, a manifest, a small boat." **The
small ferry on the status strip is a picture, not a term, and is not at issue. The nautical words
are.**

### J1. Inventory

**How it was counted.** UI strings are inline in Swift: the English text is the key, and the three
catalogues (`apple/Ferry/Resources/Localizable.xcstrings`, 1,704 keys; `apple/FerryShare/…`, 24;
`apple/FerryWidgets/…`, 4) mirror the source through `make ios-strings`. So a wording change is a
Swift edit and a catalogue sync, never a hand edit of the catalogue. Counts are
**UI / handbook / CLI / core words / README / SPEC / guides**: for UI, CLI and core, the number of
string literals that match (fixtures in `A/Core/Preview*.swift` and `SyncTestSeed.swift` left out;
some log and report text is in, so UI counts are upper bounds); for the rest, occurrences. Patterns
are case-insensitive extended regular expressions, to be run with `/usr/bin/grep -oiE` (the `grep`
on this machine is an alias that rejects some). SPEC was being edited during the sweep; its counts
and line numbers moved by a few.

**1. A sync**

| Term | Pattern | Counts | Examples |
|---|---|---|---|
| sync | `\bsyncs?\b` | 213 / 218 / 60 / 31 / 12 / 591 / 19 | "Syncs" (tab, `A/App/AppModel.swift:17`); "New Sync" (`A/Features/Syncs/NewSyncView.swift:44`) |
| crossing | `crossing` | 4 / 3 / 0 / 0 / 0 / 3 / 0 | all listed under 17 below |
| job | `\bjobs?\b` | 4 / 1 / 1 / 4 / 1 / 53 / 0 | in the UI always a transfer, never a sync (`A/Features/Transfers/TransfersView.swift:27,88,364,488`) |
| pair | `\bpairs?\b` | 0 / 0 / 1 / 3 / 0 / 45 / 0 | leaks in CLI output: "pair #{}" (`C/ferry-cli/src/cmd/sync.rs:1141`) |
| run (noun) | `\bruns?\b` | 157 / 134 / 54 / 26 / 10 / 553 / 35 | screen "Run" (`RunDetailView.swift:102`); SPEC §2: "One pass over one sync" |

**2. The two ends of a sync**

| Term | Pattern | Counts | Examples |
|---|---|---|---|
| hub | `\bhubs?\b` | 2 / 6 / 17 / 1 / 0 / 83 / 0 | "A hub, its targets, and why a first crossing never deletes anything." (`A/Features/Handbook/HandbookView.swift:115`); `handbook-sync.md:11` "A **hub**: the folder at the centre." |
| target | `\btargets?\b` | 2 / 5 / 29 / 4 / 8 / 165 / 0 | "\(n) target(s)" (`A/Features/Diagnostics/DiagnosticReport.swift:211`); CLI `--keep hub\|target\|both` |
| side | `\bsides?\b` | 53 / 37 / 6 / 2 / 1 / 180 / 7 | "Changed on both sides" (`A/Shared/Syncs/SyncWords.swift:398`) |
| place (a sync's other folder) | `\bplaces?\b` | 24 / 37 / 4 / 3 / 0 / 116 / 0 | "Places", "Add Another Place…" (`SyncDetailView.swift:85,81`); "Sync to Another Place…" (`QuickSyncViews.swift:110`) |
| first / second folder | `first folder\|second folder` | 9 / 5 / 0 / 0 / 0 / 2 / 0 | "First folder wins" (`SyncWords.swift:64`) |
| source | `\bsource\b` | 6 / 4 / 4 / 0 / 1 / 42 / 0 | "Ferry takes you to the source" (`handbook-leaving-out.md:36`) |
| destination | `\bdestinations?\b` | 1 / 1 / 5 / 0 / 1 / 30 / 0 | "Default sync destination" (`QuickSyncViews.swift:240`) |
| shore | `shore` | 0 / 2 / 0 / 0 / 0 / 0 / 0 | `handbook-sync.md:7` |

SPEC §2 already rules: "Hub and target are words for this document and the code. The interface
names the two sides by what they are." The handbook and the CLI's help did not follow.

**3. A place files live**

| Term | Pattern | Counts | Examples |
|---|---|---|---|
| location | `\blocations?\b` | 61 / 62 / 47 / 13 / 3 / 160 / 4 | "A location is anywhere your files live: a folder on this device, a server, a bucket." (`A/Features/Locations/PlacesView.swift:24`) |
| connection | `\bconnections?\b` | 27 / 29 / 26 / 11 / 0 / 71 / 1 | "A connection is a server or an account. Each location above is a folder on one." (`PlacesView.swift:79`) |
| place | as above | | "Choose a place" (`A/Features/Browse/BrowseRoot.swift:290`); "No places are listed here yet." (`apple/FerryShare/ShareView.swift:90`); "The place this vault is stored" (`VaultWords.swift:52`); SPEC §16.1 "the three places" (the tabs) |
| server | `\bservers?\b` | 48 / 48 / 10 / 8 / 2 / 105 / 0 | "Servers and cloud storage" (`PlacesView.swift:40`) |
| account | `\baccounts?\b` | 28 / 8 / 17 / 5 / 2 / 37 / 23 | Drive |
| store | `\bstores?\b` | 3 / 8 / 24 / 2 / 7 / 162 / 3 | UI only as "App Store"; README:7 "remote stores"; `handbook-app-lock.md:40` |
| backend | `\bbackends?\b` | 1 / 0 / 0 / 2 / 1 / 19 / 0 | leaks: "Backend" row in the connection test report (`C/ferry-ffi/src/connections.rs:574`); "backend not in this build" (`DiagnosticReport.swift:196`) |
| storage location | `storage locations?` | 1 / 2 / 0 / 0 / 0 / 2 / 0 | "Show storage locations" (`SettingsScreens.swift:351`) |
| On My iPhone / iPad | `On My iPhone\|On My iPad` | 6 / 8 / 0 / 0 / 0 / 17 / 0 | `A/Shared/Files/DeviceFolderName.swift:10-11` |
| Ferry's (own) folder | `Ferry['’]s (own )?folder\|own folder` | 14 / 9 / 0 / 0 / 0 / 23 / 0 | "(Ferry's Own Folder)" (`AddConnectionView.swift:65`); "A New Folder in Ferry" (`NewSyncView.swift:262`) |
| picked folder | `picked folder\|you picked\|picked from\|pick once\|picked once` | 12 / 9 / 0 / 0 / 0 / 22 / 2 | "added a second time as a picked folder" (`OwnFolderDuplicate.swift:84`); "A Folder on This Device" (`AddConnectionView.swift:40`); "Another Folder…" (`NewSyncView.swift:307`) |
| Hidden from Other Apps | `Hidden from Other Apps\|Hide from Other Apps` | 11 / 8 / 0 / 0 / 0 / 4 / 0 | `NewSyncView.swift:286` |
| Private in Ferry | `Private in Ferry` | 1 / 2 / 0 / 0 / 0 / 9 / 0 | a suffix stripped from old names (`FolderVisibility.swift:59`); still the current name at SPEC:1910, :1958 |

The add flow has two names: "Add Connection" (`BrowseHomeView.swift:180,222`; SPEC:1563,:1568) opens
a sheet titled "Add Location" (`AddConnectionView.swift:125`; `PlacesView.swift:26,91`; SPEC:707,
:808, :1936, :2121; `docs/guides/google-client-id.md:3`). The same grouping is headed four ways:
"Servers and cloud storage" (`PlacesView.swift:40`), "Servers and cloud"
(`SyncFolderPicker.swift:44`), "A Server or Cloud Storage" (`WelcomeView.swift:117`), "Servers,
cloud drives and folders on this device" (`BrowseHomeView.swift:218`).

**4. Running a sync**

| Term | Counts | Where |
|---|---|---|
| Run Now | 10 / 9 / 1 / 0 / 0 / 15 / 0 | Syncs screens, notification (`SyncDetailView.swift:256`, `SyncRow.swift:297`, `LocalNotice.swift:38`) |
| Run it now | 4 / 0 / 0 / 0 / 0 / 1 / 0 | advice text |
| Run | | row button (`SyncRow.swift:299`) |
| Sync Now | 2 / 2 / 0 / 0 / 0 / 7 / 0 | Browse's folder menu (`QuickSyncViews.swift:105`, `FolderScreen.swift:741`) |
| Start Syncing | 1 / 1 / 0 / 0 / 0 / 3 / 0 | New Sync's button (`NewSyncView.swift:406`) |
| Run Sync | 3 / 5 / 0 / 0 / 0 / 9 / 0 | Shortcuts (`FerryIntents.swift:267`) |
| Run What Is Due | 6 / 6 / 0 / 0 / 0 / 5 / 2 | Shortcuts (`FerryIntents.swift:313`) |
| Stop Sync / Stop Syncing ‹name› / Stop / Cancel Run | 4, 2, –, – | `SyncActivity.swift:70`, `SyncStatusStrip.swift:75,227`, `PlanPreviewView.swift:186`, `SyncsView.swift:176`; the result is "Cancelled" (`RunDetailView.swift:303`) or "Stopped" (`SyncActivity.swift:140`) |
| first run | 15 / 15 / 8 / 6 / 1 / 57 / 1 | |
| pass (a run) | 0 in UI; SPEC 26 | |

**5. States**

| Term | Counts | Examples |
|---|---|---|
| Up to date | 7 / 4 / 0 / 0 / 0 / 5 / 1 | `SyncsSession.swift:43` |
| waiting | 34 / 29 / 12 / 8 / 2 / 79 / 1 | "Waiting for the server to answer" |
| overdue / due | 8 / 7 / 2 / 0 / 0 / 25 / 2 and 18 / 10 / 6 / 0 / 0 / 23 / 4 | `SyncsSession.swift:38-39` |
| owed, stands, standing | "A run is owed." (`SyncDetailView.swift:221`); "Says where a sync stands" (`FerryIntents.swift:341`); "standing" SPEC 11 | |
| plan | 17 / 11 / 6 / 10 / 0 / 64 / 1 | screen "Plan" (`PlanPreviewView.swift:38`); "Review the Plan" |
| preview (of a plan) | 0 in UI (UI "preview" is a file's); SPEC 19 | |
| See What a Run Would Do | 1 / 1 | `SyncDetailView.swift:260` |
| guard | 2 / 4 / 7 / 2 / 0 / 44 / 1 | "Guard" (`PlanPreviewView.swift:367`); `handbook-sync.md:99` "## Guards" |
| issue / problem | 17 / 11 / 4 / 0 / 0 / 24 / 1 and 3 / 1 / 0 / 0 / 0 / 1 / 5 | syncs say "Issues" (`SyncIssuesView.swift:143`), transfers "Finished with problems" (`TransfersModel.swift:327`); also "cannot handle" (`PlanPreviewView.swift:306`), "could not carry across" (`SyncsView.swift:100`), "Skipped" (`FileIcon.swift:112`), "Had Issues" (`FerryIntents.swift:155`) |
| Off / Paused / Turn Off | "Off" (`SyncsSession.swift:34`), "Turn Off" (row), "Paused, and will carry on" (`SyncWords.swift:130`, a run out of time) | |

One state, a run that stopped before changing anything and waits for the person, has six names:

| Words | Where |
|---|---|
| "Needs approval" / "Needs Approval" | `SyncsSession.swift:36`, `SyncWords.swift:442`, `IntentActions.swift:159`, `FerryIntents.swift:131`, CLI `cmd/due.rs:162` |
| "Waiting for your approval" / "“name” needs your approval" | `SyncWords.swift:134`, `LocalNotice.swift:98` |
| "Waiting for you: nothing was changed" / "is waiting for you" | `SyncRow.swift:126-127`, `QuickSyncViews.swift:160`, `SyncStatusStrip.swift:334`, `SyncStrip.swift:70` |
| "Stopped to ask" (16 UI literals) | `RunDetailView.swift:364`, `SyncDetailView.swift:380`, `SyncWords.swift:472`, `SyncActivity.swift:163`, `BackgroundRunsView.swift:331`, `PlanPreviewView.swift:102` |
| "needs a look" | `SidebarPlaces.swift:256`, `RunDetailView.swift:229` (and, for a different state, `SyncStrip.swift:74`) |
| "stopped by a guard" / "Ask" | CLI `cmd/sync.rs:381,697`, `cmd/due.rs:177`; Live Activity `SyncActivity.swift:139` |

**6. Conflicts**

| Term | Counts | Examples |
|---|---|---|
| conflict | 33 / 29 / 19 / 3 / 1 / 112 / 0 | |
| disagree | 9 / 4 / 1 / 2 / 0 / 6 / 1 | "The two folders disagree" (`SyncWords.swift:196`) |
| settle / decide / resolve | settle 9 / 4 / 4 / 0 / 0 / 17 / 0; resolve 0 in UI | "This conflict is settled" (`ConflictDetailView.swift:48`); "conflict to decide" (`SidebarPlaces.swift:258`); CLI command `ferry sync resolve` |
| Keep Both / Keep the One in ‹x› / ‹x› wins | 14, 4, 8 UI | `ConflictDetailView.swift:218-220`, `SyncWords.swift:62-65` |
| conflict copy | 4 / 5 / 1 / 0 / 0 / 8 / 0 | `SettingsView.swift:87` |
| clash (a name taken during a copy) | 0 UI; CLI `--clash` | UI says "Name Already Taken", "Arriving", "Already There" (`TransfersView.swift:390,353,354`) |

**7. Leaving things out**

| Term | Counts | Examples |
|---|---|---|
| Don't Sync This / Sync This Again | 3 / 1 and 1 / 3 | `SyncEntry.swift:58,52` |
| leave out, Left Out, Leave Out Of, Include Again | 16 / 25 / 6 / 0 / 0 / 37 / 0 | "Left Out" (`SyncDetailView.swift:103`), "Include Again" (`RunDetailView.swift:641`) |
| Leave Out of Runs / Include in Runs | a different thing: one folder of a sync switched off (`SyncDetailView.swift:351,353,373`) | |
| exclude, exclusion | 0 / 5 / 0 / 0 / 0 / 35 / 0 | handbook "## Exclusions"; CLI command `ferry sync exclude` |
| filter, pattern | 1 / 7 / 0 / 0 / 0 / 13 / 0 and 2 / 2 / 1 / 0 / 0 / 7 / 3 | "Filters", "Patterns, one per line" (`NewSyncView.swift:704,690`) |
| placeholder | 0 / 4 / 0 / 0 / 0 / 15 / 1 | UI says "Not on this device", "Kept, not syncing" (`FileIcon.swift:110-111`) |

**8. Trash; Remove, Delete, Forget**

| Term | Counts | Examples |
|---|---|---|
| trash | 29 / 22 / 12 / 2 / 1 / 73 / 3 | screen "Trash" |
| Put Back / restore | 7 / 3 / 1 / 1 / 0 / 9 / 0 and 7 / 2 / 1 / 0 / 0 / 10 / 1 | app "Put Back"; CLI "restore or empty it"; UI "Restore" is the editor's kept text (`EditorView.swift:154`) |
| for good | 9 / 4 / 3 / 0 / 0 / 4 / 0 | "Delete N Items for Good" (`SyncTrashView.swift:192`) |
| delete | 69 / 43 / 16 / 5 / 1 / 136 / 6 | files; "Delete Sync…" (`SyncDetailView.swift:121`) |
| remove | 90 / 42 / 24 / 13 / 1 / 107 / 4 | "Remove Location…", "Remove from Ferry…", "Remove From Sync" (capital F), "Remove from List", "Remove Download", "Remove the Copies"; CLI `ferry sync remove` = "delete a sync"; "Sync removed." (`QuickSyncViews.swift:73`) |
| forget, Forgotten, Stop tracking | 16 / 10 / 8 / 0 / 0 / 11 / 1 | "Removing only makes Ferry forget." (`LocationDetailView.swift:87`); "Forget This Certificate"; plan section "Forgotten" with "Stop tracking" (`SyncWords.swift:292,313`) |
| Clear, Discard | 8 and 7 UI | "Clear Finished", "Clear History…", "Discard Changes" |

**9. Vaults**

| Term | Counts | Examples |
|---|---|---|
| vault | 156 / 143 / 50 / 26 / 4 / 317 / 5 | "A vault is an encrypted folder. Cryptomator on a Mac or PC can open it too." (`CreateVaultView.swift:52`) |
| where its encrypted files are: five names | | "encrypted files" (`VaultDetailView.swift:151`), "Holds a vault" (`PlacesView.swift:140`), "storage locations" (`SettingsScreens.swift:351`), "The place this vault is stored" (`VaultWords.swift:52`), "scrambled" (`handbook-vaults.md:5,27`); CLI column "STORED IN" |
| Lock / Unlock, locked / unlocked | 35, 43, 21, 14 UI | shared with the app lock ("Ferry is locked") |
| skipping unreadable / normally | 5 / 4 / 4 / 0 / 0 / 28 / 0 | "The vault is open skipping unreadable entries." (`FerryError+Words.swift:23`); "Unlock “…” Normally" |
| damaged | 12 / 6 / 4 / 7 / 0 / 18 / 0 | "That file is damaged."; but the kind says "The data did not arrive intact." |

**10. Transfers**

| Term | Counts | Examples |
|---|---|---|
| transfer | 12 / 10 / 3 / 11 / 0 / 51 / 0 | screen "Transfers"; also iOS's own background uploads ("iOS is finishing its transfers") |
| job, queue | 4 and 1 UI | "Two jobs run at once; the rest wait their turn."; "Could not read the transfer queue" |
| Arriving / Already There | 2 / 1 and 2 / 1 | the name-clash sheet |
| crossing | | "No crossings under way" (`TransfersView.swift:25`) |

**11. Favourites, marks, recents.** "favourite" 13 / 15 / 0 / 1 / 0 / 19 / 0; "favorite" nowhere. UI
spelling is British throughout ("Favourites", "Cancelled", "Accent colour", "organisation",
"Licence", "Acknowledgements"). "mark" (the small status symbol on a file) is handbook and SPEC
vocabulary (0 / 15 / 1 / 0 / 0 / 45 / 0; page "What the marks mean"); "badge" in the UI is the app
icon's number. "Recents" (tab), "Recent Folders", "its recent items".

**12. Keep on this device.** "Keep on This Device" (4 / 1 / 0 / 0 / 0 / 2 / 0) makes a sync to the
device (`SyncEntry.swift:44`; SPEC:1711); the one-tap form of the same is "Sync to On My iPhone"
(`QuickSyncViews.swift:123`). "Kept on this device" also describes the log and the handbook.
"Download Now" / "Remove Download" are iCloud's (`ItemActions.swift:292,298`). "evict" is SPEC-only.

**13. App lock.** "App lock" (15 UI), "Ferry PIN", "Device passcode", screen "Security", "Ferry is
locked". "curtain" is nowhere a person sees.

**14. The handbook.** "Handbook" 8 UI; "help" is CLI-only; "guide" is `docs/guides/` and one UI
mention (`DriveSetupView.swift:370`). SPEC §22.5 lists fourteen pages; there are eighteen, and two
titles differ.

**15. Background.** "Background Runs" (screen), "One Wake", "Run a Wake Now", "Woken by" (wake 8 /
11 / 4 / 0 / 0 / 38 / 9); "unattended" (0 / 1 / 4 / 1 / 0 / 18 / 0; CLI flag `--unattended`); "while
Ferry is closed" (12 UI); "Syncs when open"; "Run What Is Due"; raw text "\(source) wake" and
"waiting sync \(id) \(reason)" in the shared history (`A/Services/Background/WakeSession.swift:182,187`).

**16. Add, New, Create; Edit, Settings, Options.** "Add Connection" / "Add Location"; "New Vault"
(menu, title) with button "Create Vault"; "Add Existing Vault" / "Add the Vault" / "Add It to
Ferry…"; "New Sync" / "New Sync…" / "New sync" with button "Start Syncing", and from Browse "Sync
This Folder…" / "Sync to …"; "New Folder", "New File" with "Create". "Edit" opens "Edit Sync" and
"Edit Connection"; also "More Options", "Options", "Options for ‹place›", a section called
"Settings" on a connection, "Advanced" in the handbook. Removing a vault is "Remove Vault from
Ferry…" / "Remove Vault" / "Remove from Ferry" / "Remove from Ferry…".

**17. Every nautical or coined word in what a person reads**

App strings (each is its own key in the catalogue):

| # | Site | String |
|---|---|---|
| 1 | `A/Features/Syncs/SyncsView.swift:51` | "No crossings scheduled" (shown whatever the Embellishments switch says) |
| 2 | `A/Features/Transfers/TransfersView.swift:25` | "No crossings under way" (the same) |
| 3 | `A/Features/Browse/FolderViews.swift:464` | "Nothing aboard yet" (the same) |
| 4 | `A/Features/Settings/AboutView.swift:20` | "Files that make the crossing on their own." |
| 5 | `A/Features/Handbook/HandbookView.swift:115` | "A hub, its targets, and why a first crossing never deletes anything." |
| 6 | `A/Features/Settings/SettingsScreens.swift:65,69` | "Embellishments"; "The small boat, and other touches that carry no information. Motion always follows Reduce Motion." |
| 7 | `A/Features/Syncs/NewSyncView.swift:539` | "Two-way: a change on either side is carried to the other." |
| 8 | `A/Features/Syncs/SyncIssuesView.swift:112,136` | "Files a sync cannot carry across are listed here, with the reason."; "…Everything else in the sync is carried as usual." |
| 9 | `A/Features/Syncs/SyncsView.swift:100` | "N files Ferry could not carry across" |
| 10 | `A/Features/Diagnostics/BackgroundRunsView.swift:225` | "Files given to iOS to carry" |
| 11 | `A/Shared/Syncs/SyncEntry.swift:214` | "“name” will stop carrying this. Nothing happens to it in ‹place›, now or later." |
| 12 | `A/Shared/Syncs/SyncWords.swift:174` | "Ferry gave this sync's new files to iOS, which carries them while Ferry is closed.…" |
| 13 | `A/Services/Activity/SyncActivityCentre.swift:43` | "N files not carried" |
| 14 | `A/Services/Intents/IntentActions.swift:31` | "Some files could not be carried." |
| 15 | `A/Features/Syncs/NewSyncView.swift:602` | "…A change one sync makes in “…” is a change the other will carry on." |
| 16 | `A/Shared/Syncs/SyncWords.swift:254` | "‹place› does not carry the marker this sync left in it." |
| 17 | `A/Shared/Syncs/SyncWords.swift:44,45` | "…Nothing flows back."; "New and changed files are copied across." |
| 18 | `A/Features/Welcome/WelcomeView.swift:65` | "Your files, wherever they live, kept in step." |
| 19 | `A/Features/Transfers/TransfersView.swift:353,387` | "Arriving"; "Keep Both gives the arriving file a numbered name." |
| 20 | `A/Core/FerryError+Words.swift:36` | "The data did not arrive intact." |
| 21 | `AddConnectionView.swift:111`, `ConnectionReportView.swift:94`, `ConflictDetailView.swift:158`, `DatabaseSection.swift:117`, `ProblemView.swift:22` | "…arrives in a later build." |

"Carry on" meaning "continue" (`RunDetailView.swift:249`, `LocationDetailView.swift:51`,
`FolderVisibility.swift:163-164`, `SyncWords.swift:130,172`) is ordinary British English, not a
figure, but reads as one beside the rest.

Not found in any UI string: shore, harbour, dock, manifest, cargo, voyage, sail, deck, crew, port
(other than the network "Port"), "ferry" as a verb. Debug only: "Harbour" (a pretend Wi-Fi name,
`A/Services/Background/WifiAccess.swift:113`). Fixture file names in `A/Core/Preview*.swift`
("Crossing log.md", "Harbour chart.png", "Tide tables.csv"…) are data, not vocabulary, but appear
in any screenshot made from the preview core.

Handbook (`A/Features/Handbook/Pages/`):

| Site | String |
|---|---|
| `handbook-sync.md:3` | "*Two folders and Start: a hub, its targets, and why a first crossing never deletes anything.*" |
| `handbook-sync.md:7` | "…Think of it as a scheduled crossing: Ferry looks at both shores, works out what needs carrying, and carries it." |
| `handbook-nightly.md:3` | "*What iOS allows, and the automation that makes a night crossing dependable.*" |
| `handbook-leaving-out.md:3` | "*Filters, exclusions, and the placeholders that stand in for what stayed ashore.*" |
| carry, transport sense | `handbook-background.md:43`, `handbook-conflicts.md:44,46`, `handbook-leaving-out.md:25`, `handbook-marks.md:18`, `handbook-sync.md:7`, `handbook-moving.md:15` |
| carry, "bears" sense | `handbook-connections.md:10`, `handbook-marks.md:9,75`, `handbook-sync.md:60,105`, `handbook-vaults.md:39` |
| flow, in step, brings down | `handbook-sync.md:12,13,44,78,97` |
| "arrives in a later build" | `handbook-conflicts.md:40`, `handbook-git.md:5`, `handbook-icloud.md:46`, `handbook-leaving-out.md:19`, `handbook-marks.md:22,83`, `handbook-moving.md:5`, `handbook-sharing.md:5`, `handbook-shortcuts.md:20`, `handbook-sync.md:5,84`, `handbook-troubles.md:48` |

CLI and core words: no crossing, shore, aboard, harbour or boat. "carries on at the next wake"
(`C/ferry-cli/src/cmd/due.rs:257`); "It carries on at the next chance."
(`C/ferry-ffi/src/codes.rs:272`); "the file lands in the current folder" (`cmd/get.rs:24`).

README, SPEC, guides: `README.md:3` (the icon's alt text, "a brass porthole looking out at a ferry
in the waves": a description of a picture, fine); `SPEC.md` §22.6, lines 2274-2286 as read ("crossings, ports, a manifest, a small boat"; "a Syncs screen with no crossings scheduled yet");
`SPEC.md:1545` ("The mark is a small ferry crossing a waterline": the picture, fine);
`SPEC.md:1789` ("Embellishments"); `ROADMAP.md:194` ("embellishments, with their one switch");
`docs/guides/nightly-sync-ios.md:54` ("the next wake carries on").

### J2. Proposed glossary: one word per thing

The test for each: what would someone who uses Apple's Files app and one other sync app expect to
read. Words the system already uses are used the way the system uses them.

| Thing | The word | In one sentence | Retire |
|---|---|---|---|
| The thing you set up | **sync** | Two or more folders that Ferry keeps the same. | crossing; pair; job or task (for a sync) |
| One time it does its work | **run** (noun only, in History) | One time a sync compared its folders and copied what changed. | pass; crossing; wake (for a run) |
| Starting one by hand | **Sync Now** | Runs the sync at once. | Run Now, Run, Run it now, Run Sync; "Start Syncing" stays only as the button that makes a new sync |
| Stopping one | **Stop** (button), **Stopped** (result) | Ends the run; what was already copied stays. | Cancel Run, Stop Syncing ‹name›, Cancelled (for a run you stopped) |
| What a sync joins | **folder**, called by its own name ("NAS › Photos") | A sync has a first folder and one or more others. | hub, target, side, place (for a sync's folder), source, destination, shore; "Add Another Place…" becomes "Add Another Folder…" |
| Where files live | **location** | A folder Ferry can open: on this device, on a server, in a cloud account, or inside a vault. | place, store, remote store, storage, backend, service |
| How Ferry reaches a server | **connection** (a different thing from a location: keep both) | The saved address and sign-in for one server or account; a connection can have several locations. Shown by that word only in Settings, and only where it matters. | "Add Connection" (the action is **Add Location**); "Backend" in the test report |
| What a connection reaches | **server** or **account** | A server is a NAS, a computer or a web address; an account is Google Drive or iCloud. | "Servers and cloud", "A Server or Cloud Storage", "cloud drives": one heading, **Servers and Accounts** |
| Ferry's folder in Files | **On My iPhone** / **On My iPad** | Ferry's own folder, the one the Files app shows under On My iPhone › Ferry. | Ferry's own folder, own folder, device folder, Documents |
| A folder chosen from Files | **a folder from Files** | A folder of another app or drive that you chose once in the system's picker. | picked folder; "Another Folder on This Device" and "Another Folder…" become "A Folder from Files…" |
| A folder only Ferry shows | **Hidden from Other Apps** | A folder kept inside Ferry that the Files app does not show. | Private in Ferry (SPEC:1910, :1958 too) |
| A run that stopped for you | **Needs approval** (state), **Review** (button), **Approve** (the yes), **Don't Sync** (the no) | The sync found something risky, changed nothing, and waits for you. | Waiting for you, Waiting for your approval, Stopped to ask, needs a look, Ask, stopped by a guard |
| What a run would do | **changes**; **Preview Changes** (action) | The list of what a run would copy, replace and delete. | plan, See What a Run Would Do, Review the Plan ("Review Changes") |
| Why it stopped | **safety check** | A rule that stops a run before it deletes or replaces too much. | guard |
| Not able to run yet | **Waiting** (with the reason) | The sync will run when the reason clears: the server answers, the vault is unlocked, Wi-Fi returns. | owed |
| Late | **Overdue** | A scheduled run that has not happened. | owed, standing, "where a sync stands" (say "status") |
| Files a sync could not copy | **problems** | Files this sync cannot copy, each with its reason. | issues, Had Issues, cannot handle, could not carry across, not carried, Skipped (as a list name) |
| A run that failed | **Failed**, or the bar's **‹name› has problems** | | needs a look |
| Two versions of one file | **conflict**; **Resolve** (verb); **Keep Both**, **Keep ‹name›'s** | A file changed in both folders since the last run. | settle, settled, decide, disagree ("The two folders disagree" becomes "N files are different in the two folders"), wins |
| The renamed loser | **conflict copy** | The version kept beside the other under a name that says so. | |
| A name taken during a copy | **name already taken**; **New File** / **Existing File** | | clash, Arriving, Already There |
| Not syncing one item | **Don't Sync This** / **Sync This Again**; the list is **Not Synced** | A file or folder a sync is told to skip. | exclude, exclusion, leave out, Left Out, Leave Out Of, Include Again, placeholder ("Not on this device" stays as the label) |
| Not syncing by name | **filters** | Names and patterns a sync skips, such as `*.tmp`. | patterns (as the heading), ignore |
| Not syncing one folder of a sync | **Pause This Folder** / **Resume** | | Leave Out of Runs, Include in Runs |
| A sync switched off | **Off**; **Turn Off** / **Turn On** | | Paused (keep that for a run out of time: "Paused, continues later") |
| Where a sync's deletions go | **Trash**; **Put Back**; **Empty Trash**; **Delete Permanently** | Files a run deleted or replaced, kept for a number of days. | restore (for this), for good, removed for good |
| Destroying a file | **Delete** | The file is gone (or in the server's own trash, and Ferry says which). | |
| Taking something out of Ferry | **Remove** | Ferry stops listing it; no file anywhere is touched. Used for a location, a connection, a vault, **and a sync** ("Remove Sync…"). | Delete Sync, forget, Forgotten, Stop tracking, Forget This Certificate ("Remove Saved Certificate"); one form, "Remove ‹Thing›…", and "Remove from Sync" with a small f |
| An encrypted folder | **vault** | A folder whose contents are encrypted with a password; Cryptomator can open it too. | |
| Where a vault's contents are kept | **encrypted files** | The scrambled-looking files a vault is stored as. | storage location, storage locations, Holds a vault, the place this vault is stored, scrambled; the setting becomes "Show Vaults' Encrypted Files" |
| A vault's state | **Locked** / **Unlocked**; **Lock** / **Unlock** | | "Its keys are not in memory" |
| Opening a vault with bad files | **Unlock, Skipping Damaged Files** | | skipping unreadable entries, unreadable, Normally ("Unlock" alone is the normal one) |
| A broken file | **damaged** | | "did not arrive intact", corrupt |
| Copies and moves in progress | **transfer**; the screen is **Transfers** | One copy, move, upload or download. | job, queue, crossing |
| What iOS uploads for Ferry | **background upload** | | system transfers, "files given to iOS to carry" |
| Bookmarked folders and files | **Favorites** (see the flag below) | | |
| The small symbol on a file | **status icon** | Shows whether a file is synced, waiting, in conflict or not on this device. | mark, marks, Marked, badge (keep "badge" for the app icon's number) |
| Recently opened | **Recents** | | recent items |
| A server folder kept on the device | **Sync to On My iPhone** | It is a sync, and is called one. | Keep on This Device, evict |
| iCloud's own download | **Download Now** / **Remove Download** | The Files app's words. | |
| Locking the app | **App Lock**; **PIN** (Ferry's own), **passcode** (the device's) | | Ferry PIN (say "PIN"), curtain |
| The built-in manual | **Help** | | handbook, guide, manual |
| Syncing while Ferry is closed | **background sync**; the screen is **Background Activity** | A run that iOS let Ferry make while it was closed. | wake, One Wake, Run a Wake Now ("Test Background Sync"), Woken by ("Started by"), unattended, Background Runs |
| The Shortcuts actions | **Sync Now** (one sync), **Sync Everything Due** | | Run Sync, Run What Is Due |
| Making things | **New** for what Ferry makes (New Sync, New Vault, New Folder, New File), confirmed by **Create** (a sync: **Start Syncing**); **Add** for what already exists (Add Location, Add Existing Vault) | | Create Vault as a menu name, Add the Vault, Add It to Ferry… |
| Changing things | **Edit** opens the form; the lesser choices are **Options** | | More Options / Advanced / a section called Settings: one word |
| Not built yet | **Not available yet** | | arrives in a later build |
| The decoration switch | **Decorative Animations** | The moving ferry and similar pictures. | Embellishments, whimsy, "the small boat" |
| Empty states | **No Syncs**, **No Transfers**, **This Folder Is Empty** | | No crossings scheduled, No crossings under way, Nothing aboard yet |
| What a sync does to a file | **copies**, **syncs** | | carries, carries across, flows, in step, brings down, lands |

**Words that meet a system word: decide before replacing**

- **Favorites / Favourites.** The source language is English with British spelling throughout, so
  an American iPhone shows "Favourites", "Cancelled", "Accent colour". The Files app there says
  "Favorites". Recommended: American spelling in the source (iOS's base English), with a British
  catalogue later if wanted. This is every string with -our, -ise, -lled, "licence", "centre".
- **On My iPhone.** In Files it is the whole device section; Ferry's folder is "Ferry" inside it.
  Used alone as the name of Ferry's folder it can be read as "everything on the phone". Where there
  is room say "On My iPhone › Ferry".
- **Trash.** Files calls its own "Recently Deleted" with "Recover". Ferry's is a different thing
  (per sync, on both ends), so a different word is right; "Trash" and "Put Back" are the Mac's pair.
- **Preview.** In the UI it means looking at a file. "Preview Changes" keeps the two apart; a bare
  "Preview" for a sync should not appear.
- **Locations.** The Files app's own sidebar heading: the same meaning. Good.
- **Lock / Unlock.** Shared by the app lock and vaults; always name the object ("Lock Vault",
  "Ferry is locked").
- **Shortcuts.** The app; never a word for one-tap sync.
- **Sync Now** for the Shortcuts action renames an App Intent's title; existing automations keep
  working only if the intent's identifier is unchanged.
- **CLI commands and flags** (`--keep hub|target|both`, `ferry sync resolve`, `sync exclude`,
  `sync remove`, `--unattended`, `--clash`) are public surface (SPEC §24.3). Their help text can use
  the new words at once; renaming a command or flag is a separate decision, with the old name kept
  as an alias.
- **SPEC and code** keep hub, target, pair, guard, standing, placeholder, store as their own
  working words; SPEC §2 already says the interface does not show them. What changes in SPEC is
  quoted interface text and §22.6.

### J3. Where each retired word has to be replaced

UI strings are edited in Swift; then `make ios-strings` rewrites the catalogues (the keys at
`A/Resources/Localizable.xcstrings` lines 756, 875, 1238, 1239, 1291, 1970 are the nautical ones).
Paths under `A/`.

| Retire | Sites |
|---|---|
| crossing, aboard | `Features/Syncs/SyncsView.swift:51`; `Features/Transfers/TransfersView.swift:25`; `Features/Browse/FolderViews.swift:464`; `Features/Settings/AboutView.swift:20`; `Features/Handbook/HandbookView.swift:115`; `handbook-sync.md:3,7`; `handbook-nightly.md:3`; `handbook-leaving-out.md:3`; SPEC §22.6 and its example row |
| Embellishments, small boat | `Features/Settings/SettingsScreens.swift:65,69`; SPEC:1789 and §22.6; `ROADMAP.md:194`. The setting's key `appearance.embellishments` is an identifier and can stay |
| carry (to sync or copy) | `Features/Syncs/NewSyncView.swift:539,602`; `SyncIssuesView.swift:112,136`; `SyncsView.swift:100`; `Features/Diagnostics/BackgroundRunsView.swift:225`; `Shared/Syncs/SyncEntry.swift:214`; `Shared/Syncs/SyncWords.swift:174,254`; `Services/Activity/SyncActivityCentre.swift:43`; `Services/Intents/IntentActions.swift:31`; handbook lines in J1.17; `C/ferry-ffi/src/codes.rs:272`; `C/ferry-cli/src/cmd/due.rs:257` |
| flows, in step, copied across | `Shared/Syncs/SyncWords.swift:44,45`; `Features/Welcome/WelcomeView.swift:65`; `handbook-sync.md:12,13,44,78,97` |
| arrives in a later build | the five Swift sites and twelve handbook lines in J1.17 |
| hub, target | `Features/Handbook/HandbookView.swift:115`; `Features/Diagnostics/DiagnosticReport.swift:211`; `handbook-sync.md:3,11,12,78,80,118`; `handbook-leaving-out.md:9`; CLI help in `C/ferry-cli/src/cmd/sync.rs:34,68,158,231,322-323,415-416` (text; flags are a separate decision) |
| place (a sync's folder) | `Features/Syncs/SyncDetailView.swift:81,85,140`; `NewSyncView.swift:372,650`; `RunDetailView.swift:165,206`; `PlanPreviewView.swift:127`; `QuickSyncViews.swift:110,126`; `SyncsSession.swift:534`; `Features/SyncTrash/SyncTrashView.swift:198` |
| place (a location) | `Features/Browse/BrowseRoot.swift:290`; `apple/FerryShare/ShareView.swift:90`; `Features/Share/ShareInboxModel.swift:79`; `Features/Vaults/VaultWords.swift:52` |
| side | `Shared/Syncs/SyncWords.swift:398`; `NewSyncView.swift:539`; `apple/SharedActivity/SyncActivity.swift:151`; the rest by `/usr/bin/grep -rniE '\bsides?\b' apple --include=*.swift` (53 literals) |
| Add Connection | `Features/Browse/BrowseHomeView.swift:180,222`; SPEC:1563, :1568 |
| the four headings for servers | `Features/Locations/PlacesView.swift:40`; `Features/Syncs/SyncFolderPicker.swift:44`; `Features/Welcome/WelcomeView.swift:117`; `Features/Browse/BrowseHomeView.swift:218` |
| picked folder, own folder | `Shared/Setup/OwnFolderDuplicate.swift:84`; `Features/Connections/AddConnectionView.swift:40,65`; `Features/Welcome/WelcomeView.swift:110`; `NewSyncView.swift:262,307`; `Features/Locations/LocationDetailView.swift` ≈254 |
| Private in Ferry | SPEC:1910, :1958; `handbook-connections.md:25,39` (the suffix-stripping at `Shared/Syncs/FolderVisibility.swift:59` stays) |
| Run Now, Run, Run it now | `Features/Syncs/SyncDetailView.swift:256`; `SyncRow.swift:297,299`; `SyncsView.swift:185`; `PlanPreviewView.swift:170`; `Services/Notifications/LocalNotice.swift:38`; `Features/Root/SidebarPlaces.swift:218`; nine handbook occurrences |
| Run Sync, Run What Is Due | `Services/Intents/FerryIntents.swift:267,313,521-522`; `Features/Syncs/SyncWhenSections.swift:67`; `SyncScheduleSection.swift:80`; `handbook-shortcuts.md`, `handbook-nightly.md`; `docs/guides/nightly-sync-ios.md` |
| Cancel Run, Stop Syncing, Cancelled | `Features/Syncs/SyncsView.swift:176`; `PlanPreviewView.swift:186`; `Features/Root/SyncStatusStrip.swift:75`; `RunDetailView.swift:303`; `Shared/Syncs/SyncWords.swift:474` |
| the six names for "needs approval" | the table in J1.5 |
| plan, See What a Run Would Do | `Features/Syncs/PlanPreviewView.swift:38,102`; `SyncDetailView.swift:206,260`; `RunDetailView.swift:229,232`; `NewSyncView.swift:712`; `C/ferry-ffi/src/codes.rs:284` |
| guard | `Features/Syncs/PlanPreviewView.swift:367`; `handbook-sync.md:99`; CLI `cmd/sync.rs:381,697`, `cmd/due.rs:177`; `docs/guides/nightly-sync-ios.md` |
| owed, stands | `Features/Syncs/SyncDetailView.swift:221`; `SyncScheduleSection.swift:152`; `Services/Intents/FerryIntents.swift:341`; CLI `cmd/due.rs:82` |
| issues | `Features/Syncs/SyncIssuesView.swift:112,136,143`; `SyncDetailView.swift:97`; `SyncsView.swift:100`; `PlanPreviewView.swift:306`; `Services/Intents/FerryIntents.swift:155`; `handbook-conflicts.md:44,46`; `handbook-marks.md:18` |
| needs a look | `Shared/Syncs/SyncStrip.swift:74`; `Features/Root/SidebarPlaces.swift:256`; `RunDetailView.swift:229` |
| settle, decide, disagree, wins | `Features/Conflicts/ConflictDetailView.swift:48,218-220`; `ConflictsView.swift:112`; `Services/Intents/IntentActions.swift:29`; `Features/Root/SidebarPlaces.swift:258`; `Shared/Syncs/SyncWords.swift:62-65,74,196`; `SyncDetailView.swift:214`; `Services/Notifications/LocalNotice.swift:172`; `C/ferry-ffi/src/codes.rs:284`, `sync_runs.rs:321`; CLI `cmd/sync.rs:232,1274` |
| Arriving, Already There | `Features/Transfers/TransfersView.swift:353,354,387` |
| Left Out, Leave Out Of, Include Again, Leave Out of Runs | `Shared/Syncs/SyncEntry.swift:204,295`; `Features/Syncs/SyncDetailView.swift:103,351,353,373`; `RunDetailView.swift:641,655,674`; `handbook-leaving-out.md` (title, 21-40); CLI `cmd/sync.rs:246,253` |
| Patterns, .gitignore, .git | `Features/Syncs/NewSyncView.swift:690,696,707`; CLI `cmd/sync.rs:56` |
| for good, restore | `Features/SyncTrash/SyncTrashView.swift:139,192,313`; `handbook-conflicts.md:54-56`; CLI `cmd/sync.rs:136,239` |
| Delete Sync; Forgotten, Stop tracking; Forget This Certificate | `Features/Syncs/SyncDetailView.swift:121,170,176`; `Shared/Syncs/SyncWords.swift:292,313,341`; `Features/Connections/ConnectionFormView.swift:288`; "Remove From Sync" `SyncDetailView.swift:144` |
| storage locations, Holds a vault, scrambled, the place this vault is stored | `Features/Settings/SettingsScreens.swift:351,357`; `Features/Locations/PlacesView.swift:140`; `NewSyncView.swift:500`; `Features/Vaults/VaultWords.swift:52`; `handbook-vaults.md:5,27,29`; `handbook-connections.md:129`; SPEC:1790 |
| skipping unreadable, Normally | `Core/FerryError+Words.swift:23`; `Shared/Syncs/SkippingNotice.swift:29`; `Features/Syncs/SyncDetailView.swift:241`; `Shared/Syncs/SyncWords.swift:119`; `Features/Vaults/VaultDetailView.swift:67`; `C/ferry-ffi/src/codes.rs:203`; CLI `app.rs:49` |
| did not arrive intact | `Core/FerryError+Words.swift:36` |
| job, queue | `Features/Transfers/TransfersView.swift:20,27,88,364,488`; `handbook-connections.md:142`; CLI `cmd/import.rs:28-29` |
| marks | `handbook-marks.md` (title and throughout), `handbook-sync.md:60`, `handbook-vaults.md:39`; `Shared/Files/FileIcon.swift:113` ("Marked"); SPEC §22.5 page list |
| Keep on This Device | `Shared/Syncs/SyncEntry.swift:44`; `handbook-sync.md:36`; SPEC:1711 |
| Ferry PIN | `Features/Settings/SettingsScreens.swift:190,205`; `Features/AppLock/LockScreenView.swift`; `handbook-app-lock.md:15` |
| Handbook | `Features/Settings/SettingsView.swift:113`; `Features/Handbook/HandbookView.swift:31,42,43`; `HandbookLink.swift:19`; `Features/Welcome/WelcomeView.swift:279`; `Features/Connections/DriveSetupView.swift:64`; SPEC §22.5 |
| wake, Background Runs, unattended | `Features/Diagnostics/BackgroundRunsView.swift:57,88,103,111,167,231`; `Services/Background/WakeSession.swift:182,187,196`; `handbook-background.md:27,33,51,53`; `handbook-nightly.md:13,33,37`; CLI `cmd/due.rs:67,257`, `cmd/vault.rs:204`; `docs/guides/nightly-sync-ios.md:23-59` |
| Create Vault (menu sense), Add the Vault, Add It to Ferry… | `Features/Locations/SetupSheets.swift:40`; `LocationDetailView.swift` ≈212 |
| More Options, Advanced, "Settings" section | `Features/Syncs/NewSyncView.swift:377,476`; `Features/Connections/ConnectionDetailView.swift:63`; `handbook-sync.md:34`; `handbook-conflicts.md:15,59` |
| store, remote stores | `README.md:7`; `handbook-app-lock.md:40` and seven more handbook uses; CLI `cmd/fail.rs:160,178`, `cmd/location.rs:63` |
| Backend, pair, raw values | `C/ferry-ffi/src/connections.rs:574`; `Features/Diagnostics/DiagnosticReport.swift:196`; `C/ferry-cli/src/cmd/sync.rs:1141`; `Services/Background/WakeSession.swift:182,187`; `Features/Syncs/SyncScheduleSection.swift:75` |
| British spellings (if American is chosen) | `/usr/bin/grep -rnE 'avourite\|olour\|ancelled\|rganis\|icence\|entre\|cknowledgements' apple --include=*.swift` and the handbook pages |
| Capitals | "Remove From Sync" (`SyncDetailView.swift:144`); "New sync" (`NewSyncView.swift:355`); "Keep both" (`SyncWords.swift:62`); "Needs Approval" (`FerryIntents.swift:131`) |

Also out of step and found on the way: SPEC §22.5 lists fourteen handbook pages (there are
eighteen) and two different titles; SPEC:1688 says "Settings › Files" (the app: "Files and
Transfers"); SPEC:1593 says the pickers read "Sync this" / "With this" (the older picker:
"Sync What?" / "Sync Where To?", `SyncFolderPicker.swift:46`). The handbook summaries in
`HandbookView.swift:114-120` repeat each page's first line and must change with it. UI tests that
find elements by label rather than identifier will need the new words. `android/`, `CHANGELOG.md`
and `docs/handoff/*` were not swept.

### J4. Draft for README.md: "Words Ferry uses"

```markdown
## Words Ferry uses

Ferry uses one plain word for each thing, everywhere: in the app, in Help, on the command line and
in these documents.

| Word | What it means |
|---|---|
| **Location** | A folder Ferry can open: on this device, on a server, in a cloud account, or inside a vault. |
| **Connection** | The saved address and sign-in for one server or account. One connection can have several locations. |
| **On My iPhone / On My iPad** | Ferry's own folder, the one the Files app shows under On My iPhone › Ferry. |
| **Hidden from Other Apps** | A folder kept inside Ferry that the Files app does not show. |
| **Sync** | Two or more folders that Ferry keeps the same. |
| **Run** | One time a sync compared its folders and copied what changed. **Sync Now** starts one; **Stop** ends it. |
| **Changes** | What a run would copy, replace and delete. **Preview Changes** shows them without doing them. |
| **Needs approval** | A sync found something risky, changed nothing, and waits for you to **Review** and **Approve**. |
| **Safety check** | A rule that stops a run before it deletes or replaces too much. |
| **Waiting** | A sync that will run when something clears: the server answers, a vault is unlocked, Wi-Fi returns. |
| **Overdue** | A scheduled run that has not happened yet. |
| **Problems** | Files a sync could not copy, each with its reason. |
| **Conflict** | A file that changed in both folders since the last run. You **Resolve** it by keeping one version or both; the one set aside is a **conflict copy**. |
| **Don't Sync This** | Tells a sync to skip a file or folder. **Filters** skip by name. |
| **Trash** | Where a sync puts files it deleted or replaced, for a number of days. **Put Back** returns one. |
| **Delete** | Destroys a file. |
| **Remove** | Takes a location, connection, vault or sync out of Ferry. No file anywhere is touched. |
| **Vault** | A folder whose contents are encrypted with a password. Its **encrypted files** are what is stored; Cryptomator can open them too. **Lock** and **Unlock** close and open it. |
| **Transfer** | One copy, move, upload or download in progress. |
| **Favorites, Recents** | Folders and files you bookmarked, and the ones you opened lately. |
| **Status icon** | The small symbol on a file: synced, waiting, in conflict, not on this device. |
| **Background sync** | A run made while Ferry is closed. |
| **App Lock** | Locks Ferry itself, with Face ID, the device passcode or a PIN. |
| **Help** | The manual inside the app. |

The specification and the code have a few working words of their own that the app never shows:
*hub* and *target* (a sync's first folder and its others), *guard* (a safety check), *store* (the
code that talks to one kind of location).
```
---

## The top fifteen, in order

1. **A1, A2.** Removing a location or connection is still refused when a sync on it is under an
   hour old, after the sync is already gone; a half-done removal says nothing of what went.
2. **A3, A4.** Every error is an alert with "OK", a raw code and, for most refusals, the wrong
   sentence. Give errors their next step as a button and their own words.
3. **B1.** A sync's row cannot Delete, Rename, or open History, Trash or the plan; Delete is at the
   bottom of the sync's screen.
4. **B2.** Settings › Locations and Vaults rows have no actions; Remove is last on a connection's
   and a vault's screen; Test and Edit are four and seven taps from Browse.
5. **E1.** A connection that passed its test and has synced says "Not tested yet".
6. **J.** One obvious word per thing: retire "crossing", "aboard", "hub", "target" and the other
   coined words from everything a person reads.
7. **A7, A8, I1.** The folder menu offers "Sync Now" on a switched-off sync and a dead "Unlock … to
   Sync This"; Unlock is offered in two of the four places a waiting sync appears.
8. **A5.** "Edit" opens files that cannot be saved, and "Save" silently does nothing.
9. **A6.** Rename from a search result moves the file into the folder on screen.
10. **C1, C2.** Adding a server: ten controls, a separate Test before Add, and a name typed
    afterwards disables Add again.
11. **F1.** Success reported by a modal "OK": every file put back from trash, every move to Files.
12. **A15.** A stopped run can only be approved; there is no "Don't Run", and "not enough room"
    offers only "Approve and Run".
13. **D1.** Settling a conflict promises "trash for 30 days" whatever the settings; with trash off
    one tap deletes for good.
14. **A17.** "Needs sign-in" never comes with a Sign In button: not in Browse, not on a sync, not
    when unlocking a vault.
15. **C3.** Move and Copy always start from the list of locations.

Next five: B3 (the viewer can only Share and Get Info), B5 ("When it runs" is read-only and the
default conditions cannot be set), G1 (New Sync with no location is a dead end), A18 (the silent
failures), C4 (conflicts one at a time).

---

## Every place a core refusal reaches the person, and what the app should do instead

Kinds are defined at `C/ferry-ffi/src/error.rs:14-37`; the app's words for a kind at
`A/Core/FerryError+Words.swift:29-41,61-75`. There is no "offline" or "already exists" kind:
offline is a waiting reason, and already-exists is a Conflict.

**Kind words, shown whenever a code has no sentence of its own**

| Kind | Headline | Advice |
|---|---|---|
| Auth | The sign-in was not accepted. | Sign in again. |
| Unreachable | The server is not answering. | Ferry will try again when it can be reached. |
| NotFound | That file or folder is no longer there. | Refresh the folder and try again. |
| Permission | Ferry is not allowed to do that here. | Check the permissions on the folder, or choose another. |
| Conflict | The file changed while Ferry was working on it. | Try again. |
| Unsupported | This location cannot do that. | Choose a different location for this. |
| Corrupt | The data did not arrive intact. | Try again. If it keeps happening, check the file at its source. |
| Quota | There is no room left, or the service asked Ferry to slow down. | Free some space, or wait a while and try again. |
| Locked | This is locked. | Unlock it, then try again. |
| Cancelled | Cancelled. | Nothing was changed. |
| Internal | Something went wrong inside Ferry. | Try again. If it keeps happening, share the report from Settings, Diagnostics. |

**Conflict and "in use" refusals**

| Core site | Code | Where the app meets it | What the person sees | Instead |
|---|---|---|---|---|
| `C/ferry-ffi/src/locations.rs:313`, `folders.rs:351` | `location.hidden` | `A/Shared/Setup/RemovalPlan.swift:188` (A1); rename at `LocationDetailView.swift` ≈288 | "That folder belongs to a sync or a vault." / "Remove the sync or the vault that uses it, and it goes with it." / OK | never call remove on a hidden folder; the parent takes it |
| `locations.rs:315` | `location.is-vault` | `RemovalPlan.swift` ≈283 if asked to remove a vault's inside as a location (the three callers read turn it into the vault first) | Conflict words | `RemovalPlan.make` turns it into the vault itself |
| `locations.rs:326` | `location.in-use` | `RemovalPlan.swift:188`; `A/Shared/Setup/OwnFolderDuplicate.swift:131`; `A/Features/Vaults/CreateVaultModel.swift:147` (`try?`) | Conflict words: "The file changed while Ferry was working on it." / "Try again." | rebuild the plan and ask again: "Something started using “X” just now." / Try Again |
| `C/ferry-ffi/src/connections.rs:772` | `connection.in-use` | `RemovalPlan.swift:191`; `DriveSignInModel.swift:270`, `ConnectionFormModel.swift:352` (both `try?`, silent) | Conflict words | as above |
| `C/ferry-ffi/src/vaults.rs:711` | `vault.in-use` | `RemovalPlan.swift:179,183`; `A/Features/Vaults/VaultHere.swift:228` (`try?`) | Conflict words (the sentence in `VaultWords.swift:46-48` is reached only from dead code) | as above |
| `C/ferry-ffi/src/accounts.rs:210` | `account.in-use` | no Swift caller of `removeAccount` | not reachable | sign out with the last connection (B19) |
| `C/ferry-ffi/src/convert.rs:67-68` | `db.in-use`, `db.duplicate` | any setup call | Conflict words | "Something still uses this." / "There is already one with that name." |
| `vaults.rs:572` | `vault.already-added` | Add Existing Vault | "That vault is already in Ferry." | **Open It** |
| `locations.rs:383,492` | `location.path.not-a-folder` | adding a location | Conflict words | "That is a file, not a folder." / Choose Another |
| `C/ferry-engine/src/engine/ops.rs:223`, `C/ferry-ffi/src/syncs.rs:491` | `sync.overlap` | New Sync (its own words: "A sync cannot join a folder to itself, or to a folder inside it. Choose another folder."); `SyncDetailView.swift:136` add a place (A9) | there: Conflict words | unavailable in the picker with "Already in this sync" |
| `C/ferry-ffi/src/sync_runs.rs:1802`, `engine/mod.rs:941` | `sync.not_stopped` | plan preview; swallowed (`PlanPreviewModel.swift:204`) | nothing | fine |
| `engine/ops.rs:374` | `sync.conflict_resolved` | conflicts; own words (`ConflictsModel.swift:64-71`) | own words | fine |
| `sync_runs.rs:2271` | `sync.trash.in-the-way` | trash; own words (`SyncTrashView.swift:124`) | own words | **Put Back as a Copy** |
| `C/ferry-ffi/src/system_transfers.rs:387` | `transfers.system.busy` | starting a run | Conflict words | the core's own: "The system is still transferring this sync's files and could not be stopped. Try again shortly." / Try Again |
| `folders.rs:237` | `files.ferry-own` | Browse alerts (`FolderScreen.swift:369`) | "That file is Ferry's own." / "A sync keeps its record there, so it cannot be changed here. Deleted files are in the sync's Trash." | do not offer rename or delete on those rows; **Open the Sync's Trash** |
| `C/ferry-ffi/src/files.rs:462` and the stores | `files.exists`, `store.conflict.already_exists` | `A/Features/Browse/FolderModel.swift:390,400,415`; `SyncFolderPicker.swift:308-314` | "Could not rename “x”" / "The file changed while Ferry was working on it. Try again." (normally caught first by "That name is already taken here.", which knows only the listed names) | the name sheet stays open with "That name is already taken here." |

**Unsupported refusals**

| Core site | Code | Where the app meets it | What the person sees | Instead |
|---|---|---|---|---|
| `sync_runs.rs:1376`, `background.rs:876`, `engine/mod.rs:825` | `sync.sync_disabled` | folder menu "Sync Now" (A7); the link dialog "Run “name” now?" (`SyncDetailView.swift:152-158`); Shortcuts: "“name” could not finish (sync.sync_disabled)." | "This location cannot do that." / "Choose a different location for this." | "Turn On and Sync Now" |
| `engine/mod.rs:829` | `sync.no_target` | a sync whose every other place is left out of runs or removed; comes from the run, not traced | not traced | Run unavailable with "Nowhere to sync to" |
| `engine/ops.rs:451` | `sync.conflict_needs_keep_both` | conflicts; own words | own words | do not offer the two Keep buttons for a file against a folder |
| `engine/ops.rs:432` | `sync.no_free_name` | conflicts | Unsupported words | rare; own sentence |
| `syncs.rs:264` | `sync.name.empty` | New and Edit Sync | prevented by a disabled Save with no reason (A19) | the reason beside it |
| `syncs.rs:271-283` | `sync.schedule.*` | probably unreachable: fixed choices | | |
| `vaults.rs:583,589` | `vault.unsupported` | Add Existing Vault; own words: "Ferry cannot open this kind of vault." | own words | fine |
| `vaults.rs:743` | `vault.name.empty` | vault forms; not checked whether prevented | Unsupported words | disable with the reason |
| `vaults.rs:752` | `vault.unattended.needs-password` | vault screen; not checked whether the two switches are tied | Unsupported words | tie the switches |
| `connections.rs:726` | `connection.kind.fixed` | Edit Connection | Unsupported words | the kind is not offered when editing |
| `files.rs:894` | `files.delete.root` | delete at the top of a location, if offered; not judged | Unsupported words | "Remove Location…" there |
| `files.rs:789` | `files.copy.into-itself` | paste or move, through a transfer's failure | Unsupported words | blocked in the picker with the reason (A13) |
| `files.rs:990,1021` | `files.read.too-large`, `files.write.too-large` | editor; not traced | | "Edit" unavailable with "Too large to edit" (A5) |
| `convert.rs:69-72` | `db.schema.too-new` (also Conflict `db.not-ferry`, Corrupt `db.unreadable`) | "Ferry could not start" (A25) | kind words | own words and **Share Diagnostic Report** |
| `C/ferry-ffi/src/backends.rs:65` | `store.backend.not-built` | connections | "This is not in this build of Ferry yet." / "It arrives in a later build." | the kind is unavailable in the list (A29) |
| `A/Core/LiveCore+Setup.swift:169` (app side) | `app.not-built.configuration.export` | Diagnostics (A12) | "Exporting the configuration arrives in a later build." | remove the button |

**Locked and Permission**

| Code or kind | Where | What the person sees | Instead |
|---|---|---|---|
| Locked (`vault.locked`) on any file action | `FolderScreen.swift:369-381`, Transfers, share inbox, quick sync | "This is locked." / "Unlock it, then try again." / OK | **Unlock**, then the action is repeated |
| `sync.locked.skipping_unreadable` (`C/ferry-engine/src/engine/prepare.rs:121`) | trash, conflicts, "Don't Sync This" | prevented, with "Unlock … Normally" | fine: this is the pattern to copy |
| Permission, on a picked folder | location screen only: "Ferry can no longer open this folder." / "Choose the Folder Again…" | good, but only on that screen | the same button on the folder's error screen and the sync |
| Permission, elsewhere | alerts | "Ferry is not allowed to do that here." / "Check the permissions on the folder, or choose another." / OK | **Copy Instead…** on a move; **Save a Copy To…** in the editor |

The core does **not** refuse editing, deleting or switching off a sync while it runs
(`C/ferry-ffi/src/syncs.rs:760,791,845`; `engine/ops.rs:288-293`). `RemovalPlan.carryOut` stops the
run itself; `SyncDetailView.swift:311` and `QuickSyncViews.swift:68` do not (D4).

---

## Could not be judged without running the app: for a hands-on pass

**Removal and setup**
- Whether A1 reproduces as read: make a sync onto a sub-folder, remove the location within the hour.
- Why a connection that has synced still shows "Not tested yet" (E1): does the state event arrive
  and does Settings › Locations refresh on it; is a sync's folder opened through the watched store.
- Whether the alert's message, two `Text`s in a `VStack` (`ProblemView.swift:78-81`), shows both the
  advice and the code, or one.
- Whether the empty duplicate-folder note inside `.safeAreaInset(edge: .top)` leaves a blank bar on
  every location screen (`LocationDetailView.swift` ≈163-169).
- Whether "Ferry already has this folder" (`SetupBridge.swift:61-80`) can appear under Welcome's
  cover or the Add Location sheet; whether the vault-found alert can present its sheet while Add
  Location is still closing (`SetupSheets.swift:40`).
- Whether a save error at the bottom of the connection form is on screen after "Add".
- Password AutoFill and Paste in `SecretField`; the Drive wizard's self-ticking when the person
  comes back without finishing a step.
- What the core says for share-not-found, a duplicate name, a bad Folder path; which kinds are
  unbuilt today.

**Syncs**
- Whether the one-tap notice (`QuickSyncViews.swift:206`, an overlay with 64 pt bottom padding)
  covers rows or meets the status strip; the strip's look in its three places.
- Whether the root's problem alert presents while the New Sync or Edit sheet is up.
- What a run in flight does when its sync is deleted or reset.
- What a sync shows after one of its places was removed ("A removed location",
  `SyncsSession.swift:514`) or a picked folder's permission lapsed.
- Whether a sync with a lasting issue raises the sticky "needs a look" strip after every run.
- Whether "Run Now" from the row menu replaces a pending stopped run, and whether the plan then
  shows stale guards (`PlanPreviewModel.swift:76-81`).
- How slow one conflict's resolve is on a large folder.
- How far down History, Conflicts, Issues, Trash, Left Out and "Delete Sync…" sit on real screens.
- Whether a mode change still stops the next run for approval after the first-run rule.

**Browse**
- Whether the folder's error alert shows while the name sheet is still up; if not, a failed rename
  leaves the sheet open with no reason.
- Whether "Unlock" on a locked vault inside the Move/Copy picker can present over the picker.
- Two-finger drag and Shift/Command-click selection (`editMode` is a constant binding,
  `FolderViews.swift:55`); drag between panes; drop highlighting in the grid.
- Whether `.searchable` shows anything inside an iPad pane.
- Whether cancelling a transfer can be resumed; if not, the one-tap ✕ on a long job wants a
  confirmation.
- Whether Recents' "Clear" meets "Show Sidebar" on iPad (both leading toolbar items).
- Whether the long folder menu scrolls on a small iPhone.
- Whether drag-and-drop moves (same location) want an undo: one drag, no confirmation, no undo.
- Whether Drive deletes go to Drive's trash (D3).

**Settings and system**
- What `backgroundRefreshStatus` reports in Low Power Mode.
- Whether the Settings tab (`Tab(role: .prominent)`, `RootView.swift:96-104`) ever shows content of
  its own; the Settings sheet on iPad with a keyboard.
- Whether a downward swipe drops the device name.
- What the system returns for app lock on a device with no passcode; the lock screen and PIN pad on
  iPad and with a keyboard.
- Pointer hover and focus order throughout.
- Whether `Localizable.xcstrings` (1,704 keys, last written before today's edits) matches the
  working tree.

**Not read in full**
`EditorLanguages.swift`, `MarkdownHTML.swift`, `TextCodec.swift`, `SyncTestSeed.swift`,
`AcknowledgementsView.swift`, `HandbookMarkdown.swift`, `HandbookPage.swift`, twelve of the
eighteen handbook pages (searched only), `GoogleClientID.swift` past line 60, `AppKeychain`,
`DeviceAuthenticator`, `ServerCertificate`, `ServerDiscovery`, `PinVerifier`, `BackgroundRunLog`,
`EnvironmentMonitor`, `FolderWatchers`, `Tailnet`, `RunFollower`. The share extension and the widget
were not audited as screens. SPEC §16 to §22 was searched for the points cited, not read end to end.

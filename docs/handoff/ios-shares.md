# Handoff: all of an SMB server's shares, in the iOS app

2026-12-28. The rule and what the app does are SPEC §8.11; the core's side is `core-allshares.md`.

## What exists

- **The form** (`Features/Connections/`): the picker *Shares*, All Shares or One Share. `ConnectionFormModel.learnSharesUse()` asks what uses every location on the connection, hidden ones included. `ConnectionEditSheet.swift` is the form as a sheet; `ErrorState` opens it from *Choose One Share* when it is given the location.
- **Browse**: `ShareLevel.swift` says which locations have a list of shares at their top. `BrowseServices`, `SyncsSession` and `FolderModel` each keep the answer. `canWrite` is left alone at that level: the place is not read-only.
- **Pickers**: `DestinationPicker.swift` and `SyncFolderPicker.swift`, with `OpenAShareHint`.
- **Stand-in core**: `-FerryPreviewScenario all-shares` is the sample world with *Office* (lists its shares) and *Workshop* (will not). It is a scenario of its own so that no other test's list of places gains rows.
- **Test stores**: the Samba container has a share `ferry-locked`, listed to everyone and open to another account only.

Small edits outside the paths of the brief, each a few lines: `NewSyncView`, `QuickSyncViews`, `SyncsSession`, `Shared/Syncs/QuickSync`, `Shared/Files/FileKind`, `FileIcon` and `ListStates`, `ShareInboxModel`.

## Tests

`FerryTests/AllSharesTests` and `FerryUITests/AllSharesFlowTests` need nothing. `FerryTests/AllSharesLiveTests` and `StoresFlowTests.testAllOfAnSMBServersSharesAreAddedAndBrowsed` need `make stores-up` and skip without it.

## Not done

- **Create Vault** still offers the top of an all-shares location as a place, and the core refuses it, in words. Leaving it out belongs in `Features/Vaults`.
- `scripts/smb/test.sh` does not name `FERRY_TEST_SMB_LOCKED_SHARE` among the settings it reports as not set.
- Hidden shares (`C$`) are drawn from the stand-in core only (V-38).

## What was surprising

- An interface test cannot ask whether "New Folder" exists: the folder's keyboard shortcuts are buttons of the same names. Ask whether one can be tapped.
- `reach()` does not turn back while a text field has the keyboard: the caret blinks, so the screen never looks still.
- A string in a nested `? :` typed as a `LocalizedStringResource` was not found for the catalogue. A function that returns it was.

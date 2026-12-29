# Handoff: folders skipped by a `.syncignore`

2026-12-28. The rules are SPEC §6.14 and §6.15, the decision is D-20, the surprises are in SPEC §27.

## What exists

- **Core, reading** (`ferry-engine`): `filter.rs` (`Filter::{nest, skip, hold}`, `FilterMemo::standing`), `plan/mod.rs` (`lay_ignore_files`: which files speak; `ignore_file_key`: what happens to the file itself; `send_with_their_folders`), `engine/skip.rs` (`read_ignore_files`, `recall_skips`), `engine/apply.rs` (`newly_ignored`: the look before something is removed).
- **Core, asking**: `Engine::{skip_folder, unskip_folder, skipped_folders, remove_skipped_copies, skipped_among, create_sync_skipping}`, and the same through the boundary in `ferry-ffi/src/skips.rs`. Codes `sync.skip.*`, and the issue `ignore_unreadable`.
- **Database**: schema 8, `skipped_folder`. A record for lists and marks; the rule is the file.
- **App**: `Shared/Syncs/SkipFolder.swift` (one tap, the notice, the two sheets), `Features/Syncs/SkipFoldersView.swift` (New Sync), `Features/Syncs/SyncExclusionsView.swift` (Not Synced).

## How to test

```sh
cargo test --manifest-path core/Cargo.toml -p ferry-engine --test skips
make test-scenarios COUNT=300          # half of the seeds edit .syncignore files
make stores-up && eval "$(scripts/stores/env.sh)" && \
    cargo test --manifest-path core/Cargo.toml -p ferry-engine --test skips_smb -- --nocapture
make ios-test ONLY=FerryTests/SkipFolderLiveTests,FerryTests/SkipFolderModelTests,FerryUITests/SkipFolderFlowTests
```

`skips_smb` says SKIPPED and proves nothing without a server. The scenarios' model of the rules (`Rules` in `tests/scenarios.rs`) is written apart from the planner's on purpose: do not make one call the other.

## Known limits

- A `.syncignore` that appears in the instant between the look and the removal is not seen.
- Marks in Browse know skipped folders, not patterns in a `.syncignore`: a file left out by a pattern reads Waiting to Upload.
- On a store that lists changes only and reports no folder entries, a skipped folder that was renamed is noticed at the next full listing (SPEC §6.23).
- A file put in a folder by another program is on the Not Synced list after the next run.
- The command line has no `skip`; its `exclude` still writes to the database.

## Open: a folder screen on an iPad can stop hearing of changes

`SkipFolderFlowTests/testOneTapSkipsAFolderAndUndoSyncsItAgain` fails on an iPad more often than it passes, and is right to: the row keeps its old mark. The app does this without folders being skipped at all. `FolderScreen` stops following the core's events in `onDisappear`, and on an iPad SwiftUI calls that about 5 ms after the screen appeared, when the Browse tab comes up, and does not say that it is back. The screen's `.task` is cancelled at the same moment, so ending there is no better (tried). What helps is not to stop at `onDisappear`: the follower holds the model weakly and ends at the first event after the model is gone. The price is that a folder further down a stack reads itself again when it changes.

# Handoff: no fingerprint in a person's folders (core)

2026-12-28. The rules are SPEC §6.19 (how a folder is known again) and §17.5 (the names Ferry writes); the build is ARCHITECTURE §6 ("Identity"). The owner's decision is the first row of SPEC §27.

## What changed

1. **No marker file.** A sync writes nothing into a folder to know it again. Nothing in the code reads, writes or names the old marker.
2. **A folder is known by the stable ID of its top folder**, kept in the database (`sync_pair.hub_marker`, `target_marker`; `location.marker`, kind `store_id`). Read at the listing, read again when recorded; recorded only if both reads agree and the ID is not empty or all zeros.
3. **Neutral names.** Everything Ferry writes onto a store, defined once in `core/crates/ferry-store/src/own.rs`:

| Was | Is | Recognised by |
|---|---|---|
| `.ferry-trash/` | `.sync-trash/` | The name, at the top of a side a sync uses. Trash, Restore and emptying act only on paths the database recorded |
| `.<name>.ferry-tmp-<id>` | `.<name>.~tmp-<id>` | The whole shape: hidden, and an ID of `[0-9a-z-]` after the last `.~tmp-` (or a store's own `.~tmp-<id>-<name>`). This is the test a run cleans old temporary files by, so it is strict |
| `.<name>.ferry-old-<id>` | `.<name>.~old-<id>` | Hidden and containing `.~old-`. Never cleaned away, only put back |
| `.ferry-probe-<id>/` | `.~probe-<id>/` | The prefix. The probe's test file now holds `probe`, not the app's name |
| `.ferryignore` | `.syncignore` | The name, at the hub's top |
| `<file>.ferry-part-<job>` | `<file>.~part-<job>` | Not looked for: a download to a path on the device, removed by the call that made it |

Never synced (`filter::is_internal_name`) is looser than the above on purpose: leaving a file out is the safe mistake.

Left as they were, and why: `ferry-conformance-<id>` (written only by the store test suite, `ferry-store/src/testing`); the HTTP `User-Agent` `Ferry/<version>` and the multipart boundary `ferry-<hex>` of a Drive upload (sent in a request, stored nowhere); `/_ferry/` (addresses of the built-in server on the device); `.ferry-copy.json` (beside a file opened for editing, in the app's own cache on the device). `.ferry-selftest-<n>` (the self-test's probe file, in the app's own support and cache folders on the device, never a person's folder). S3's `x-amz-meta-mtime` was already the neutral key rclone uses.

## The rule per store

| Store | Identity | Proven |
|---|---|---|
| SMB, one share or a folder inside all shares | Volume serial + file number of the top folder | Real Samba (below). Not proven: a NAS across restart or firmware update (⚠ V-nn; a ROADMAP §3 row is proposed in the final report) |
| Google Drive | The folder's Drive ID | By the store's own tests only; no run of this rule against Drive |
| Device folder, iCloud Drive | File number + time of making, APFS only (`device::top_id`); not the device number | macOS, APFS, in the Samba test (the hub). Not proven: iOS, and iCloud eviction (⚠ V-nn; likewise) |
| Vault | None | Unit level only: the vault store gives its top no ID |
| WebDAV, S3, any probe that found no IDs | None | Simulated stores |

A side with no ID has no identity check at all. It is stopped by `empty_side` when swapped for an empty folder and by `too_many_deletes` when swapped for other files; a missing top folder ends the run with the store's error. **Not caught:** swapped for a near-copy of itself with fewer files than the sync's limit; the missing files go to the other side's trash. The test `spec_6_19_a_side_with_no_id_is_guarded_by_the_deletion_rules_alone` shows all three.

## How to run

```sh
make core-test                      # everything
make test-scenarios COUNT=300       # the promises over generated histories
eval "$(scripts/stores/env.sh)" && cargo test --manifest-path core/Cargo.toml \
    -p ferry-engine --test identity_smb -- --nocapture     # against the Samba containers
```

The last has **no make target**: `mk/` and `scripts/` were another agent's. It wants one line in `scripts/smb/test.sh` or a target of its own.

## What an existing install sees

- Schema 7 clears every remembered identity. Each sync's next run reads its folders' IDs and carries on without a question (the snapshot stays trusted; the deletion guards hold for that run).
- **Old names are ordinary files now.** A `.ferry-id` on each side is a hidden file: where both sides hold one (every existing sync), their contents differ and the next run treats it as any file new on both sides: a conflict, settled by the sync's rule. A `.ferry-trash` folder is synced to the other side like any folder. A `.ferryignore` is no longer read, so its patterns stop applying, and it is synced. **Before the next run, by hand:** delete `.ferry-id` and `.ferry-trash` from every side; rename `.ferryignore` to `.syncignore`.
- The Trash screen still lists what old runs trashed, at paths under `.ferry-trash`. What Restore does with those was not tested. Emptying the trash from the app, before deleting the old folders by hand, removes those files and their records together, and is the clean way out.

## For the app (`apple/**`, not edited here)

- `SyncTarget.hubKnownById`, `SyncTarget.knownById` are new (default false): whether each folder is recognised by an ID.
- The `identity` guard's words are new: "The … does not look like the folder this sync used before. If the server was moved to new disks or restored from a backup, confirm it is the same folder."
- `BrowseItem.is_ferry_internal` now marks only `.sync-trash` at the top of a side and what is in it.
- Files that spell an old name: `Core/PreviewWorld.swift:535`, `Core/PreviewCore+Syncs.swift:737`, `Core/PreviewSyncs.swift:560`, `Core/PreviewSeed.swift:92`, `Shared/Files/OwnFiles.swift:6,11`, `Features/Editor/EditorLanguages.swift:61`, `Features/Handbook/Pages/handbook-leaving-out.md:9`, `handbook-conflicts.md:52`, `FerryTests/SeamsTests.swift`, `BrowseGapTests.swift`, `LocalFeatureTests.swift:319`, `FerryUITests/GapFlowTests.swift:131`.

## Unfinished, and what surprised

- A top folder that is missing altogether ends the run with the store's error, as before. It does not raise the `identity` guard: there is nothing to confirm.
- An ID that changes at every connection would ask at every run. Nothing demotes such a store to "no ID" by itself; the probe is the only gate.
- Not tested: an ID that differs between the two reads of one run (no way to inject it in the simulated store).
- Samba gives an inode out again (SPEC §27, 2026-12-22), so a folder deleted and made again can have the old ID. It is then empty or different, and only the deletion guards stand.
- The probe compared a range read against three bytes of its own test content; changing the content silently switched range reads off everywhere until the comparison was changed with it.
- Column and type names in `ferry-db` still say "marker" (`hub_marker`, `LocationMarker`, `MarkerKind`). They hold IDs. Renaming them is a schema rebuild and was left.

# The configuration backup on iPhone and iPad

Branch `config-backup`, 2027-01-02. What it does is SPEC §13.2 and §13.3; the core's half is
[config-backup.md](config-backup.md).

## Where it is

| What | File under `apple/Ferry` |
|---|---|
| The calls to the core | `Core/BackupCore.swift`, `LiveCore+Backup.swift`; the stand-in `PreviewBackup.swift` |
| The words for each code | `Core/FerryError+BackupWords.swift` |
| Where copies go, and making one: when, writing, moving into place, removing old ones | `Services/Backup/BackupPlace.swift`, `BackupMaker.swift` |
| What is left after a restore, worked out from what is there | `Services/Backup/RestoreLeft.swift`, `Features/Backup/SetupSession+Restore.swift` |
| The screens | `Features/Backup/BackupView.swift`, `RestoreView.swift`, `RestoreLeftView.swift`, each with its model |
| Choose Folder, wherever such a folder is shown | `Shared/Setup/ChooseFolderButton.swift` |

Copies by themselves start in `SyncsHost` (the app came forward, unlocked) and at the end of `WakeSession.run`.

## Running and testing it

- `make ios-test ONLY=FerryTests/BackupMakerTests` and the other suites of `FerryTests/BackupTests.swift`.
- `make ios-test ONLY=FerryUITests/BackupFlowTests`. Its last test is over the real core: a backup, a wiped app, a
  restore, and a first run between two folders that differ.
- `-FerrySettings backup` and `-FerrySheet restore` open the screens. `-FerryPreviewCore YES` has a sample backup;
  its passphrase is in `PreviewBackup.samplePassphrase`.
- `-FerryPicks folder|backups` answers for the system's picker, which a test cannot use; `-FerrySyncSeed backup|wiped`
  makes the folders. Debug builds only; `release-check.sh` looks for them.

## Decisions, and why

- **iCloud Drive is a place of its own**, in Ferry's folder there: one tap, open in the background, and there on the
  next phone. The picker is needed for everything else.
- **The place is not a setting.** A bookmark or a location's number means nothing on another device. The two switches
  are settings and travel.
- **After a failed copy Ferry rests an hour.** The core says "due" until a copy works, and a server that is away would
  otherwise be tried each time Ferry is opened.
- **No claim on `.json`.** A backup without a passphrase is opened from inside Ferry, or from its menu in Browse.
- **The passphrase of a restored file is kept** when this device has none: a new phone goes on as the old one did.
- **Settings are two lines, not a list of keys.**
- **The list of what is left is derived.** Only which passwords were missing and which syncs came in is stored.
- **`app.vault_storage_locations` is not restored**: it holds numbers of locations. It is carried over by the names of
  the vaults.
- Web shares' passwords and repositories' tokens are not on the list: this app has no web shares yet, and a repository
  asks for its token when it is cloned.

## What surprised

- The app gives the core its `Documents` folder with a `/` at the end, and every installation has that folder as a
  location. Both were wrong in the core's half and are mended there (`gather.rs`, `look.rs`, `restore.rs`).
- The Keychain outlives the app: Ferry deleted and installed again may open its own backup without asking for the
  passphrase.
- An `accessibilityIdentifier` on a list hides the one of a button under `safeAreaInset` (SPEC §27).

## Not proven

- Nothing here has run on a device: simulators only. Not seen there: a folder chosen in the system's own picker and
  opened again from its bookmark, iCloud Drive, a copy made in a background wake, and the share sheet's file.
- Opening an `.age` file from Files or Mail. The type is declared and the link is handled; no test opens one.
- A real repository cloned from the list, and a copy on a real server.
- The passphrase over the real core in the interface: that round is tested without one, and with one over the stand-in
  and in the core's own tests.

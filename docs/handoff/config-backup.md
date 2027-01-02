# The configuration backup: the core's half

Branch `config-backup`, 2027-01-01. What it does is SPEC §13; how it is built, ARCHITECTURE §9.2
"Backups" and §9.7. The iPhone and iPad screens: [ios-backup.md](ios-backup.md).

## The calls, in order

All are methods of `Core` and asynchronous, unless it says otherwise. Records are plain values.

**Writing a file**

1. `write_backup(destination, BackupOptions { include_secrets, passphrase })`. `destination` is a full
   path. `passphrase` is `None`, `Kept` or `Given { passphrase }`. Any combination is allowed: **secrets
   without a passphrase are not refused** (the owner, 2027-01-01). The app shows one line about it.
2. It returns `BackupWritten`: the path, the size, how many items, `asked_for` (what is not in the file
   and will be asked for, by name) and `fingerprint`.

To share a file, write it to the app's temporary folder, hand it to the system, and delete it. To put it
on a server, write it there first too, and copy it with `queue_import` or `upload`.

**Reading one**

1. `open_backup(path, passphrase)`. With no passphrase the kept one is tried. `backup.passphrase.needed`:
   ask, and call again; `backup.passphrase.wrong`: ask again.
2. `BackupFile.contents()`: `items`, each with a `key`, `kind`, `name`, `detail`, `standing` (`New`,
   `Here`, `Different`, `Unusable { code }`), `suggested` (have it chosen to begin with), `new_name` (its
   own is taken here), `needs` (keys that come with it), `asks`, `must_be_picked`.
3. `BackupFile.restore(keys)`. What the items need comes along without being named. It returns
   `to_pick`, `asked_for` and `sync_ids`. `contents()` can be called again afterwards: everything that
   was brought back is then `Here`.
4. For each of `to_pick`: the system's folder picker, then `pick_location_folder(id, path, bookmark,
   create_folder)`. `create_folder` also makes the folders in it that syncs use. Later the same folders
   are those of `locations()` with `waits_to_be_picked`; `was` says where it was.
5. Ask for what `asked_for` names, with the calls that exist: `update_connection`, the Drive and GitHub
   sign-ins (GitHub finds the account by its login; Drive is given the account's ID), `unlock_vault`.
6. `restored_repositories()`, and for each `clone_restored_repository(id, location_id, parent_path)`, a
   `RepoCloneRun` like any other, or `forget_restored_repository(id)`. With `has_token` false and a
   `user_name`, ask for the token and use `clone_repo`. The list empties itself: one whose address is
   here is gone from it.
7. Syncs come in switched off. `set_sync_enabled` when the person wants them.

`BackupFile` holds the secrets of the file in memory: let go of it when the screen closes (Kotlin: `close()`).

**Copies made by themselves**

1. `keep_backup_passphrase(text)` when it is set up; `None` forgets it; `has_backup_passphrase()`.
   Nothing gives it out again.
2. `backup_status()`, when the app opens and in each background wake: cheap, and reads no secret. `due`
   means: something changed, and the last copy is a day old or there is none.
3. When it is due: `backup_file_name(encrypted)`, `write_backup` with `Kept` to a temporary file, move it
   into the folder, then `note_backup_made(written.fingerprint)`. When it fails, `note_backup_failed(code)`.
4. Only then list the folder and remove what `old_backups(names, 5)` returns.

There is no service in the core that does this by itself. Which folder, whether secrets go in and whether
it is on at all are the app's to keep, as `app.…` settings; they travel in the backup, so read
them as a proposal after a restore.

**Ferry's own folder** (`was` is `Ferry`) is `Here` when the app has added it as a location without a bookmark:
nothing to pick, and the folders in it that syncs use are made by `restore`. So add it before the look. A folder
below it that is a location of its own has `was` = `Ferry/<path>`: the app can pick it by itself.

## Error codes

| Code | Kind | Means |
|---|---|---|
| `backup.passphrase.needed` | Locked | The file is encrypted, and none was given, or the kept one does not fit |
| `backup.passphrase.wrong` | Auth | |
| `backup.passphrase.empty` | Unsupported | |
| `backup.passphrase.none-kept` | Locked | `Kept`, and there is none |
| `backup.passphrase.too-costly` | Unsupported | Checking it would take more than 256 MB of memory |
| `backup.not-a-backup` | Unsupported | |
| `backup.too-new` | Unsupported | Made by a newer Ferry |
| `backup.too-large` | Unsupported | More than 16 MB |
| `backup.damaged` | Corrupt | |
| `backup.path` | Unsupported | `destination` is not a full path |
| `backup.write`, `backup.read` | from the disk | |
| `backup.item.unknown` | NotFound | `restore` was given a key the file does not have |
| `backup.item.unusable` | Unsupported | `restore` was given an item that cannot be used |
| `backup.repository.unknown` | NotFound | |
| `location.folder.picked` | Conflict | The folder does not wait |
| `sync.overlap` | Conflict | Picking this folder would put one folder of a sync inside the other |
| `store.unreachable.folder_not_picked` | Unreachable | From anything that opens the folder. Not retryable. Offer to pick it |

In an item's `standing`: `backup.item.unknown-kind` (something this build does not know),
`backup.item.incomplete`, `backup.item.needs-unusable` (what it needs cannot be used), or the code the
form gives for the same mistake, such as `connection.smb.host.empty` or `sync.schedule.too-often`.

A sync whose folder was not picked ends as `Waiting` with the detail `folder_not_picked`; the background
does not start it.

## Running and testing it

`cargo test --manifest-path core/Cargo.toml -p ferry-backup`, and `-p ferry-ffi backup::`. The test against the
real `age` tool needs it on the path, or `FERRY_AGE=/path/to/age`, and `/usr/bin/expect`; without them it
says that it was skipped. The command line: `ferry config export`, `ferry config import`, `ferry location pick`.

## Decisions, and why

- **The `age` crate**, with its default features off. SPEC §14.5 wants cryptography from a maintained library.
  It brings 45 crates, most of them for translated messages that Ferry does not show.
- **Cost 2^17 when writing** (128 MB for a moment) and not the tool's 2^18, because a copy is written in
  the background of a phone. Up to 2^18 is read.
- **The look is the plan.** Everything that decides whether an item can come in is decided there, so the
  transaction afterwards fails only for the disk or for a change made in the same second.
- **Two syncs are the same when their folders are**, whatever their mode: a second one beside the first
  would work against it.
- **A wrong kept passphrase is reported as "needed"**, not "wrong": nobody typed it.
- **App Lock is not in the file.** It needs a code or a finger set up on the device.
- **A working copy is not restored as a folder.** It comes back by cloning.
- **Left out of a repository:** its schedule, author and message. They are set after cloning.

## Unfinished

- No screen on Android. The Kotlin bindings were not generated on this branch.
- The QR hand-over of SPEC §13.1.
- A folder inside a share of a connection to all shares is not probed when it is restored (the server may
  not be reachable then); it counts as able to do what the connection's kind declares until it is probed.
- Not proven: V-57 (real phones: time, memory, Keychain and Keystore) and V-58 (a Google sign-in used by another
  kind of device).
- On the branch `daemon`, `ferry config` exists too, with other actions. Here the command is its own file
  with `export` and `import`; the merge is two lines in its `actions` and the two functions. There, what comes in has to go
  into `ferry.toml` as well.

## What surprised

- An empty path of a device location is the top of the disk to everything that joins paths. Hence the
  root that cannot exist (SPEC §27).
- The secret store and the database cannot change together. Hence the note of the names, written first.
- A vault and the location of its inside name each other, so the foreign keys are checked at the end of
  the transaction (`PRAGMA defer_foreign_keys`).
- Not from this work, seen once in the full run: `ferry-git`'s `nothing_is_lost_whatever_happens` failed with
  `git.busy` on a `shallow.lock` (seed 1798862480136753). The same seed then passed, so it is a matter of
  timing. Read in the code, not proven: a run killed during a fetch leaves that lock, and by SPEC §11.2 it is
  only removed after an hour, while the test expects the next Sync to go through.

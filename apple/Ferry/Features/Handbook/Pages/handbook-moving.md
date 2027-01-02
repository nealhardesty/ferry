# Backup, and moving to another phone

*One small file brings your setup back, here or on a new phone.*

Settings › Backup makes a copy of how Ferry is set up: connections, locations, vaults, syncs, favorites, repositories and settings. Your files are not in it, and neither is what was synced before.

## Setting it up

1. Open Settings › Backup.
2. Choose where the copies go: iCloud Drive, any folder in Files, or one of Ferry's own locations, such as a server.
3. Type a passphrase twice, or turn off **Protect with a Passphrase**.
4. Tap **Back Up Now**.

From then on Ferry makes a new copy by itself after a change, at most once a day, and keeps the last five. If the folder is away, Ferry says so on that screen and tries again later.

> **Note:** A folder in Ferry's own storage goes when Ferry is deleted. A folder chosen in Files can only be reached while Ferry is open, so copies are made then.

## Passwords and the passphrase

| Include Passwords | Protect with a Passphrase | What the file is |
|---|---|---|
| On | On | Brings everything back. Nobody can open it without the passphrase |
| On | Off | Brings everything back. Anyone who can open the file can use the passwords in it |
| Off | On | Passwords are asked for afterwards, and nobody sees your server names |
| Off | Off | Passwords are asked for afterwards. Names and addresses can be read |

Without the passphrase nobody can open the file, you included. Keep it in your password manager. The file is encrypted in the `age` format, which the standard `age` tool can also open.

**Share a Copy…** hands one file to another app, and leaves no copy behind in Ferry.

## Restoring

Tap **Restore from a Backup** on the first screen of a new Ferry, or in Settings › Backup, and choose the file. Opening a file that ends in `.age` in Ferry does the same. For a backup on a server, add the server first, then touch and hold the file in Browse and choose **Restore from This Backup**.

Ferry shows what the file holds before it does anything. What is here already stays as it is.

## What is left to do

| Item | After restoring |
|---|---|
| Folders on the device | Choose each one again. iOS gives no app another's folders |
| Passwords and sign-ins | Asked for only if they were not in the file |
| Repositories | Tap Clone |
| Syncs | Switched off until you turn them on. The first run deletes nothing in either folder |

The list stays in Settings › Backup until it is empty.

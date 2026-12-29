**A first version to try, not a finished app.** Ferry keeps a folder on your phone and a folder
somewhere else the same.

### What works

- Browse the files on your phone and on a Windows or NAS share (SMB).
- Sync a folder on the phone with a folder on a share: two-way, a mirror, or add only.
- Deleted files go to a trash folder first. A first run never deletes anything, and Ferry asks before a
  run that looks risky.
- WebDAV, Nextcloud and S3 can be added, but nobody has tried them on Android yet.

### What does not exist yet

- **It syncs only while Ferry is open.** There is no schedule and nothing runs in the background.
- Files open in other apps; Ferry shows and edits none itself. You cannot copy or move files in Browse.
- No vaults, no Google Drive, no screen for files changed in both folders, no trash screen.
- No tablet layout: it runs on a tablet with the phone's screens.

### Before you start

- Android 12 or later, on a 64-bit phone.
- Try it on a folder you have another copy of.
- Ferry asks for All Files Access, to reach your folders, and on Android 17 to connect to devices on
  your network.

### Install and update

1. On the phone, download the `.apk` file below and open it.
2. Android asks whether your browser may install apps. Allow it, go back and tap Install. Play Protect
   may say it does not know the app.
3. To update, install a newer one the same way, over this one. Your syncs and settings stay. Do not
   uninstall first: that removes them, and with them every folder you chose to hide from other apps.

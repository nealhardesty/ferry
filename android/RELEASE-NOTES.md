**Ferry 0.7.0 for Android: a first version to try, not a finished app.** Ferry keeps a folder on your phone and a folder
somewhere else the same.

### What works

- Browse the files on your phone and on a Windows or NAS share (SMB): copy, move, rename, delete, make
  folders, search, and share files to and from other apps.
- Sync a folder on the phone with a folder on a share: two-way, a mirror, or add only.
- **It syncs while Ferry is closed:** on a schedule, and when a file changes on the phone. Android decides
  the exact moment, so "every 15 minutes" can be much later while the phone lies unused. Ferry asks once for the two
  permissions this needs.
- What a sync removes goes to a trash folder first, and you can put it back. A first run never deletes
  anything. **Delete in Browse is permanent**, and Ferry says so before it does it.
  Ferry asks before a run that looks risky, with a notification when it is closed.
- See images, PDFs and texts, and play sound and video without downloading the file first.
- Files changed in both folders, problems, and folders you do not want synced each have a screen.
- Encrypted vaults, in the format Cryptomator uses. Nobody outside has checked Ferry's encryption: keep a
  second copy.
- Settings > Acknowledgments lists the work of others in Ferry, each with its license.
- WebDAV, Nextcloud and S3 can be added, but nobody has tried them on Android yet.

### What does not exist yet

- No editor: texts are only shown. Office documents and archives open in other apps.
- No Google Drive.
- No tablet layout: it runs on a tablet with the phone's screens.
- Tried only in emulators with Android 12 and Android 17, never on a real phone.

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

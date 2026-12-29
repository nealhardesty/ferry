**Ferry 0.9.0 for Android: a first version to try, not a finished app.** Ferry keeps a folder on your phone and a folder
somewhere else the same.

### New in 0.9.0

- **A sidebar on an unfolded phone and on a tablet:** locations, favorites, recent files and folders, every
  sync with its Run or Stop button, New Sync and Settings. Folding or turning the phone keeps your place and
  what you had typed.
- **Fixed: a file could be lost.** In a sync that keeps no trash, choosing one version of a conflict deleted
  the other for good, without asking. Ferry now asks first.
- A sync's own `.sync-trash` folder is no longer listed among your files.
- Text and links shared to Ferry are saved as files.
- A file that is not on this device opens from where it is kept.
- A damaged file in a vault offers only what can work, and says why it does not open.
- A running sync counts all of its files, and a problem you settled leaves the screen.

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
- **Git repositories.** Clone one from an address, or add one that is in a folder already. One Sync button
  commits, brings what is new and sends what is yours; it never replaces anything on the server by force. See
  changes line by line, commit, look at the history, make and switch branches, discard a change and put it back.
  If you and somebody else changed the same lines, your work can go to a new branch. A repository can sync by
  itself while Ferry is closed.
- **GitHub:** sign in with a code or a token, clone from a list of your repositories, and read and open pull
  requests. **Nobody has used these screens yet:** only the part beneath them was tested, against a stand-in.
- Settings > Acknowledgments lists the work of others in Ferry, each with its license.
- WebDAV, Nextcloud and S3 can be added, but nobody has tried them on Android yet.

### What does not exist yet

- No editor: texts are only shown. Office documents and archives open in other apps.
- Google Drive can be added, with a Google client ID of your own. Nobody has tried it with Google yet.
- No two folders side by side.
- Sometimes a very short sync goes on saying "Syncing" after it has ended. Nothing is wrong with the sync;
  opening Ferry again shows its real state. The next version mends it.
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

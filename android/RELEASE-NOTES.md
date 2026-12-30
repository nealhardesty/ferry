**Ferry 0.10.0 for Android: a first version to try, not a finished app.** Ferry keeps a folder on your phone and a folder
somewhere else the same.

### New in 0.10.0

- **Two panes, each a whole Ferry,** side by side or one above the other, on a phone too. Each has its own files,
  viewers, players and Back. Copy, move or drag from one to the other, or play two videos at once. You choose the
  arrangement from the line between them, once for upright and once for sideways.
- **Git repositories, GitHub and Google Drive.** What each can do, and what nobody has tried yet, is below.
- **Sort a folder** by name, date, size or kind, from the folder's menu.
- **Change a connection, or sign in again,** without making it and its syncs anew. When a password has changed while
  Ferry was closed, a notification leads to the sign-in.
- **Fixed: Ferry used the battery for nothing** while another app wrote many files into a synced folder. It woke
  several times a second; now it waits half a minute between looks.
- **Fixed: on a wide screen, a tap on an empty place in a card closed it,** with what you had typed.
- Fixed: a server that opens its share but cannot list its shares was refused.
- Fixed: a very short sync could go on saying "Syncing" after it had ended.

### What works

- Browse the files on your phone, on a Windows or NAS share (SMB), over WebDAV and on S3: copy, move, rename, delete, make
  folders, search, and share files to and from other apps.
- Sync a folder on the phone with a folder on any of them: two-way, a mirror, or add only. WebDAV and S3 were tried
  against test servers only, not against Nextcloud or a real S3 provider.
- **It syncs while Ferry is closed:** on a schedule, and when a file changes on the phone. Android decides
  the exact moment, so "every 15 minutes" can be much later while the phone lies unused. A file that another app
  writes over in place is not reported by Android, and waits for the next regular look. Ferry asks once for the two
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
- **Google Drive,** with a Google client ID of your own; Ferry leads you through making one. **Nobody has used it with
  Google itself yet:** it was tested against a stand-in.
- Settings > Acknowledgments lists the work of others in Ferry, each with its license.

### What does not exist yet

- No editor: texts are only shown. Office documents and archives open in other apps.
- No thumbnails, and no way from one picture to the next without going back to the list.
- Nothing locks Ferry: whoever holds your unlocked phone can open it.
- Files can be dragged between Ferry's panes, not out to other apps.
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

**Ferry 0.14.0 for Android: a first version to try, not a finished app.** Ferry keeps a folder on your phone and a folder
somewhere else the same.

### New in 0.14.0

- **Edit text files in Ferry:** colors for 16 languages, line numbers, find and replace, undo, and a row of extra keys. Files
  keep their encoding and line endings. What you typed and did not save is there after Ferry was closed; for a file in a
  vault it is kept in memory only. Nothing is saved over a file that somebody else changed: Ferry asks. Files over 5 MB
  are read page by page. Notes on a PDF open beside it.
- **Files:** paste from other apps, add from Photos, swipe a row to delete, move or rename it, and search everywhere. Recent
  folders and favorites are on the first screen and where you choose a folder. A copy can be paused, says what failed, and tries
  that again. Files shared to Ferry wait until you choose a place for them.
- **Syncs:** the preview says why each file would change, and can be filtered. Leave one file out from its menu, and take that
  back. A sync that waits for a vault has Unlock and Sync. Every option can be set before the first run. A folder can be
  hidden from other apps later, or shown to them.
- **Servers:** a start folder inside an S3 bucket, a question before a password goes over plain HTTP, and a button for
  Tailscale wherever it is what is missing.
- **Git:** pull requests are laid out for reading, and a staged change can be discarded.
- **Right click with a mouse, more keys,** and a list of the syncs that run now, in every folder.
- **Other apps, such as Tasker, can do more:** lock a vault, ask you to unlock one, show a favorite folder and save files there. **The
  switch is off again and has a new key,** since you had allowed less before. Set it up again in Settings.
- **Fixed: a sync could lose the version that it replaced.** On S3, when the connection broke just as a file was being
  replaced, the old version was missing from the trash as well. If both sides had been edited, that could be the only
  copy of an edit. It was in every version with S3. Now the old version stays in the trash unless it is certain
  that nothing was replaced.
- **Fixed: a sync could delete files after its server or folder was changed to another one.** It went on with what it
  remembered of the old place, and took what was missing at the new one for deleted. Those files went to the trash. Now
  such a sync begins anew: its first run deletes nothing, and shows you its plan.
- **Fixed: a vault stayed open for whoever took the phone** when a sync had opened it with the password Ferry keeps for
  that. Such a vault is now locked for everybody until you open it. Opening its folder opened it too, and Lock did not
  always hold.
- **Fixed: Browse could stay out of reach.** When Ferry was last left in Recents or Syncs, it opened there again, and
  Browse led only back to it.
- **Fixed: Android could close Ferry when you took out a card or drive during a copy,** and whatever else Ferry was doing
  stopped with it.
- **Fixed: a notification that a sync waits for a vault could come without its Unlock button,** when the vault had been open before.
- **Fixed: the shortcuts on Ferry's icon opened nothing.**
- Fixed: another app could send Ferry to one of its screens. Now only a link can.
- Known: a sync that runs when files change can start again after Stop. Ferry offers Turn Off beside it.
- Known: a folder that you hide or show asks once to approve its sync, with nothing in the list.
- Known, and in 0.13.0 too: a sync that is cut off can, very rarely, leave a file out of a folder where it belongs. We
  saw it in 2 of about 34,500 made-up syncs on a computer, each with many edits and cuts. What was in the file was never
  lost: it was still in place elsewhere, in a conflict copy or in the trash.
- Tried in emulators only. Nobody has used the editor with TalkBack or with a Japanese or Chinese keyboard.

### New in 0.13.0

- **A PDF reader for whole books:** contents with chapters, four papers and an automatic one, a line through the
  document, pages that turn at a tap on the edge or move on by themselves, and the time left. Select words, see them as plain
  text, have them read aloud with the screen off, and save or print some of the pages. Recents begins with what you are
  reading. Search, text and reading aloud need Android 15, or Google's system update on Android 12 to 14.
- **SD cards and USB drives** appear when you put them in. Ferry copies to and from them, and does not sync them yet.
- **Servers on your network are found** when you add a location, and a WebDAV server's own certificate can be trusted.
- **Tree and Slideshow** views of a folder.
- **Other apps, such as Tasker, can start a sync,** once you allow it in Settings. They can never delete anything or answer
  a question of Ferry's. The app's icon has shortcuts, and folders and syncs have links.
- **Settings as on the iPhone, and Help** with 18 pages that can be searched.
- **A conflict has its own screen,** with both versions side by side, and texts line by line.
- **Welcome** on a fresh install, and **Diagnostics:** what Ferry did while it was closed, why Android stopped it, a self-test,
  the log, and a report that you read before you share it.
- **Keyboard shortcuts,** listed with Meta and the slash; a short buzz and a spoken line when a sync or a copy ends.
- **Fixed: Ferry kept the name of the last folder you had open on the phone, a folder in a vault too,** readable in its own
  storage after the vault locked. Nothing in a vault is written down any more, and what was goes when you open Ferry.
- Fixed: a copy that failed was easily missed. It is now said at the foot of the screen until you look.
- Fixed: a sync that waited for a vault, and is to run when Ferry opens, goes on when you unlock the vault.
- Tried in emulators only. Nobody has tried a real card, listened to a document read aloud, or used Ferry with TalkBack.

### New in 0.12.0

- **The path to a folder** is under its title: tap a part to go there, press and hold to copy all of it.
- **When a server cannot be reached,** the folder says that it shows what was there last time, and offers Try Again.
- Under a folder's files: how many there are, how many are hidden, and the room left.
- **Add Files,** in a folder's menu and in an empty folder. A place you cannot write to no longer offers what would fail.
- Fixed: the line between two panes ran ahead of a quick finger and trailed behind a slow one.

### New in 0.11.0

- **Fixed: an open file from a vault stayed readable after the vault locked,** and a vault whose password Ferry kept
  could be opened by anybody holding the unlocked phone. A kept password now opens it by your fingerprint or face only.
  If a vault is to open for syncs while Ferry is closed, switch that on again in the vault's settings.
- **App Lock:** your fingerprint, your face, the phone's screen lock or a PIN of Ferry's own opens Ferry.
- **A PDF reader:** four page layouts, zoom, bookmarks, dark pages, and the page you were at. Search, links and
  protected PDFs need Android 15, or Google's system update on Android 12 to 14.
- **Sync a folder in one tap** from its menu. See what a sync would do before it does it, and what each run did.
- **Every option of a sync,** also after it is made: several folders, its direction, named Wi-Fi networks, Tailscale,
  Battery Saver, large files, and when to ask before many files go.
- **Thumbnails, icons in three sizes, and a swipe to the next file.**
- Get Info, Duplicate, new text files, and zips: make one, extract one, or look into it as into a folder.
- Drag files out to another app.
- A large copy on mobile data asks first.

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
- See images, texts, and Markdown and HTML as pages, and play sound and video without downloading the file first. An
  HTML file runs no scripts and loads nothing from the internet until you allow it, for that file, that time. Scripts
  can also use the internet: Ferry cannot hold one back, so allowing scripts allows both.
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

- Office documents open in other apps. A computer over SSH comes next.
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

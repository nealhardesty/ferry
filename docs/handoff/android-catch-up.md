# Handoff: what Android lacked on 2027-01-01

The owner, 2027-01-01: "I'd like everything the mac has caught up on the android side. verify." So the Swift code was read
again, screen by screen, and each thing looked for in the Kotlin code, at `62c24c0`. [android-parity.md](android-parity.md)
was not trusted for it, and was wrong in places. **No large screen was missing but the text editor;** what follows is smaller. It was
read, not run. Each row is checked again in the code by whoever builds it, and says so here if it was not so.

State: *open*, *done* with the date, or why it stays.

**Mended at once, in 0.13.0:** the folder last shown was written to Ferry's own storage, a vault's folders too (SPEC §10.5);
a copy that failed was said nowhere on a phone; syncs that run when Ferry opens and waited for a vault did not go on
when it was unlocked; a copy in or out of a vault could read "0 items".

## A. The text editor (rank 24): done 2027-01-02, [android-editor.md](android-editor.md)

What iPhone and iPad do is in SPEC §22.2, §9.3, §10.5, §22.7, §22.8 and `apple/Ferry/Features/Editor/`. With it come: New File opens it, Edit in a
file's menu, files over 1 MB in pages, Notes Beside It (§22.10), SVG with its source, more kinds of text shown in Ferry, and Help's lines.

## B. Files: done 2027-01-02, [files-catch-up.md](files-catch-up.md)

| What iPhone and iPad have | State |
|---|---|
| Paste files, pictures and text from other apps, by menu and key | Done 2027-01-02 |
| Add from Photos | Done 2027-01-02 |
| The folder on screen: Add to Favorites, Remove Location in its own menu | Done 2027-01-02 |
| Favorites on the home list: remove, put in order. Recent Folders there. Dropping on its rows | Done 2027-01-02 |
| A phone opens where it was left | Done 2027-01-02 |
| A swipe on a row: Delete, Move, Rename | Done 2027-01-02 |
| One item selected: Rename, Duplicate, Get Info, its syncs; Select None | Done 2027-01-02 |
| Why an action is off: damaged, or a shared drive that only copies | Done 2027-01-02 |
| Get Info: the room of a share, where the item is, and Get Info in the viewer | Done 2027-01-02 |
| The name sheet: a name that is taken or not allowed is said while typing, a free one is suggested, and what was typed stays when it fails | Done 2027-01-02 |
| Row marks: syncing now, a vault; what is not on this device is dimmed in lists and icons | Done 2027-01-02 |
| A delete that cannot be queued says so. Today `quietly` swallows it, and failures of Pause, Continue and Stop | Done 2027-01-02 |
| Destination: opens where the selection is, recent folders, "here" is off where it makes no sense, a locked vault can be unlocked | Done 2027-01-02 |
| Search: here or everywhere, hidden files, a hit's whole menu with Show in Folder, the count, Stop, "part could not be searched", a damaged file | Done 2027-01-02 |
| Transfers: Pause, cancel a paused one, details with each failed file and Try Again, remove one, a question can wait, the list can always be opened, uploads and downloads in their own words | Done 2027-01-02 |
| Shared to Ferry: kept until a place is chosen and if the copy fails, asked before it is thrown away, the last place remembered, several texts or links | Done 2027-01-02 |
| A video does not start by itself but in a slideshow; picture in picture; a GIF can be stopped, and lies still where animations are off; a double tap zooms where the finger is; how far a file is fetched | Done 2027-01-02 |

## C. Syncs and vaults

In [syncs-catch-up.md](syncs-catch-up.md).

| What iPhone and iPad have | State |
|---|---|
| The preview of changes: counts and bytes for each folder, a reason and the size for each file, filters, Show More, progress and the result in place | Done 2027-01-02 |
| Don't Sync This: which sync when several hold it, remove the copies or keep them, what is special said first, then Undo. Not Synced: whether copies were kept, and removing them later; "still not synced" | Done 2027-01-02 |
| A sync that waits for a vault: Unlock and Sync on its row, in its menu and on its screen, with the vault's name | Done 2027-01-02 |
| Every option before the first run | Done 2027-01-02 |
| A folder moved between seen and hidden from other apps; a hidden folder for a sync that exists | Done 2027-01-02 |
| Syncs put in order; on a row whether it runs in the background, when next, when again, conflicts; overdue since when; counts beside Trash and Not Synced | Done 2027-01-02 |
| A run by folder while it goes, its attempts, its conflicts | Done 2027-01-02 |
| "Mirror to this phone…" on a folder elsewhere; "Turn On and Sync" | Done 2027-01-02 |
| Ctrl R in a folder runs every sync that is on, not the first | Done 2027-01-02 |
| Choosing a schedule keeps others the sync has. Android can make one only, so nothing is lost today | Done 2027-01-02 |
| Limits of size, deletions and days: any value | Done 2027-01-02 |
| New Vault: how strong the password is, the cipher, lock after, the top of a location, what to keep in mind at the end | Done 2027-01-02 |
| A vault's own screen: state, Lock and Unlock, Open, Rename, Remove, its identifier. Add Existing Vault. A vault in Ferry already offers Open | Done 2027-01-02 |
| Vault errors: which server, Sign In, a kept password that no longer fits | Done 2027-01-02 |

## D. Servers, Git, and the app itself

In [app-catch-up.md](app-catch-up.md).

| What iPhone and iPad have | State |
|---|---|
| Open Tailscale from what waits for it | Done 2027-01-02 |
| S3: the prefix, and the bucket in the host's name or not | Done 2027-01-02 |
| A question before a password goes over plain HTTP; SMB with no share yet can be tested | Done 2027-01-02 |
| The Google client ID from a QR code | Done without a scanner: the phone's own camera reads the code and opens the link (SPEC §8.5) |
| Git: Markdown in pull requests, the base branch from a list, Discard for a staged file, whose name and email stand in the settings, Help, Sign In Again beside a list that failed; the device's name of Settings in a new branch | Done 2027-01-02 |
| Automation: lock or unlock one vault, open a folder, save files to a favorite, a sentence for the state. Never more than SPEC §5.3 and §21 allow | Done 2027-01-02 |
| A right click opens the menu of a file, an icon, a tree row | Done 2027-01-02 |
| Keys: Paste, Refresh, Transfers; Browse, Syncs, Recents on a phone with a keyboard | Done 2027-01-02 |
| Tree as the default view | Done 2027-01-02 |
| The notice of a locked vault has Unlock; a first run and a changed sync are explained; a repository's notice says conflict or error | Done 2027-01-02 |
| About: build and commit, a test build, and that the vault code is not audited | Done 2027-01-02 |
| Diagnostics: the last start. Notifications: its page of Help. The PIN's dots shake | Done 2027-01-02 |
| The strip of a running sync at every depth of a folder, and a list of several with Stop | Done 2027-01-02 |
| Several windows | Open, last: each needs its own stacks, keys and memory |

## Not owed

- The number on the app's icon: an Android launcher shows a dot or a number from the notifications, and apps cannot set it.
- "Show Vaults' Encrypted Files": Android hides those folders in the core, and they can be reached where they are.
- What [android-parity.md](android-parity.md), "What can only be on one platform", lists.

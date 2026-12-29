# What the status icons mean

*Every status icon on a file and every status of a sync.*

Each status icon has a symbol and a spoken label. None relies on color alone.

## Status icons on a file

A file or folder inside a sync shows one of these in Browse.

| Status | Meaning |
|---|---|
| Synced | The same as in the sync's other folder as of the last run |
| Waiting to upload, waiting to download | Changed, not yet synced |
| Conflict | Has a conflict that is not resolved. It is listed under Conflicts |
| Not on this device | Not synced to this device, shown dimmed where it would be. Opening it opens the original |
| Kept, not syncing | Not synced any more, with the copy kept |
| Skipped | The sync cannot copy it. The reason is under Problems |

A file in iCloud Drive shows iCloud's own state as well: in iCloud and not downloaded, downloading, uploading, or upload failed.

> **Note:** Git's status icons, for changed, new and conflicted files inside a repository, are not available yet.

## A damaged file

A file in a vault that was cut short, usually by a sync service or another program interrupted while writing it, is listed with a warning triangle and the word **Damaged** where its size would be.

- It cannot be opened, copied, moved, shared or compressed, because there is nothing whole to read.
- It can be renamed or deleted. Get Info says what it is.
- A sync leaves it alone in both folders and lists it under Problems, so a good copy somewhere else is neither deleted nor replaced.
- One damaged file does not stop the rest of its folder from being listed.

## Favorites

A favorite is a folder or a file you want one tap away. Long-press it and choose **Add to Favorites**; a folder can also be added from its own menu while you are in it.

- Favorites are listed at the top of Browse on iPhone and under your locations in the sidebar on iPad, with the name of the location each is in. Drag to put them in order.
- Swipe one to remove it, or choose **Remove from Favorites** on the item. Removing a favorite never touches the file.
- Files dropped on a favorite folder are copied or moved into it.
- Only the top of a vault can be a favorite, so that no name from inside a vault is kept on the device.
- Removing a location removes the favorites in it.

## The status of a sync

A sync shows one of these, and never a bare failure for something that is only waiting.

| Status | Meaning |
|---|---|
| Not run yet | It has no run so far. Its first run deletes nothing, and asks only if files are different in the two folders |
| Up to date | The last run finished and nothing has been reported since |
| Syncing | A run is in progress |
| Done, with problems | Finished, with conflicts to resolve or with files it could not copy listed under Problems |
| Waiting | Something it needs is missing, and the status names it. See below |
| Needs approval | The run stopped before changing anything. **Review** shows its changes |
| Due | A scheduled run's time has come. It runs at the next chance |
| Overdue | A scheduled run has not happened yet. The status says why when Ferry knows, and **Sync Now** runs it |
| Stopped | You stopped the run. What it had copied is kept, and the next run continues from there |
| Could not run | The run could not go on: sign-in rejected, no room left, or an error inside Ferry. The reason is on the sync's screen |
| Off | The sync is switched off and never runs |

### What a sync waits for

| It says | And runs when |
|---|---|
| Waiting for a network, for Wi-Fi, or for one of its Wi-Fi networks | The device is on a network the sync's conditions allow |
| Waiting for power | The device is charging |
| Waiting for Tailscale | Tailscale is connected |
| Waiting for Low Power Mode to end | Low Power Mode is off |
| Waiting for the server to answer | The server can be reached again |
| Waiting for “Papers” to be unlocked | You unlock that vault. Unlock is on the row |
| Waiting for a vault to be unlocked without skipping | The vault is locked and then unlocked in the usual way. See the Vaults page, under files that cannot be read |
| Waiting for Ferry to be opened | You open Ferry. One of its folders cannot be reached while Ferry is closed |

Waiting is not a fault, and nothing was changed. The conditions say when a sync starts by itself: one that is waiting for Wi-Fi, power, Tailscale or Low Power Mode can still be started by hand, because Sync Now needs only a network.

### How a sync starts

Every sync also has a small label, so it is never a surprise when it runs.

| Label | Meaning |
|---|---|
| Syncs in background | It has a schedule, runs when files change, or runs from Shortcuts, and all its folders can be reached while Ferry is closed |
| Syncs when open | It runs while Ferry is open: each time you open Ferry, or on its schedule if one of its folders cannot be reached while Ferry is closed |
| Runs when you start it | It runs only when you choose Sync Now. Edit the sync to give it a schedule |

The page Syncing while Ferry is closed has the rest.

## The status of a location

- A lock on a vault means it is locked. Tap it to unlock.
- **Can't reach it** beside a location means its server cannot be reached right now. Ferry shows what was there last time and tries again when it can.
- **Needs sign-in** means the sign-in was refused. Open the connection and sign in again.
- **Needs to be chosen again** means iOS has taken back the permission for a folder from Files. Choose the folder again; nothing in it was changed.

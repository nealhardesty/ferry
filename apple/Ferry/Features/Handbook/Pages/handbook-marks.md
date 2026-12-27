# What the marks mean

*Every mark on a file and every status of a sync.*

Each mark has a symbol and a spoken label. None relies on colour alone.

## Marks on a file

A file or folder inside a sync carries one of these in Browse.

| Mark | Meaning |
|---|---|
| Synced | Matches the other side as of the last run |
| Waiting to upload, waiting to download | Changed, not yet synced |
| Conflict | Has an open conflict. It is waiting under Conflicts |
| Not on this device | Left out of this device, shown dimmed in its place. Opening it goes to the source |
| Kept, not syncing | Left out, with the copy kept |
| Skipped | Sync cannot carry it across. The reason is under Issues |

A file in iCloud Drive shows iCloud's own state as well: in iCloud and not downloaded, downloading, uploading, or upload failed.

> **Note:** Git's marks, for changed, new and conflicted files inside a repository, arrive in a later build.

## A damaged file

A file in a vault that was cut short, usually by a sync service or another program interrupted while writing it, is listed with a warning triangle and the word **Damaged** where its size would be.

- It cannot be opened, copied, moved, shared or compressed, because there is nothing whole to read.
- It can be renamed or deleted. Get Info says what it is.
- A sync leaves it alone on both sides and lists it under Issues, so a good copy somewhere else is neither deleted nor replaced.
- One damaged file does not stop the rest of its folder from being listed.

## Favourites

A favourite is a folder or a file you want one tap away. Long-press it and choose **Add to Favourites**; a folder can also be added from its own menu while you are in it.

- Favourites are listed at the top of Browse, with the name of the location each is in. Drag to put them in order.
- Swipe one to remove it, or choose **Remove from Favourites** on the item. Removing a favourite never touches the file.
- Files dropped on a favourite folder are copied or moved into it.
- Only the top of a vault can be a favourite, so that no name from inside a vault is kept on the device.
- Removing a location removes the favourites in it.

## The status of a sync

A sync shows one of these, and never a bare failure for something that is only waiting.

| Status | Meaning |
|---|---|
| Not run yet | It has no run so far. Its first run deletes nothing, and asks only if the two folders disagree |
| Up to date | The last run finished and nothing has been reported since |
| Syncing | A run is in progress |
| Done with issues | Finished, with conflicts to decide or with skipped or failed files listed under Issues |
| Waiting | Something it needs is missing, and the status names it. See below |
| Needs approval | The run stopped before changing anything. Its plan is ready to review |
| Cancelled | You stopped the run. What it had copied is kept, and the next run carries on |
| Could not run | The run could not go on: sign-in rejected, store full, or an error inside Ferry. The reason is on the sync's screen |
| Off | The sync is switched off and never runs |

### What a sync waits for

| It says | And runs when |
|---|---|
| Waiting for a network, for Wi-Fi, or for one of its Wi-Fi networks | The device is on a network the sync's conditions allow |
| Waiting for power | The device is charging |
| Waiting for Tailscale | Tailscale is connected |
| Waiting for Low Power Mode to end | Low Power Mode is off |
| Waiting for the server to answer | The other side can be reached again |
| Waiting for “Papers” to be unlocked | You unlock that vault. Unlock is on the row |
| Waiting for a vault to be unlocked normally | The vault is unlocked in the ordinary way. See the Vaults page, under entries that cannot be read |

Waiting is not a fault, and nothing was changed. The conditions decide when a sync starts by itself: one that is waiting for Wi-Fi, power, Tailscale or Low Power Mode can still be started by hand, because Run Now needs only a network.

### How a sync starts

Every sync also carries a small label, so it is never a surprise when it runs.

| Label | Meaning |
|---|---|
| Syncs when open | It runs each time you open Ferry |
| Runs when you start it | It runs only when you choose Run Now |
| Runs on a schedule | It has a schedule, which only the command-line tool can set today. It runs when it falls due while Ferry is open |

> **Note:** This build does not sync while Ferry is closed. Syncing in the background, and the Overdue status that goes with it, arrive in a later build.

## Marks on a location

- A lock on a vault means it is locked. Tap it to unlock.
- **Can't reach it** beside a location means its server cannot be reached right now. Ferry shows what was there last time and tries again when it can.
- **Needs sign-in** means the sign-in was refused. Open the connection and sign in again.
- **Needs to be chosen again** means iOS has taken back the permission for a picked folder. Choose the folder again; nothing in it was changed.

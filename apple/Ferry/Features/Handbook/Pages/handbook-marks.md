# What the marks mean

*Every mark on a file and every status of a sync.*

> **Note:** Syncs arrive in a later build, and their marks with them. This page describes how they will read.

Each mark has a symbol and a spoken label. None relies on colour alone.

## Marks on a file

| Mark | Meaning |
|---|---|
| Synced | Matches the other side as of the last run |
| Waiting to upload, waiting to download | Changed, not yet synced |
| Conflict | Has an open conflict |
| Not on this device | Left out of this device, shown in its place. Opening it goes to the source |
| Kept, not syncing | Left out, with the copy kept |
| Skipped | Sync cannot handle it. The reason is under Issues |
| In iCloud, uploading, upload failed | iCloud's own state |
| Changed, new, conflicted | Git's state, inside a repository |

## The status of a sync

A sync shows one of these, and never a bare failure for something that is only waiting.

| Status | Meaning |
|---|---|
| Up to date | The last run finished and nothing has been reported since |
| Syncing | A run is in progress |
| Done with issues | Finished, with skipped or failed files listed under Issues |
| Waiting | A condition is not met, and it is named: Wi-Fi, power, Tailscale, the server, a locked vault |
| Needs approval | A guard stopped the run. The plan is ready to review |
| Overdue | A scheduled run has not been given time by the system. Shown with Run Now |
| Failed | The run could not go on: sign-in rejected, store full, or an error inside Ferry |

Every sync also carries a small label, "Syncs in background" or "Syncs when open", so the difference is never a surprise.

## Marks on a location

- A lock on a vault means it is locked. Tap it to unlock.
- A connection that cannot be reached right now is shown as waiting. Ferry tries again when it can.
- A connection whose sign-in was refused asks you to sign in again.

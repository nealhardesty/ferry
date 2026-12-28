# Choosing what not to sync

*Filters, Don't Sync This, and the files shown as Not on this device.*

A new sync covers everything under its folders. There are two ways to make it skip things, and they are different tools.

## Filters

A filter is a name or a pattern, written as in a `.gitignore` file. Filters come from three sources, in order: Ferry's own short list, the sync's filter text, and a `.ferryignore` file at the top of the sync's first folder.

- Ferry always skips system litter such as `.DS_Store` and `Thumbs.db`, and its own working files.
- Hidden files are synced unless you filter them.
- `.git` folders are skipped unless you switch on **Sync .git Folders**.
- **Skip Large Files** skips anything over a size you choose.
- A file that a filter matches is left alone in both folders. It is never deleted.

The sync's own filters, one to a line, are under Options when you make or edit a sync. `*.tmp` skips every file ending in `.tmp`; `Drafts/` skips a folder.

> **Note:** A limit by date, and a smaller size limit for mobile data, are not available yet.

## Don't Sync This

Filters skip by name. **Don't Sync This** skips one particular file or folder, chosen by hand: all of a drive on the phone, except `movies/`.

Long-press a file or folder that is inside a sync and choose **Don't Sync This**. If more than one sync includes it, you choose which. When copies have already been made, Ferry asks one question: remove them, or keep them. The button says how much space removing would free.

- **Remove the Copies.** Each copy is first checked against the original. A copy holding changes that were never synced is kept, and Ferry says which. The rest are deleted outright and not moved to trash, because the point is the space.
- **Keep the Copies.** They stay where they are and stop updating. Browse shows them as Kept, not syncing.

Nothing ever happens to the item in the sync's first folder, now or later.

A sync's screen lists what it skips under **Not Synced**, and says whether each is not synced anywhere or not synced by one folder. **Sync This Again**, there or on the item in Browse, brings it back on the next run as on a first run: what is there is matched, the rest is copied, nothing is deleted.

## Not on this device

An item whose copy was removed still appears where it would be when you browse the folder in Ferry, dimmed, with the status Not on this device. Open it and Ferry takes you to the original: a folder goes on browsing at the same path, a file opens from where it really is. You are never told to go and find it somewhere else.

An item shown this way cannot be renamed, moved or deleted here. Its menu offers Open, Get Info and Sync This Again.

Nothing is written to the device for it. The Files app and other apps see only real files.

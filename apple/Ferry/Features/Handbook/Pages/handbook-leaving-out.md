# Choosing what not to sync

*Filters, Don't Sync This, and the files shown as Not on this device.*

A new sync covers everything under its folders. There are two ways to make it skip things, and they are different tools.

## Filters

A filter is a name or a pattern, written as in a `.gitignore` file. Filters come from three sources, in order: Ferry's own short list, the sync's filter text, and the `.syncignore` files in the folders themselves.

- Ferry always skips system litter such as `.DS_Store` and `Thumbs.db`, and its own working files.
- Hidden files are synced unless you filter them.
- `.git` folders are skipped unless you switch on **Sync .git Folders**.
- **Skip Large Files** skips anything over a size you choose.
- A file that a filter matches is left alone in both folders. It is never deleted.

The sync's own filters, one to a line, are under Options when you make or edit a sync. `*.tmp` skips every file ending in `.tmp`; `Drafts/` skips a folder.

A `.syncignore` file is a plain text file of patterns, one to a line. It can be in any folder a sync has, in the first folder or the other one, and is about that folder and what is below it. What it skips is left alone in both. If Ferry finds one it cannot read, it leaves the whole folder alone and says so under **Problems**.

> **Note:** A limit by date, and a smaller size limit for mobile data, are not available yet.

## Don't Sync This: folders

**Don't Sync This** skips one particular folder, chosen by hand: all of a drive on the phone, except `movies/`.

Long-press a folder that is inside a sync and choose **Don't Sync This**. That is all. Ferry puts a small `.syncignore` file in the folder, and from then on nothing in it is synced. Nothing is deleted, and the copies already made stay. A line at the foot of the screen says so, with **Undo**.

- **To sync the folder again, delete that file**, on any device and with any program, or choose **Sync This Again**. The next run matches what is there, copies the rest and deletes nothing.
- **Where you do it matters.** Done in the sync's first folder, it holds for every folder the sync goes to. Done in one of those, it holds for that one.
- **Remove Copies** frees the space, now or later. Each copy is first checked against the original, and one that is not the same is kept. The rest are deleted outright and not moved to trash, because the point is the space.
- If you delete a skipped folder in one place, it stays in the other, still not synced.

Ferry asks something first in two cases. When more than one sync has the folder, you choose between all of them and one. When Ferry may only read the place, no file can be put there, and Ferry offers to remember the folder itself.

When you make a sync, **Skip Folders…** lists the folders inside the first folder, each with a switch. Those you switch off are skipped from the start.

## Don't Sync This: files

A single file is remembered by Ferry, and nothing is put beside it. If more than one sync includes it, you choose which. When copies have already been made, Ferry asks one question: remove them, or keep them. Copies that are kept stay where they are and stop updating.

Nothing ever happens to the item in the sync's first folder, now or later.

## Not Synced

A sync's screen lists what it skips under **Not Synced**: folders with a file in them, and where that file is, then what Ferry remembers itself. **Sync This Again** is there for each.

## Not on this device

An item whose copy was removed still appears where it would be when you browse the folder in Ferry, dimmed, with the status Not on this device. Open it and Ferry takes you to the original: a folder goes on browsing at the same path, a file opens from where it really is. You are never told to go and find it somewhere else.

An item shown this way cannot be renamed, moved or deleted here. Its menu offers Open, Get Info and Sync This Again.

Nothing is written to the device for it. The Files app and other apps see only real files.

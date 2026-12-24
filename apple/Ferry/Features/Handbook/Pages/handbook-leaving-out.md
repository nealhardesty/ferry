# Leaving things out

*Filters, exclusions, and the placeholders that stand in for what stayed ashore.*

A new sync covers everything under its folders. There are two ways to leave things out, and they are different tools.

## Filters

A filter is a pattern that matches names, written as in a `.gitignore` file. Filters come from three places, in order: Ferry's own short list, the sync's filter text, and a `.ferryignore` file at the top of the hub.

- Ferry always leaves out system litter such as `.DS_Store` and `Thumbs.db`, and its own working files.
- Hidden files are included unless you filter them.
- `.git` folders are left out unless you switch on Include .git Folders.
- Skip Large Files leaves out anything over a size you choose.
- A file that becomes filtered is left alone on both sides. It is never deleted.

The sync's own patterns, one to a line, are under Advanced when you make or edit a sync. `*.tmp` leaves out every file ending in `.tmp`; `Drafts/` leaves out a folder.

> **Note:** A limit by date, and a smaller size limit for mobile data, arrive in a later build.

## Exclusions

An exclusion is one particular item, chosen by hand. All of a drive on the phone, except `movies/`.

Long-press a file or folder that is inside a sync and choose **Don't Sync This**. If more than one sync carries it, you choose which. When copies have already been made, Ferry asks one question: remove them, or keep them. The button says how much space removing would free.

- **Remove the Copies.** Each copy is first checked against the original. A copy holding changes that were never synced is kept, and Ferry says which. The rest are deleted outright and not moved to trash, because the point is the space.
- **Keep the Copies.** They stay where they are and stop updating. Browse marks them Kept, Not Syncing.

Nothing ever happens to the item in the sync's first folder, now or later.

A sync's screen lists what it leaves out under **Left Out**, and says whether each is left out everywhere or out of one place. **Include Again** there, or **Sync This Again** on the item in Browse, brings it back on the next run as on a first run: what is there is matched, the rest is copied, nothing is deleted.

## Placeholders

An excluded item whose copy was removed still appears in its usual place when you browse the folder in Ferry, dimmed and marked Not on This Device. Open it and Ferry takes you to the source: a folder carries on browsing at the same path, a file opens from where it really is. You are never told to go and find it somewhere else.

A placeholder is not here to be renamed, moved or deleted. Its menu offers Open, Get Info and Sync This Again.

Nothing is written to the device for a placeholder. The Files app and other apps see only real files.

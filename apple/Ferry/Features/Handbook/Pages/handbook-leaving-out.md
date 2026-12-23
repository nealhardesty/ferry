# Leaving things out

*Filters, exclusions, and the placeholders that stand in for what stayed ashore.*

> **Note:** Arrives in a later build. This page describes how it will work.

A new sync covers everything under its folders. There are two ways to leave things out, and they are different tools.

## Filters

A filter is a pattern that matches names, written as in a `.gitignore` file. Filters come from three places, in order: Ferry's own short list, the sync's filter text, and a `.ferryignore` file at the top of the hub.

- Ferry always leaves out system litter such as `.DS_Store` and `Thumbs.db`, and its own working files.
- Hidden files are included unless you filter them.
- A sync can also set a largest file size, an oldest date, and a smaller size limit for mobile data.
- A file that becomes filtered is left alone on both sides. It is never deleted.

## Exclusions

An exclusion is one particular item, chosen by hand in Browse or on the sync's Choose What Syncs screen. All of a drive on the phone, except `movies/`.

When you exclude something that is already on the device, Ferry asks one question: remove the copies, or keep them. The dialog shows how much space removing would free.

- **Remove.** Each file is first checked against the source, and anything not yet synced is synced first. Then the copy is deleted outright, because the point is to free space.
- **Keep.** The copies stay and stop updating. Browse marks them Kept, Not Syncing.

Nothing ever happens to the source. Including an item again treats it like a first run: what is there is matched, the rest is copied, nothing is deleted.

## Placeholders

An excluded item still appears in its usual place when you browse the folder in Ferry, dimmed and marked Not on This Device. Open it and Ferry takes you to the source: a folder carries on browsing at the same path, a file opens from where it really is. You are never told to go and find it somewhere else.

Nothing is written to the device for a placeholder. The Files app and other apps see only real files.

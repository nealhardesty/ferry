# Conflicts and trash

*What keeping both versions does, and how to get a file back.*

A conflict is a file that changed in both folders since the last run.

## Ferry keeps both versions

It does so by itself. One keeps its name. The other is put beside it, with a name that says where it is from and when, such as:

`notes (conflict, Google Pixel 9, 2026-12-22 14.32).md`

The name of the phone is **Device name** in Settings, where you can change it.

Both are then synced like any other file, so both folders have both. Nothing is lost. Look at the two when you have time, and delete the one you do not need.

A sync can have another rule. Open it, then **How It Syncs**, then **When a file changed in both folders**: **Keep the newest**, **Keep the first folder’s** or **Keep the other folder’s**. The version that is not kept goes to the sync's trash.

## Conflicts that wait for you

Sometimes no answer is safe. Then Ferry changes nothing, and asks.

- A mirror would overwrite or delete a file that Ferry never put there.
- An empty file would replace one with content. That usually means a write failed somewhere.
- A file in one folder became a folder in the other.

The sync's screen then says how many conflicts it has. Tap that line for the list. Each conflict has both versions, and these choices:

- **Keep the Version in NAS** (the button has the name of your folder) keeps that one.
- **Keep Both** puts one beside the other and removes nothing.

**Look at Both Versions** shows the two next to each other before you choose, and a text line by line. **Syncs** begins with the conflicts of every sync, while there are any.

The version you do not keep goes to the sync's trash. If the sync has no trash, Ferry asks once more before it deletes.

## Problems

A problem is a file the sync cannot copy at all: a name the other folder cannot hold, a path that is too long, or two names that differ only by capital letters. Ferry never renames a file to make it fit.

The file stays where it is, and the rest is synced. The sync's screen lists it under **Problems**, with the reason and what to do. It leaves the list when the cause is gone and the sync has run again.

## Trash

What a sync removes or replaces goes to the sync's trash first, and stays there for 30 days.

- Open the sync and choose **Trash**. Each item says which folder it was in, and when it will be deleted permanently.
- **Put Back** returns a file to where it was. The next run treats it as a new file there. If something has that name by now, rename that first. A day with several items can be put back at once.
- **Empty…** deletes everything in it permanently.
- **How It Syncs** sets how long it is kept, or switches it off. Without trash, what a run removes is deleted permanently.

The trash is a hidden folder named `.sync-trash` at the top of each of the sync's folders. A vault's trash is inside the vault, and encrypted.

> **Caution:** What you delete yourself in Browse does not go to this trash. It is gone.

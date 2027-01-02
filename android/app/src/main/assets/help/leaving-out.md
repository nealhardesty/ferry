# Choosing what not to sync

*One folder or file, whole kinds of files, and files that are not on this phone.*

A new sync covers everything in its folders. There are two ways to make it skip things.

## One folder or one file

In Browse, open the menu of a folder or file that is in a sync, and choose **Don’t Sync This**. Nothing is deleted, in either folder. Copies that were already made stay, and stop changing.

- For a folder, Ferry puts a small file named `.syncignore` in it. While that file is there, nothing in the folder is synced. To sync it again, choose **Sync This Again**, or delete that file with any program on any device.
- For a single file, Ferry remembers it and puts nothing beside it. So it does for a folder in a location where it may only read.
- If you delete a skipped folder in one location, it stays in the other.

To skip folders from the start, choose **Skip Folders…** when you make a sync. Each folder inside the first one has a switch.

## Whole kinds of files

Open the sync, then **How It Syncs**.

- **Names Not Synced** takes one name on each line. `*.tmp` means every file that ends in `.tmp`. `Cache/` means every folder of that name.
- **Skip Large Files** skips what is over a size you choose.
- **Sync .git Folders** is off at first, and that is safer.

Ferry always skips system files such as `.DS_Store` and `Thumbs.db`, and its own. Hidden files are synced.

What is skipped this way is left alone in both folders, and never deleted.

### A .syncignore file of your own

You can write a `.syncignore` file yourself, in any folder of a sync, with one name or pattern on each line. It works as a `.gitignore` file does, for that folder and everything below it. If Ferry cannot read it, it leaves that folder alone and lists it under **Problems**.

## Seeing what is skipped

A sync's screen has **Not Synced**. It lists the folders with such a file in them, then what Ferry remembers itself. **Sync This Again** is beside each. The next run matches what is the same, copies the rest, and deletes nothing.

## Not on this phone

A file or folder that is only in the other folder can still be listed in Browse, with the words **Not on this device**. Tap it, and Ferry opens the original where it is. It cannot be renamed, moved or deleted from here.

Nothing is stored on the phone for it, and other apps do not see it.

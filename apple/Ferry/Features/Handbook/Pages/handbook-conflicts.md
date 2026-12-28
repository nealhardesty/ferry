# Conflicts and trash

*What keeping both versions does, and how to get a file back.*

A conflict is a file that changed in both folders since the last run. Ferry never chooses a version without saying so.

## Keep both versions

When the same file changed in both folders, Ferry keeps both versions, by itself. One keeps its name. The other is renamed beside it, as a conflict copy:

`notes (conflict, iPhone, 2026-12-22 14.32).md`

Both files then sync normally, so every device ends up with both, and nothing is lost. The name in the middle is this device's name, or the connection's name, which is why Ferry asks for a device name at first launch. It can be changed in Settings.

A sync can have another rule instead, under Options, **If a File Changes in Both Folders**: **Keep the newer version**, **Keep the first folder's version** or **Keep the other folder's version**. Under each of these the version that is not kept goes to trash.

## Conflicts that wait for you

Some cases have no safe answer, so Ferry changes nothing and asks.

| What happened | What Ferry does |
|---|---|
| A mirror would overwrite or delete a file it never put there | Keeps it. Nothing is deleted |
| An empty file would replace one with content | Keeps the one with content. An empty file where there was content usually means a write failed somewhere |
| A file became a folder in one folder and changed in the other | Keeps both |

## The Conflicts list

When any conflict needs you, Syncs shows a line at the top with how many. Each sync also has its own Conflicts list.

In the list, each conflict shows its two versions with their folders, sizes and dates, and the three choices. **Look at Both Versions** opens the conflict on a screen of its own: the two versions next to each other (one above the other on a narrow screen), each with a preview, its size and when it changed, the word **Newer** on the later one, and a button to open it. Then there are three choices: **Keep the Version in** the first folder, **Keep the Version in** the other, or **Keep Both**. Each button names its folder.

- The version you do not keep goes to trash.
- Where a folder is involved, only Keep Both is offered: one is renamed beside the other and nothing is removed.
- In a Mirror or an Add only sync, the first folder is never changed. Keeping the other folder's version stops syncing that file, as it is.
- If the files changed while you were choosing, nothing is done. The next run looks again, and asks again if it still has to.

Resolved conflicts stay listed for 30 days.

> **Note:** Comparing two versions of a text file line by line is not available yet. Until then the screen shows the beginning of each version.

## Problems

A problem is a file a sync cannot copy at all: a name the other folder cannot hold, a path that is too long, two names that differ only by capital letters. Ferry never renames a file to make it fit. The file stays where it is, the rest of the sync goes ahead, and the file is listed once under **Problems**, with the reason and what to do about it.

When any sync has problems, Syncs shows a line at the top with how many; each sync also has its own list. **Show Its Folder** opens the folder the file is in. A problem leaves the list when the name or the file changes and a run copies it.

## Trash

Whatever a sync removes or replaces goes to that sync's trash first, and stays for 30 days unless the sync says otherwise.

- Each folder of a sync has its own trash, in a folder named `.ferry-trash` at its top. Ferry does not list that folder in Browse while a sync uses it, and refuses to change it by hand: it is reached from the sync.
- Open the sync and choose **Trash**. Files are grouped by the folder they are in and the day they went there, newest first. Each shows where it was and the date it will be deleted permanently.
- **Put Back** returns a file to where it was. The next run treats it as a new file there. If something is already there, rename or move that first. **Put Back All** does the same for everything one day's runs removed.
- **Empty…** deletes everything in the sync's trash permanently.
- If the trash cannot be written, the file is not deleted, and the file is reported.
- A vault's trash is inside the vault, encrypted like everything else.

**Keep Trash for** a number of days, and **Move Removed Files to Trash**, are under Options. Without trash, a file a run removes or replaces is deleted permanently.

> **Caution:** Deleting a file by hand in Browse is permanent. Only syncs use the trash.

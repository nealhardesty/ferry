# Conflicts and trash

*What keep-both does, and how to get a file back.*

A conflict is a case Ferry will not decide silently.

## Keep both

When the same file changed on both sides, Ferry keeps both, by itself. One copy keeps its name. The other is renamed beside it:

`notes (conflict, iPhone, 2026-12-22 14.32).md`

Both files then sync normally, so every device ends up with both, and nothing is lost. The name in the middle is this device's name, or the connection's name, which is why Ferry asks for a device name at first launch. It can be changed in Settings.

A sync can choose a standing rule instead, under Advanced: newest wins, or one named side wins. Under every such rule the losing copy goes to trash.

## Conflicts that wait for you

Some cases have no safe answer, so Ferry changes nothing and asks.

| What happened | What Ferry does |
|---|---|
| A mirror would overwrite or delete a file it never put there | Keeps it. Nothing is deleted |
| An empty file would replace one with content | Keeps the one with content. An empty file where there was content usually means a write failed somewhere |
| A file became a folder on one side and changed on the other | Keeps both |

## The Conflicts list

When any conflict is waiting, Syncs shows a line at the top with how many. Each sync also has its own Conflicts list.

In the list, each conflict shows its two versions with their places, sizes and dates, and the three choices. **Look at Both Versions** opens the conflict on a screen of its own: the two versions side by side (one above the other on a narrow screen), each with a preview, its size and when it changed, a **Newer** mark on the later one, and a button to open it. Then there are three choices: keep the one in the first place, keep the one in the second, or **Keep Both**.

- The version you do not keep goes to trash.
- Where a folder is involved, only Keep Both is offered: one is renamed beside the other and nothing is removed.
- In a mirror or an add-only sync, the first folder is never changed. Keeping the other side's version leaves that file out of the sync, as it is.
- If the files changed while you were deciding, nothing is done. The next run looks again, and asks again if it still has to.

Settled conflicts stay listed for 30 days.

> **Note:** A line-by-line comparison for text files arrives in a later build. Until then the screen shows the beginning of each version.

## Issues

An issue is a file a sync cannot carry across at all: a name the other side cannot hold, a path that is too long, two names that differ only by capital letters. Ferry never renames a file to make it fit. The file stays where it is, the rest of the sync goes ahead, and the file is listed once under **Issues**, with the reason and what to do about it.

When any sync has issues, Syncs shows a line at the top with how many; each sync also has its own list. **Show Its Folder** opens the folder the file is in. An issue leaves the list when the name or the file changes and a run carries it.

## Trash

Whatever a sync removes or replaces goes to that sync's trash first, and stays for 30 days unless the sync says otherwise.

- Each side has its own trash, in a folder named `.ferry-trash` at the top of that side. Ferry does not list that folder in Browse while a sync uses it, and refuses to change it by hand: it is reached from the sync.
- Open the sync and choose **Trash**. Entries are grouped by the place they are in and the day they went there, newest first. Each shows where it was and the date it will be deleted for good.
- **Put Back** returns a file to where it was. The next run treats it as a new file there. If something is already in its place, rename or move that first. **Put Back All** does the same for everything one day's runs removed.
- **Empty** deletes everything in the sync's trash for good.
- If the trash cannot be written, the deletion is not carried out, and the file is reported.
- A vault's trash sits inside the vault, encrypted like everything else.

How long trash is kept, and whether a sync uses it at all, are under Advanced. Without trash, a file a run removes or replaces is gone for good.

> **Caution:** Deleting a file by hand in Browse is permanent. Only syncs use the trash.

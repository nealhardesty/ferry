# Conflicts and trash

*What keep-both does, and how to get a file back.*

> **Note:** Arrives in a later build. This page describes how it will work.

A conflict is a case Ferry will not decide silently.

## Keep both

When the same file changed on both sides, Ferry keeps both. One copy keeps its name. The other is renamed beside it:

`notes (conflict, iPhone, 2026-12-22 14.32).md`

Both files then sync normally, so every device ends up with both, and nothing is lost. The name in the middle is this device's name, or the connection's name, which is why Ferry asks for a device name at first launch.

## Other conflicts

| What happened | What Ferry does |
|---|---|
| A mirror would overwrite or delete a file it never synced | Keeps it. Nothing is deleted |
| An empty file would replace one with content | Keeps the one with content, and asks |
| A file became a folder on one side and changed on the other | Keeps both |

## The Conflicts inbox

Open conflicts are listed at the top of Syncs. Each shows the two versions side by side, with a line-by-line comparison for text, and three choices: keep mine, keep theirs, keep both.

A sync can choose a standing rule instead: newest wins, this device wins, or the remote wins. Under every rule the losing copy goes to trash.

## Trash

Whatever a sync removes or overwrites goes to that sync's trash first, and stays for 30 days.

- Each side has its own trash, in a folder named `.ferry-trash` at the top of that side.
- Open the sync, choose Trash, pick a date, and restore.
- If the trash cannot be written, the deletion is not carried out, and the file is reported.
- A vault's trash sits inside the vault, encrypted like everything else.

> **Caution:** Deleting a file by hand in Browse is permanent. Only syncs use the trash.

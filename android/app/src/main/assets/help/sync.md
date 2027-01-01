# How a sync works

*Two folders and one button, and why a first run never deletes anything.*

A sync keeps a folder here and a folder somewhere else the same. Each time it runs, Ferry reads both folders, works out what changed since the last run, and copies it.

## Making a sync

Choose **New Sync** in Syncs. [Open New Sync](ferry:new-sync)

1. **Sync this**: tap the first folder's location.
2. **With this**: tap the second.
3. Choose **Start Syncing**.

It starts at once. It syncs both ways, when Ferry opens and when a file changes on this phone. You can change that before you start, or later on the sync's screen.

A location's row uses all of it. The arrow at its end goes inside: go as deep as you like, then choose **Use This Folder**. On a server that shows all its shares, open a share first.

**Add Another Folder…** makes one sync keep more than two folders the same.

## One tap, from a folder's menu

Once Ferry knows where you sync to, a folder needs no form. Open its menu.

- **Sync to NAS** (with the name of your own location) makes a sync between this folder and a folder of the same name there, and starts it. A line at the foot of the screen has **Options**, and for a few seconds **Cancel**.
- A folder on a server always comes to the folder `Ferry` on this phone.
- A folder that is already synced has **Sync Now** in the same menu, or **Stop** while it runs.
- **Sync This Folder…** and **Sync to Another Folder…** open New Sync with this folder filled in.

Ferry uses the location you last synced to. Settings has another choice under **One-Tap Sync**. [Open One-Tap Sync](ferry:one-tap)

> **Note:** One tap cannot overwrite anything. If a folder of that name is there already and files in the two are different, Ferry stops before it changes a file, and asks.

## Modes

| Mode | What it does | Good for |
|---|---|---|
| **Two-way** | A change in either folder is copied to the other | Notes and working documents |
| **Mirror** | The other folder is made a copy of the first. What is deleted in the first is deleted there | A copy of a server's folder on the phone, or a backup of a folder on the phone |
| **Add only** | New and changed files go from the first folder to the other. Nothing is ever deleted | Scans, photos and downloads |

## What a run does

1. It starts: by hand with **Sync Now**, or by itself. [Syncing while Ferry is closed](help:background) says when.
2. It checks its conditions. By itself a sync starts only on Wi-Fi, unless you give it conditions of its own. Sync Now needs only a network.
3. It compares both folders with what Ferry noted after the last run.
4. It copies. Each file gets a temporary name, is checked, and only then gets its real name. A broken transfer never leaves half a file.

**Preview Changes** shows what a run would do, and changes nothing.

## Why a first run deletes nothing

On a first run Ferry does not know yet what was deleted and what is new. So it deletes nothing, in any mode. Files that are the same in both folders are matched, and the rest are copied.

## Safety checks

A run stops and says **Needs approval**, before it changes anything, when:

- it would remove or replace more than a quarter of the files in a folder, and more than 10 files. **Ask Before Removing Many Files** sets the share;
- a folder that held files is empty now;
- a folder may not be the one the sync used before;
- it is a first run, and files are different in the two folders, or the two have no file in common;
- the sync was changed since it last ran;
- there is not enough room.

Open **Review Changes** to see why it stopped and what it would do. **Approve and Sync** lets it go on. **Don’t Run** leaves everything as it is.

A folder that looks empty is never taken to mean that everything was deleted. A disk that is not connected looks exactly like that.

## What Ferry promises

- Nothing is lost. Every file that was there before a run is there afterwards: where it was, as a second version beside it, or in the sync's trash.
- You can stop a run at any moment. The next one goes on from there.
- Mirror and Add only never change the first folder.
- A first run never deletes.

> **Caution:** If you switch a sync's trash off, what it removes or replaces is deleted permanently.

## Changing and removing a sync

Open the sync in Syncs.

- **How It Syncs** has its name, mode, conditions, files and safety.
- **Pause This Folder**, in a folder's menu, stops the sync using it until you choose **Resume**.
- **Remove from Sync** takes out one of several folders. Its files stay.
- **This Sync Is On**, switched off, stops it from running at all.
- **Reset** starts over with the same folders. No file is touched, and the next run is a first run.
- **Remove Sync…** removes the sync and its history. The files in every folder stay.

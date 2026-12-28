# How a sync works

*Two folders and Start Syncing, and why a first run never deletes anything.*

A sync keeps a folder here and a folder somewhere else the same. Each time it runs, Ferry reads both folders, works out what changed since the last run, and copies it.

## The parts

- Two or more **folders**. The order matters only for Mirror and Add only, where files go from the first folder to the others.
- A **mode**: which way files are copied.
- **When** and **Conditions**: when a run starts by itself, and when it is allowed to.

In the app each folder is called by its own name, such as Ferry on My iPhone and Home Server.

## Making a sync

Choose New Sync in Syncs. It is one screen.

1. **Sync this.** Tap the first folder's location.
2. **With this.** Tap the second.
3. **Start Syncing.**

That is all: the sync is made, it starts at once, and you are shown it running. It is two-way, it runs when Ferry opens and when files change, and it is named after its two folders. **Options**, before you start, changes the name, the mode, when it runs and the rest; so does **Edit** on the sync's screen at any time afterwards. **Add Another Folder…** makes the sync keep more than two folders the same.

Tapping a location uses all of it. The round arrow at the end of its row goes inside instead, for a folder further down.

Ferry does not wait for you to approve a first run, because a first run deletes nothing. It stops and asks, saying exactly why, only when:

- files that are in both folders are different in the two, so that it cannot know which is right. It says how many, and lists them;
- the two folders have nothing in common, which is what choosing the wrong folder looks like. It says how many files would be copied each way;
- you asked it to: **Review the First Run Before It Applies**, under Options.

Browse has a shorter way. Long-press any folder and choose **Sync This Folder…**: New Sync opens with that folder filled in, so a tap on the second folder and Start Syncing are all that is left.

### One tap, from a folder's menu

Once Ferry knows where you sync to, a folder needs no form at all. Open a folder's **…** menu, or long-press a folder.

- **Sync to NAS** (the name is the location you sync to) makes a sync between this folder and a folder of the same name there, and starts it. A line at the foot of the screen says where it is going, with **Options**, and **Cancel** for a few seconds. Cancel removes the sync; anything already copied stays where it is.
- **Sync Now** is what the same menu says for a folder that is already synced, with the sync's status. While it runs it says **Stop**.
- **Sync to Ferry on My iPhone** is offered on a server's folder: one tap copies it to Ferry's folder on this device, where the Files app and other apps can see it, and keeps the two the same.
- **Sync This Folder…** and **Sync to Another Folder…** open New Sync with this folder filled in.

Where you sync to is wherever your last sync went, or the location you choose in Settings, One-Tap Sync.

> **Note:** One tap cannot overwrite anything. If a folder of that name is already there and the two are different, or share nothing, Ferry stops before it changes a file and asks.

### While a sync runs

A line at the foot of the screen, above the tab bar, says what is syncing and how far it has got, with a stop button. Tap it for every sync that is running. On iPad it is at the foot of the sidebar. When the run ends the line says how, for a moment, and goes; if the sync needs you, it stays until you tap it.

### Any folder can be synced

A sync does not have to use a whole location. The round arrow on a location's row opens it: go as deep as you like, then choose **Use “2024”** for that folder, or **Use All of “NAS”** at the top. New Folder makes one on the spot.

- A folder chosen this way is named for where it is, such as **NAS › Photos/2024**, everywhere the sync is shown.
- It adds nothing to Browse. The folder is still reached through the location it is in, and its files show the sync's status icons there.
- The inside of an unlocked vault can be synced, and so can a folder inside it. Files are encrypted as they are written.
- A sync cannot join a folder to itself or to a folder inside it. Two different syncs may overlap, and Ferry says so when they do.

### Where a sync can put files on this device

| Choice | What it is |
|---|---|
| In Ferry | Ferry's folder on this device. The Files app shows it under On My iPhone › Ferry, and Ferry can always read and write it. **A New Folder in Ferry** makes a folder there |
| Hidden from Other Apps | Only Ferry can see these files. They are not in the Files app. Under More Choices on This Device |
| A Folder from Files… | A folder in iCloud Drive or in another app, chosen once in the system's folder picker. iOS can take that permission back, so Ferry checks it each time it opens and asks again if it is gone |

> **Caution:** Deleting Ferry deletes the folders that are in Ferry, mirrors included. The folder they sync with still has everything.

## Modes

| Mode | What it does | Good for |
|---|---|---|
| Mirror | The other folder becomes a copy of the first. Deletions follow. Nothing is copied back | Reference files on the phone; a backup of a folder on this device |
| Two-way | A change in either folder is copied to the other | Notes and working documents |
| Add only | New and changed files are copied from the first folder to the other. Nothing is ever deleted | Scan and download folders |

## What a run does

1. **It starts.** By hand with **Sync Now**, or by itself: when Ferry opens, when files change, on a schedule, or from a Shortcuts automation, as set under When for that sync.
2. **Conditions.** They say when a sync may start by itself: Wi-Fi only unless the sync has its own, which can also ask for charging, for Tailscale, or for Low Power Mode to be off. Sync Now needs only a network. Each folder also has to answer, and a vault has to be unlocked.
3. **Compare.** Both folders are read and compared with Ferry's record of the last run. The result is the list of changes: what the run will copy, replace and delete, with sizes.
4. **Copy.** Each file goes to a temporary name, is checked, and is then moved to its real name, so a broken transfer never leaves half a file.

Ferry remembers how each file looked in each folder after the last run. That record is what lets it tell "deleted here" from "new over there", and it is what makes two-way sync safe.

A run that cannot go ahead never fails quietly. It ends as **Waiting**, with the reason named, or as **Needs approval**, with its changes kept for you to read.

**Preview Changes**, on a sync's screen, shows what a run would do at any time and changes nothing.

## Why nothing is deleted on a first run

On a first run Ferry has no record to trust, so it deletes nothing, in any mode. Files that are the same in both folders are noted as already synced. Files in one folder only are copied to the other. Files that are different become conflicts. When there are any of those, or the two folders share nothing at all, the first run shows its changes and waits; otherwise it goes ahead.

## Safety checks

A run stops and needs approval before it changes anything when:

- it would remove or replace more than a quarter of the files in a folder, and more than ten files. The share can be changed for each sync: **Ask Before Removing 25% of a Folder**, under Options;
- a folder that had files now looks empty;
- a folder no longer has the small file the sync left in it, so it may not be the same folder;
- it is a first run and files are different in the two folders, or the folders have nothing in common, or the sync is set to review its first run;
- it is the first run after a sync that has run was changed;
- the changes would not fit in the free space.

Nothing has been changed when a sync says **Needs approval**. **Review Changes** shows why it stopped and what it would do, and **Approve** lets it go ahead.

An empty listing is never taken to mean "everything was deleted". Unplugged drives and wrong folders look exactly like that.

## What Ferry promises

- Nothing is lost: every file that existed before a run exists afterwards, where it was, in a conflict copy, or in trash.
- Stopping a run at any moment is safe. The next run continues from where it was.
- Mirror and Add only never change the first folder. Add only never deletes.
- A first run never deletes.
- Changes that a safety check stopped are never made without your approval.

## Changing and removing a sync

- **This Sync Is On.** Off, it never runs, by hand or otherwise. Nothing else changes.
- **Pause This Folder**, in the menu beside one of the sync's other folders, stops the sync using that folder until you choose **Resume**.
- **Reset…** makes Ferry start over with these folders. No file is touched, and the next run is a first run.
- **Remove from Sync**, on one of several folders, stops the sync going there. The files in that folder stay exactly as they are.
- **Remove Sync…** removes the sync, its history and what it knows. The files in every folder stay where they are. If its trash holds anything, Ferry asks whether to empty it.

# How a sync works

*Two folders and Start: a hub, its targets, and why a first crossing never deletes anything.*

> **Note:** In this build a sync runs while Ferry is open: when you start it, and when Ferry opens if you ask for that. Running on a schedule and while Ferry is closed arrive in a later build.

A sync keeps a folder here and a folder somewhere else the same. Think of it as a scheduled crossing: Ferry looks at both shores, works out what needs carrying, and carries it.

## The parts

- A **hub**: the folder at the centre.
- One or more **targets**: the folders it is kept in step with.
- A **mode**: which way things flow.
- **Triggers** and **conditions**: when a run starts, and when it is allowed to.

In the app the two sides are always named for what they are, such as iPhone and Home Server.

## Making a sync

Choose New Sync in Syncs. It is one screen.

1. **Sync this.** Tap the first folder's place.
2. **With this.** Tap the second.
3. **Start Syncing.**

That is all: the sync is made, it starts at once, and you are shown it running. It is two-way, it runs when Ferry opens and when files change, and it is named after its two folders. **More Options**, before you start, changes the name, the mode, when it runs and the rest; so does **Edit** on the sync's screen at any time afterwards. **Add Another Place** gives the sync more than one target.

Tapping a place uses all of it. The round arrow at the end of its row goes inside instead, for a folder further down.

Ferry does not wait for you to approve a first run, because a first run deletes nothing. It stops and asks, saying exactly why, only when:

- files that are in both folders differ between the two, so that it cannot know which is right. It says how many, and lists them;
- the two folders have nothing in common, which is what choosing the wrong folder looks like. It says how many files would be copied each way;
- you asked it to: **Review the First Run Before It Applies**, under More Options, Advanced.

There are two shortcuts in Browse. Long-press any folder and choose **Sync This Folder…**: New Sync opens with that side filled in, so a tap on the other side and Start are all that is left. On a folder on a server, **Keep on This Device** does the same for a mirror of it here.

### One tap, from a folder's menu

Once Ferry knows where you sync to, a folder needs no form at all. Open a folder's **…** menu, or long-press a folder.

- **Sync to NAS** (the name is your destination's) makes a sync between this folder and a folder of the same name there, and starts it. A line at the foot of the screen says where it is going, with **Options**, and **Cancel** for a few seconds. Cancel removes the sync; anything already copied stays where it is.
- **Sync Now** is what the same menu says for a folder that is already synced, with how its sync stands. While it runs it says **Stop Sync**.
- **Sync to On My iPhone** is offered on a server's folder: one tap brings it down to Ferry's folder, where the Files app and other apps can see it.
- **Sync This Folder…** and **Sync to Another Place…** open New Sync with this side filled in.

Where you sync to is wherever your last sync went, or the place you choose in Settings, One-Tap Sync.

> **Note:** One tap cannot overwrite anything. If a folder of that name is already there and the two disagree, or share nothing, Ferry stops before it changes a file and asks.

### While a sync runs

A line at the foot of the screen, above the tab bar, says what is syncing and how far it has got, with a stop button. Tap it for every sync that is running. On iPad it is at the foot of the sidebar. When the run ends the line says how, for a moment, and goes; if the sync needs you, it stays until you tap it.

### Any folder can be a side

A side does not have to be a whole location. The round arrow on a place's row opens it: go as deep as you like, then choose **Use “2024”** for that folder, or **Use All of “NAS”** at the top. New Folder makes one on the spot.

- A folder chosen this way is named for where it is, such as **NAS › Photos/2024**, everywhere the sync is shown.
- It adds nothing to Browse. The folder is still reached through the location it is in, and its files carry the sync's marks there.
- The inside of an unlocked vault can be a side, and so can a folder inside it. Files are encrypted as they arrive.
- A sync cannot join a folder to itself or to a folder inside it. Two different syncs may overlap, and Ferry says so when they do.

### Where a sync can put files on this device

| Place | What it is |
|---|---|
| In Ferry | Ferry's own folder. It shows in the Files app under On My iPhone, and Ferry can always read and write it |
| Hidden from other apps | Only Ferry can see these files. They are not in the Files app. Under More Choices on This Device |
| Another folder | A folder in iCloud Drive or in another app, picked once. iOS can take that permission back, so Ferry checks it each time it opens and asks again if it is gone |

> **Caution:** Deleting Ferry deletes the folders that are in Ferry, mirrors included. The other side still has everything.

## Modes

| Mode | What it does | Good for |
|---|---|---|
| Mirror | The target becomes a copy of the hub. Deletions follow. Nothing flows back | Reference files on the phone; a backup of a device folder |
| Two-way | Changes on either side reach the other | Notes and working documents |
| Add only | New and changed files are copied to the target. Nothing is ever deleted | Scan and download folders |

## What a run does

1. **Trigger.** By hand with Run Now, or when Ferry opens, if Sync When Ferry Opens is on for that sync. Starting after a file is saved, on a schedule, or from a Shortcuts automation arrives in a later build.
2. **Conditions.** They decide when a sync may start by itself: Wi-Fi only unless the sync has its own, which can also ask for charging, for Tailscale, or for Low Power Mode to be off. Run Now needs only a network. Each side also has to answer, and a vault has to be unlocked.
3. **Scan and plan.** Both sides are listed and compared with Ferry's record of the last run. The result is a plan: a list of actions with sizes.
4. **Apply.** Each file goes to a temporary name, is checked, and is then moved into place, so a broken transfer never leaves half a file.

Ferry remembers how each file looked on each side after the last run. That record is what lets it tell "deleted here" from "new over there", and it is what makes two-way sync safe.

A run that cannot go ahead never fails quietly. It ends as *waiting*, with the reason named, or as *needs approval*, with its plan kept for you to read.

See What a Run Would Do, on a sync's screen, shows the plan at any time and changes nothing.

## Why nothing is deleted on a first run

On a first run Ferry has no record to trust, so it deletes nothing, in any mode. Files that match on both sides are noted as already in step. Files on one side are copied to the other. Files that differ become conflicts. When there are any of those, or the two folders share nothing at all, the first run shows its plan and waits; otherwise it goes ahead.

## Guards

A run stops and asks before applying when:

- it would remove or replace more than a quarter of the files on a side, and more than ten files. The share can be changed for each sync, under Advanced;
- a side that had files now looks empty;
- a side no longer carries the marker the sync left in it, so it may not be the same folder;
- it is a first run and the two folders disagree, or have nothing in common, or the sync is set to review its first run;
- it is the first run after a sync that has run was changed;
- the plan would not fit in the free space.

Nothing has been changed when a run stops to ask. Review the Plan shows why it stopped and what it would do, and Approve and Run lets it go ahead.

An empty listing is never taken to mean "everything was deleted". Unplugged drives and wrong folders look exactly like that.

## What Ferry promises

- Nothing is lost: every file that existed before a run exists afterwards, in place, in a conflict copy, or in trash.
- Stopping a run at any moment is safe. The next run picks up where it was.
- Mirror and add-only never change the hub. Add-only never deletes.
- A first run never deletes.
- No plan over the guard is applied without your approval.

## Changing and removing a sync

- **This Sync Is On.** Off, it never runs, by hand or otherwise. Nothing else changes.
- **Reset** makes Ferry forget what it knows about the folders. No file is touched, and the next run is a first run.
- **Remove From Sync**, on one of several places, stops the sync going there. The files in that place stay exactly as they are.
- **Delete Sync** removes the sync, its history and what it knows. The files on every side stay where they are. If its trash holds anything, Ferry asks whether to empty it.

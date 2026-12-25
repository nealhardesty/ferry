# How a sync works

*A hub, its targets, and why a first crossing never deletes anything.*

> **Note:** In this build a sync runs while Ferry is open: when you start it, and when Ferry opens if you ask for that. Running on a schedule and while Ferry is closed arrive in a later build.

A sync keeps a folder here and a folder somewhere else the same. Think of it as a scheduled crossing: Ferry looks at both shores, works out what needs carrying, and carries it.

## The parts

- A **hub**: the folder at the centre.
- One or more **targets**: the folders it is kept in step with.
- A **mode**: which way things flow.
- **Triggers** and **conditions**: when a run starts, and when it is allowed to.

In the app the two sides are always named for what they are, such as iPhone and Home Server.

## Making a sync

Choose New Sync in Syncs. It asks three things.

1. **What to sync.** The first folder.
2. **Where to.** The second folder. Add Another Place gives the sync more than one.
3. **How.** The mode: two-way, mirror or add only.

Nothing is copied when you continue. You are shown exactly what the first run will do, and it starts when you approve it.

There are two shortcuts in Browse. Long-press a folder on a server and choose **Keep on This Device** for a mirror of it here, or **Keep in Sync** for a two-way sync. The folder is filled in, and one question is left: where to put it.

### Any folder can be a side

A side does not have to be a whole location. In the picker, open a location and go as deep as you like, then choose **Use “2024”** for that folder, or **Use All of “NAS”** at the top. New Folder makes one on the spot.

- A folder chosen this way is named for where it is, such as **NAS › Photos/2024**, everywhere the sync is shown.
- It adds nothing to Browse. The folder is still reached through the location it is in, and its files carry the sync's marks there.
- The inside of an unlocked vault can be a side, and so can a folder inside it. Files are encrypted as they arrive.
- A sync cannot join a folder to itself or to a folder inside it. Two different syncs may overlap, and Ferry says so when they do.

### Where a sync can put files on this device

| Place | What it is |
|---|---|
| In Ferry | Ferry's own folder. It shows in the Files app under On My iPhone, and Ferry can always read and write it |
| Private in Ferry | A folder only Ferry can see, hidden from the Files app and other apps |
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

On a first run Ferry has no record to trust, so it deletes nothing, in any mode. Files that match on both sides are noted as already in step. Files on one side are copied to the other. Files that differ become conflicts. The first run always shows its plan before doing anything.

## Guards

A run stops and asks before applying when:

- it would remove or replace more than a quarter of the files on a side, and more than ten files. The share can be changed for each sync, under Advanced;
- a side that had files now looks empty;
- a side no longer carries the marker the sync left in it, so it may not be the same folder;
- it is the first run of a pair, or the first after the sync was changed;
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

# Syncing while Ferry is closed

*What runs by itself, when, and how to see that it did.*

## What starts a sync

Open a sync and look under **When**.

| Choice | What it does |
|---|---|
| **On a schedule** | Every 15 minutes up to every 12 hours, or every day at a time you choose |
| **When a file changes on this phone** | Soon after, also while Ferry is closed |
| **When Ferry opens** | Each time you open Ferry |

With all three off, it runs only when you choose **Sync Now**.

Changes on a server do not reach the phone by themselves. Give the sync a schedule, and Ferry looks for them each time.

All the folders on this phone that Ferry can open can be synced while Ferry is closed.

## How exact it is

Android decides when apps work in the background.

- While the phone is in use or charging, a schedule is kept to within about 15 minutes.
- While the phone lies still and sleeps deeply, a run can come later. With **Run while the phone sleeps** allowed, in Settings, it comes sooner.
- After a restart, Ferry goes on by itself.

Two things stop it until you open Ferry again.

- **Force stop** on Ferry's page in Android's settings.
- On some phones, a battery setting of the maker's own that puts apps to sleep. Allow Ferry there too.

## Starting it from another app

Apps such as Tasker, MacroDroid and Automate can start your syncs: when you come home, or when you tap a tag. Switch on **Let Other Apps Use Ferry** in Settings, under **Automation**, and then choose Ferry among the plug-ins of that app. They can also lock a vault, and save files of this phone to one of your favorite folders. They can ask you to open a folder or to unlock a vault: a notification leads there, and only you can do it. They can never unlock a vault, and they delete and replace no file themselves. Every check of Ferry's still holds: a run that needs your answer waits for you.

## While it runs

A notification says what is syncing and how far it has got, with **Stop**. You can close Ferry: what you started goes on, copies and moves too.

Android gives this work up to six hours in a day. If that runs out, the sync says **Paused, continues later**. What was copied is kept, and the next run goes on from there.

## Conditions

By itself a sync starts only on Wi-Fi. To change that, open it, then **How It Syncs**, and switch on **This Sync Has Its Own Conditions**.

- **On Wi-Fi**, switched off, lets it use mobile data too.
- **On These Networks** names the Wi-Fi networks it may use. Android tells Ferry a network's name only if Ferry may use your location. For a sync while Ferry is closed, choose “Allow all the time” there.
- **While charging**, **With Tailscale connected** and **Not in Battery Saver** do what they say.

Conditions are for runs that start by themselves. **Sync Now** needs only a network.

## Checking that it ran

Open the sync: **History** lists its runs, with what started each one. Tap a run to see what it did, file by file.

A sync that is late says **Overdue**. If it waits for something, it names it. [What the status words mean](help:marks#waiting) has the list.

[Background Activity](ferry:background-activity), in Settings under Diagnostics, lists each time Ferry worked while it was closed: what started it, how long it took, what ran and what waited. At its top it says what Android allows Ferry now.

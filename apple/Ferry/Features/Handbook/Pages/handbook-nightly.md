# Nightly sync on iPhone

*What iOS allows, and the automation that makes a night crossing dependable.*

> **Note:** Arrives in a later build. This build syncs only while Ferry is open: when you choose Run Now, and when Ferry opens, for a sync with Sync When Ferry Opens switched on. This page describes how syncing while Ferry is closed will work.

No iPhone app may run on a schedule of its own choosing. Ferry uses every means iOS offers and tells you honestly what ran.

## What iOS allows

| Means | What it gives |
|---|---|
| Background processing | Minutes of work at a time iOS picks, usually overnight on power. No promise of how often |
| Background refresh | About thirty seconds, when iOS picks. Enough for a small sync |
| System transfers | Uploads and downloads that carry on while Ferry is suspended. S3 and Google Drive only |
| A Shortcuts automation | Your own automation runs Ferry's Run Sync action at a time you choose |

Two things follow.

- **S3 and Drive sync better in the background than SMB or WebDAV.** Their transfers can be handed to the system. An SMB transfer needs Ferry running.
- **The automation is the dependable one.** It is yours, so iOS runs it when you said.

## Setting up the automation

1. Open the Shortcuts app and choose Automation, then New Automation.
2. Choose Time of Day, pick the hour, and set it to run immediately.
3. Add the action Run Sync from Ferry and choose the sync.
4. Save. An automation can also start on joining a Wi-Fi network or on connecting to power.

## Where a sync can put files

| Place | Syncs unattended |
|---|---|
| In Ferry, its own folder | Yes |
| Private in Ferry, hidden from other apps | Yes |
| A folder you picked in iCloud Drive or another app | Only while Ferry is open |
| A USB drive | No, and it is picked again each time |

## Ferry never pretends

Each sync shows when it last ran and why a scheduled run did not: waiting for Wi-Fi, waiting for power, or not given time by iOS. A sync that has not run for longer than its schedule allows shows as Overdue, with Run Now beside it.

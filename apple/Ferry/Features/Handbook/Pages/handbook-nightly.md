# Nightly sync on iPhone

*What iOS allows, and the automation that makes a nightly sync dependable.*

No iPhone app may run on a schedule of its own choosing. Ferry uses every means iOS offers and tells you honestly what ran.

## What iOS allows

| Means | What it gives |
|---|---|
| Background processing | Minutes of work at a time iOS chooses, usually overnight on power. No promise of how often |
| Background refresh | About thirty seconds, when iOS chooses. Enough for a small sync |
| Background uploads | Uploads and downloads that iOS continues while Ferry is suspended. S3 and Google Drive only |
| A Shortcuts automation | Your own automation runs Ferry's action at a time you choose |

Two things follow.

- **S3 and Drive sync better in the background than SMB or WebDAV.** Their transfers can be handed to the system. An SMB transfer needs Ferry running.
- **The automation is the dependable one.** It is yours, so iOS runs it when you said.

## Setting up the automation

1. In Ferry, open the sync, choose Edit, and under When choose **On a Schedule**, **Every Day at a Time**. Choose the hour. This is what makes the sync count as due each night and tells you when it is late.
2. Open the Shortcuts app and choose Automation, then New Automation.
3. Choose Time of Day, choose a time a little after the one you gave the sync, and choose Run Immediately.
4. Add the action **Sync Everything Due**, from Ferry. For one sync only, add **Sync Now** and choose the sync.
5. Save.

An automation can also start when the charger is connected, or when the phone joins a Wi-Fi network. Either makes a good second automation with the same action: Sync Everything Due does nothing when nothing is due.

## Each morning

The sync's row should say Up to date, with last night's time. Settings › Diagnostics › Background Activity shows the background sync that did it, started by Shortcuts, and every other time iOS started Ferry in the background.

## Where a sync can put files

| Folder | Syncs while Ferry is closed |
|---|---|
| In Ferry: On My iPhone › Ferry | Yes |
| Hidden from Other Apps | Yes |
| A folder from Files, in iCloud Drive or another app | Only while Ferry is open |
| A USB drive | No, and it is chosen again each time |

## Ferry never pretends

Each sync shows when it last ran and why a scheduled run did not: waiting for Wi-Fi, waiting for power, or not given time by iOS. A sync that has not run for longer than its schedule allows shows as **Overdue**, with **Sync Now** beside it.

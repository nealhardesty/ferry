# Syncing while Ferry is closed

*What runs by itself, when, and how to see that it did.*

A sync with a schedule runs on time while Ferry is open. While Ferry is closed, iOS chooses when Ferry may work. Ferry asks every time; this page says what to expect and where to look.

## Which syncs run while Ferry is closed

Each sync's row says one of three things.

| The row says | Meaning |
|---|---|
| Syncs in background | It has a schedule, runs when files change, or runs from Shortcuts, and all its folders can be reached with Ferry closed |
| Syncs when open | It runs while Ferry is open. Either that is all it was asked to do, or one of its folders is a folder from Files (in another app or in iCloud Drive), which iOS does not let Ferry reach while closed |
| Runs when you start it | Nothing starts it but Sync Now. Edit the sync to give it a schedule |

## Giving a sync a schedule

Open the sync, choose Edit, and look under When.

- **On a Schedule.** Every 15 minutes up to every 12 hours, or every day at a time.
- **Sync When Files Change.** A few seconds after a file in one of its folders changes, while Ferry is open.
- **Include in Shortcuts’ “Sync Everything Due”.** The sync joins the ones that action runs. See Shortcuts.

## What iOS gives

| Kind of time | How long | When |
|---|---|---|
| Background refresh | About 30 seconds | When iOS chooses, more often for an app you open often |
| Background processing | Minutes | When iOS chooses, usually at night on power |
| A Shortcuts automation | As long as the run needs, within reason | When you said |

Ferry asks iOS for both kinds of background time whenever a sync has a schedule or a run that is overdue, and asks again at the end of each. It cannot ask for a time: only for "not before".

Three things stop iOS starting Ferry in the background at all.

- **Background App Refresh is off** for Ferry or for the whole phone, in Settings › General › Background App Refresh.
- **Low Power Mode is on.** iOS suspends background work.
- **Ferry was swiped away** in the app switcher. iOS takes that as "stop", until Ferry is next opened.

## When time runs out

A background sync that runs out of time loses nothing. What was copied is kept, the row says **Paused, continues later**, and the next background sync continues from there. For S3 and Google Drive, Ferry gives the files still to go to iOS, which uploads them with Ferry closed; the row says iOS is finishing its transfers.

## Late, and why

A sync whose scheduled run has not happened for longer than its schedule allows shows as **Overdue**, with **Sync Now** beside it. If it is waiting for something, the row names it: Wi-Fi, power, a locked vault, Tailscale. If it names nothing, iOS has not given Ferry time.

## Checking that it ran

Settings › Diagnostics › Background Activity lists every time iOS or Shortcuts started Ferry in the background, newest first: when, what started it, how long it had, which syncs ran, which waited and why, and what Ferry then asked iOS for. The line under the list counts the last seven days.

Each morning, one look is enough: the sync's row should say Up to date with last night's time, and Background Activity should show the background sync that did it.

> **Tip:** For a run every night without fail, use the Shortcuts automation in Nightly sync on iPhone. It is yours, so iOS runs it when you said.

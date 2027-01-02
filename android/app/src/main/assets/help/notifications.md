# Notifications

*What Ferry tells you, and what it never does.*

Ferry notifies you when a sync that ran by itself needs you. A sync you started yourself does not: its result is on the screen in front of you.

## What it tells you

| Ferry tells you | Its button |
|---|---|
| A scheduled sync is overdue | **Sync Now** runs it without opening Ferry |
| A sync needs approval: its first run is ready to review, the sync was changed, or it would delete a lot. Nothing was changed | **Review Changes** |
| A sync has conflicts to resolve | **Look at Them** |
| A sync could not run, or finished with problems | **Open** |
| A server or an account needs you to sign in again | **Open** |
| A sync is waiting for a locked vault | **Unlock** |
| A git repository needs attention: the same files were changed here and on the server, or it could not sync | **Open** |

Tap a notification, and Ferry opens where you can do something about it.

While something is syncing or being copied, a silent notification says how far it is, with **Stop**.

## When a sync goes well

Ferry says nothing, unless you ask it to. Switch on **A Background Sync Finished**, in Settings under **Notifications**.

## Choosing what you hear about

Ferry asks for the permission when you first give a sync a schedule, not before. If you said no, **Notifications** in Settings is where to change your mind.

There, under **Tell me when**, each kind has its own switch. **Sounds and more** opens Android's page for Ferry, where each kind has its own sound. A kind that is switched off on Android's page says so in Ferry, and a tap leads there.

Switching notifications off changes nothing else. The sync's line in Ferry still says what happened, and **Syncs** shows how many need you.

## What a notification never holds

No file name, from a vault or from anywhere else. It names the sync and says what happened.

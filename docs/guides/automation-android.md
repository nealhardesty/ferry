# Starting syncs from other Android apps

How Tasker, MacroDroid, Automate, a Home Assistant or an app of your own can ask Ferry to sync, and
what Ferry answers. This is the whole of what another app can ask (SPEC §21.2). On iPhone and iPad
the same is done with Shortcuts: [nightly sync](nightly-sync-ios.md).

Ferry keeps its own schedule on Android and does not need any of this for a nightly run. It is for
what only you know: *when I come home*, *when the camera's card is in*, *when I tap a tag*.

## What an app can do, and what it cannot

| It can | It cannot |
|---|---|
| Run one sync, by its number | Delete, move, rename or open a file |
| Run everything that is due | Answer a question, or approve a run that waits for you |
| Ask how the syncs are, in codes | Learn a name: of a file, a folder, a sync or a server |
| Lock every vault | Unlock a vault, or change a setting |

A sync started this way is a sync with nobody there. Every safety check holds: one that would delete a lot
stops and waits for you, and so does one that waits for Wi-Fi or for power. It works while Ferry is
closed and while App Lock is on, since nothing is shown.

## Day one

1. In Ferry: Settings › Automation, and switch on **Let Other Apps Start Syncs**. It is off until
   you do, and Ferry then ignores every request.
2. In an app that has plug-ins (Tasker: an action, then *Plugin*; MacroDroid: *Tasker/Locale
   Plugin*; Automate: *Plug-in action*), choose **Ferry**, and in Ferry the sync. That is all:
   the app is given what it needs.
3. In an app without plug-ins, send a **broadcast** as described below.

To have some syncs run only when an app asks, open the sync, and under *When* switch on *When
another app asks for “Sync Everything Due”*.

## The key

Any app on a phone can send a request to any other. So Ferry makes a key when you switch this on,
and heeds only requests that include it. Settings › Automation › **Key** copies it. Treat it like a
password: whoever has it can start your syncs and lock your vaults, and nothing more. **New Key**
makes another, and whatever used the one before is refused from then on. The key stays on this phone.

A request without the right key gets no answer. Settings › Automation shows when the last request
came and whether it was accepted.

## A request

A broadcast, sent to the package `com.roadwaffle.ferry`. Android delivers it only if the package is
named.

| Action | Does | Extras |
|---|---|---|
| `com.roadwaffle.ferry.action.SYNC` | Runs one sync | `sync`: its number, from Settings › Automation |
| `com.roadwaffle.ferry.action.SYNC_DUE` | Runs every sync that is due, and those set to run when an app asks | |
| `com.roadwaffle.ferry.action.STATUS` | Changes nothing; answers how one sync is, or all | `sync`, if only one |
| `com.roadwaffle.ferry.action.LOCK_VAULTS` | Locks every vault | |

Every request needs `key`. Two more are for an answer:

| Extra | Is |
|---|---|
| `key` | The key, as text |
| `reply_to` | The package that is to get the answer. Without it there is none |
| `request` | Any text of up to 200 characters, sent back as it is, to know the answer by |

Numbers can be sent as a number or as text. From a computer, to try it:

```sh
adb shell am broadcast -p com.roadwaffle.ferry -a com.roadwaffle.ferry.action.SYNC \
  --el sync 1 --es key "$KEY"
```

## The answer

A broadcast with the action `com.roadwaffle.ferry.action.RESULT`, sent to the package in `reply_to`
and no other. For a run it comes when the run has ended, which can be many minutes later. Android
may still delay it or never deliver it to an app that is stopped: do not build on its coming.

| Extra | Type | Is |
|---|---|---|
| `outcome` | text | See below |
| `reason` | text | Why, as a code such as `not_on_wifi`, `locked` or `net.unreachable`; absent when there is nothing to say |
| `request` | text | What the request had |
| `sync` | long | The number of the sync, when one was asked for |
| `files`, `conflicts`, `problems` | int | After `SYNC`: files copied, renamed or put in the trash; conflicts; files that could not be synced |
| `ran`, `waiting`, `needs_approval`, `failed` | int | After `SYNC_DUE`: how many syncs went which way |
| `vaults` | int | After `LOCK_VAULTS`: how many were open |
| `last_run` | long | After `STATUS` of one sync: when it last ended, in milliseconds since 1970 |

| `outcome` of a run | Means |
|---|---|
| `ran` | It is done |
| `nothing_to_do` | The folders were the same already, or nothing was due |
| `waiting` | Not now: `reason` says for what. `running` means it is at work already |
| `needs_approval` | A safety check stopped it. Open Ferry to look; no app can answer for you |
| `failed` | `reason` says why: `sync.unknown` for a number there is no sync for, `sync.sync_disabled` for one that is switched off, or what went wrong |

`STATUS` of one sync answers with `up_to_date`, `syncing`, `due`, `overdue`, `waiting`,
`needs_approval`, `problems`, `failed`, `stopped`, `not_run` or `off`. Without a number its
`outcome` is `ran`, and there is one number for each of these words that fits a sync, and `syncs`
for how many there are.

An unknown action is `failed` with `request.unknown`. New codes can be added; treat one you do not
know as *look in Ferry*.

## Links

A link opens a place in Ferry and changes nothing (SPEC §21.3). It needs no key and no switch.

| Link | Opens |
|---|---|
| `ferry://syncs` | The list of syncs |
| `ferry://sync/<number>` | One sync |
| `ferry://sync/<number>/run` | The sync, and a question: Sync Now or Cancel |
| `ferry://open?location=<number>&path=<path>` | A folder, or a file over its folder |

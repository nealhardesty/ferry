# Shortcuts

*Ferry's actions in the Shortcuts app, and what each gives back.*

Ferry adds actions to the Shortcuts app. Use them in a shortcut of your own, or in an automation that runs at a time or when something happens.

## The actions

| Action | Takes | Gives back | Opens Ferry |
|---|---|---|---|
| Sync Now | A sync | How it ended, with counts | No |
| Sync Everything Due | Nothing | How many ran and how many waited | No |
| Get Sync Status | A sync | Its state, last run, next run, and its conflicts and problems | No |
| Lock Vault | A vault | Done | No |
| Lock All Vaults | Nothing | Done | No |
| Unlock Vault | A vault | Opens Ferry to unlock it | Yes |
| Save to Ferry | Files and a favorite folder | Done | No |
| Open Folder | A favorite folder | Opens it | Yes |

Actions that start and stop sharing on your network are not available yet, like sharing itself.

## Sync Now

Sync Now runs one sync now, whatever its schedule says. The sync's conditions still apply: one set to Wi-Fi only does not run on mobile data, and the action's result says it is waiting and for what. It reports its progress while it works and is built to keep going past the half minute an ordinary action gets.

Its result has an **Outcome** you can branch on with an If action.

| Outcome | Meaning |
|---|---|
| Ran | The run finished. Files Copied, Conflicts and Problems say what it did |
| Nothing to Do | The run finished and both folders were already the same |
| Waiting | It could not run now. Reason says why: a locked vault, no network, Tailscale off |
| Needs approval | It stopped before changing anything. Open Ferry to review its changes |
| Failed | It could not finish. Reason holds the error's code |

## Sync Everything Due

Runs every sync that is due and whose conditions are met, the same way a background sync does, and also every sync with **Include in Shortcuts’ “Sync Everything Due”** switched on. This is the action for a nightly automation: one action, however many syncs.

## With App Lock on

Sync Now, Sync Everything Due, Get Sync Status and the locking actions work while Ferry is locked: they show no file name. Save to Ferry keeps the files on this device until Ferry is next open and unlocked, and saves them then. Open Folder and Unlock Vault open Ferry, which asks for Face ID first.

## Phrases

Say "Run my Ferry syncs" or "Sync" with a sync's name and "in Ferry" to Siri, or find the same actions in Spotlight.

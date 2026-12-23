# How a sync works

*A hub, its targets, and why a first crossing never deletes anything.*

> **Note:** Arrives in a later build. This page describes how it will work.

A sync keeps a folder here and a folder somewhere else the same. Think of it as a scheduled crossing: Ferry looks at both shores, works out what needs carrying, and carries it.

## The parts

- A **hub**: the folder at the centre.
- One or more **targets**: the folders it is kept in step with.
- A **mode**: which way things flow.
- **Triggers** and **conditions**: when a run starts, and when it is allowed to.

In the app the two sides are always named for what they are, such as iPhone and Home Server.

## Modes

| Mode | What it does | Good for |
|---|---|---|
| Mirror | The target becomes a copy of the hub. Deletions follow. Nothing flows back | Reference files on the phone; a backup of a device folder |
| Two-way | Changes on either side reach the other | Notes and working documents |
| Add only | New and changed files are copied to the target. Nothing is ever deleted | Scan and download folders |

## What a run does

1. **Trigger.** By hand, when Ferry opens, after a file is saved, on a schedule, or from a Shortcuts automation.
2. **Conditions.** Wi-Fi only by default; also charging, Tailscale, Low Power Mode, and whether each side answers.
3. **Scan and plan.** Both sides are listed and compared with Ferry's record of the last run. The result is a plan: a list of actions with sizes.
4. **Apply.** Each file goes to a temporary name, is checked, and is then moved into place, so a broken transfer never leaves half a file.

Ferry remembers how each file looked on each side after the last run. That record is what lets it tell "deleted here" from "new over there", and it is what makes two-way sync safe.

A run that cannot go ahead never fails quietly. It ends as *waiting*, with the reason named, or as *needs approval*, with its plan kept for you to read.

## Why nothing is deleted on a first run

On a first run Ferry has no record to trust, so it deletes nothing, in any mode. Files that match on both sides are noted as already in step. Files on one side are copied to the other. Files that differ become conflicts. The first run always shows its plan before doing anything.

## Guards

A run stops and asks before applying when:

- it would delete or overwrite more than a quarter of the files on a side, and more than ten files;
- a side that had files now looks empty;
- it is the first run of a pair;
- the plan would not fit in the free space.

An empty listing is never taken to mean "everything was deleted". Unplugged drives and wrong folders look exactly like that.

## What Ferry promises

- Nothing is lost: every file that existed before a run exists afterwards, in place, in a conflict copy, or in trash.
- Stopping a run at any moment is safe. The next run picks up where it was.
- Mirror and add-only never change the hub. Add-only never deletes.
- A first run never deletes.
- No plan over the guard is applied without your approval.

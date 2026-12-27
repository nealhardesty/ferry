# Nightly sync on iPhone and iPad

How to make a sync run every night without touching the phone, and how to check each morning
that it did. The same text, shorter, is in the app: Settings › Handbook › Nightly sync on iPhone.

## Why an automation

No iPhone app may run on a schedule of its own choosing (SPEC §15.1). iOS wakes Ferry when it
sees fit: about thirty seconds of background refresh now and then, minutes of background
processing usually at night on power. Ferry asks for both after every run and whenever a sync
changes, and most nights that is enough. It is never a promise.

A Shortcuts automation is yours, so iOS runs it when you said. That is the dependable way.

## Day one

1. **Give the sync a schedule.** In Ferry: Syncs, the sync, Edit, and under *When* choose
   *On a Schedule* › *Every Day at a Time*. Pick the hour, 2:00 for example. The schedule is what
   makes the sync count as due each night, and what lets Ferry tell you when it is late.
2. **Allow notifications** when the form offers it ("Tell Me When a Run Is Late or Needs Me…").
   An overdue notification is set in advance, so it arrives even when iOS gave Ferry no time.
3. **Check the row.** Back in Syncs the sync should say *Syncs in background*. If it says
   *Syncs when open*, one of its folders was picked from another app or iCloud Drive; iOS gives
   Ferry no access to those while it is closed (SPEC §19.6). Use a folder in Ferry's own storage.
4. **Check Background App Refresh.** Settings › Diagnostics › Background Runs shows whether it is
   on for Ferry. With it off iOS never wakes Ferry.
5. **Make the automation.** In the Shortcuts app: Automation › New Automation › Time of Day. Pick
   a time a few minutes after the sync's own, choose *Run Immediately*, and add Ferry's action
   **Run What Is Due**. Save.
6. **Optional, a second automation:** Charger › Is Connected, the same action. Run What Is Due
   does nothing when nothing is due, so it costs nothing to run it often.
7. **Try it once.** In Diagnostics › Background Runs press *Run a Wake Now*. A row appears saying
   what ran and what waited. That is exactly what a night's wake does.

Do not swipe Ferry away in the app switcher: iOS treats that as "stop waking this app" until it
is next opened. Leaving it in the switcher is fine.

## Each morning

- **The sync's row** says *Up to date* with last night's time. If it says *Overdue*, it names what
  it waited for (Wi-Fi, power, a locked vault, Tailscale); if it names nothing, iOS gave Ferry no
  time and the automation did not run.
- **Settings › Diagnostics › Background Runs** lists every wake, newest first: the time, what woke
  Ferry (*Shortcuts*, *Background processing*, *Background refresh*), how long it had, which
  syncs ran, which waited and why, and what Ferry then asked iOS for. The line under the list
  counts the last seven days. *Share This History as Text* gives the whole list as text.

## When a night is missed

| Background Runs shows | Meaning | Do |
|---|---|---|
| No row at all for the night | Neither iOS nor Shortcuts woke Ferry | Check the automation is on and set to Run Immediately; check Background App Refresh |
| A row, "waited: Waiting for Wi-Fi" (or power, Tailscale…) | Ferry ran and a condition was not met | Change the sync's conditions, or the circumstances |
| A row, "cut off for time" | iOS ended the wake before the run did | Nothing is lost; the next wake carries on. For S3 and Drive the rest was given to iOS to finish |
| A row, "Stopped to ask you" | A guard stopped the run (a first run, many deletions) | Open the sync and review its plan |

## What cannot run at night

- A sync with a folder picked from another app or from iCloud Drive: only while Ferry is open.
- A sync whose vault is locked: it waits, and says so. Vaults lock on their timer; keep the
  vault's password in the keychain and set the vault not to lock, or expect to unlock.
- A USB drive.

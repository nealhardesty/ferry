# Nightly sync on iPhone and iPad

How to make a sync run every night without touching the phone, and how to check each morning
that it did. The same text, shorter, is in the app: Settings › Help › Nightly sync on iPhone.

## Why an automation

No iPhone app may run on a schedule of its own choosing (SPEC §15.1). iOS starts Ferry in the
background when it sees fit: about thirty seconds of background refresh now and then, minutes of
background processing usually at night on power. Ferry asks for both after every run and whenever
a sync changes, and most nights that is enough. It is never a promise.

A Shortcuts automation is yours, so iOS runs it when you said. That is the dependable way.

## Day one

1. **Give the sync a schedule.** In Ferry: Syncs, the sync, Edit, and under *When* choose
   *On a Schedule* › *Every Day at a Time*. Choose the hour, 2:00 for example. The schedule is
   what makes the sync count as due each night, and what lets Ferry tell you when it is late.
2. **Allow notifications** when the form offers it ("Tell Me When a Run Is Late or Needs Me…").
   An overdue notification is set in advance, so it arrives even when iOS gave Ferry no time.
3. **Check the row.** Back in Syncs the sync should say *Syncs in background*. If it says
   *Syncs when open*, one of its folders is a folder from Files (in another app or in iCloud
   Drive); iOS gives Ferry no access to those while it is closed (SPEC §19.6). Use a folder in
   On My iPhone › Ferry instead.
4. **Check Background App Refresh.** Settings › Diagnostics › Background Activity shows whether it
   is on for Ferry. With it off iOS never starts Ferry in the background.
5. **Make the automation.** In the Shortcuts app: Automation › New Automation › Time of Day.
   Choose a time a few minutes after the sync's own, choose *Run Immediately*, and add Ferry's
   action **Sync Everything Due**. Save.
6. **Optional, a second automation:** Charger › Is Connected, the same action. Sync Everything Due
   does nothing when nothing is due, so it costs nothing to run it often.
7. **Try it once.** In Diagnostics › Background Activity press *Test Background Sync*. A row
   appears saying what ran and what waited. That is exactly what a night's background sync does.

Do not swipe Ferry away in the app switcher: iOS treats that as "stop starting this app" until it
is next opened. Leaving it in the switcher is fine.

## Each morning

- **The sync's row** says *Up to date* with last night's time. If it says *Overdue*, it names what
  it waited for (Wi-Fi, power, a locked vault, Tailscale); if it names nothing, iOS gave Ferry no
  time and the automation did not run.
- **Settings › Diagnostics › Background Activity** lists every background sync, newest first: the
  time, what started Ferry (*Shortcuts*, *Background processing*, *Background refresh*), how long
  it had, which syncs ran, which waited and why, and what Ferry then asked iOS for. The line under
  the list counts the last seven days. *Share This History as Text* gives the whole list as text.

## When a night is missed

| Background Activity shows | Meaning | Do |
|---|---|---|
| No row at all for the night | Neither iOS nor Shortcuts started Ferry | Check the automation is on and set to Run Immediately; check Background App Refresh |
| A row, "waited: Waiting for Wi-Fi" (or power, Tailscale…) | Ferry ran and a condition was not met | Change the sync's conditions, or the circumstances |
| A row, "cut off for time" | iOS ended the background sync before the run finished | Nothing is lost; the next background sync continues from there. For S3 and Drive the rest was given to iOS to finish |
| A row, "Needs approval" | A safety check stopped the run (a first run, many deletions) | Open the sync, choose Review Changes, then Approve |

## What cannot run at night

- A sync with a folder from Files, in another app or in iCloud Drive: only while Ferry is open.
- A sync whose vault is locked: it waits, and says so. Vaults lock on their timer; keep the
  vault's password in the Keychain and set the vault not to lock, or expect to unlock.
- A USB drive.

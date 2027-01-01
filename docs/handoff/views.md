# Handoff: views, links and automation on Android (ranks 21 and 22)

## What exists

| What | Where (under `android/app/src/main/kotlin/com/roadwaffle/ferry/`) |
|---|---|
| Tree view | `ui/browse/FolderTree.kt` (what is open, and its lines), `ui/browse/TreeRows.kt`; held by `FolderModel`, drawn in `FolderScreen`'s one list |
| Slideshow of a folder | `ui/browse/FolderSlideshow.kt`; what it shares with the viewer's: `ui/viewers/Slideshow.kt` |
| Slideshow in the viewer | `ui/viewers/ViewerSlideshow.kt` |
| Links `ferry://` | `runtime/FerryLink.kt` (pure), `ui/automation/Links.kt`; the question is in `SyncScreen` |
| Shortcuts on the icon | `res/xml/shortcuts.xml`; the debug copy's own package is in `src/debug/res` |
| What other apps may ask | `runtime/Automation.kt`, `runtime/AutomationReceivers.kt`, `SyncWorker` with `BY_APP`; Settings › Automation: `ui/automation/AutomationScreen.kt` |
| Ferry among an automation app's plug-ins | `ui/automation/AutomationActivity.kt` |

The contract for other apps is `docs/guides/automation-android.md`.

## How to run and test it

`make android-test` has `FolderTreeTest`, `SlideshowTest`, `FerryLinkTest` and `AutomationTest`, against the
real core. `make android-walk-views DEVICE=<serial>` walks all of it in an emulator; `ONLY=<steps>` takes some
of its steps, and pictures are in `android/build/views`.

## Why it is so

- A request needs the switch **and** a key. With the switch alone, any app on the phone could start syncs once
  one of them may: Android does not tell a receiver who sent a broadcast.
- Answers have codes and numbers, never a name, and go only to the app named in `reply_to`.
- App Functions are not used: they need a library that is still alpha.
- The plug-in protocol's way of reporting the end of a run is left out: it has Ferry send an intent that
  another app wrote.

## What surprised

- The emulator's H.264 decoder (`c2.goldfish.h264.decoder`) fails on films the emulator records itself. The walk
  plays silence under a film's name, and passes by a file nobody can play: no moving picture has been seen in a
  slideshow yet. Try one on a phone.
- A player that leaves the screen is paused, and that looks like a pause by a call. `MediaViewer` tells the two
  apart, or every film that is left would stop the slideshow.
- A broadcast that no installed app receives leaves no trace in `dumpsys activity broadcasts`.
- A run another app starts while Ferry is closed cannot become a foreground service (Android 12 and later), so
  it has WorkManager's ten minutes, and goes on at the next run.
- The plug-in's page needs the category `DEFAULT`, or an app that opens it by its action alone finds nothing.
- Answers reach an app that Ferry has never seen without `<queries>` (tried with a small app on Android 17).

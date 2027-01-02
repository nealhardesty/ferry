# Android: servers, Git and the app itself

What "D" of `android-catch-up.md` asked for, and where it is. Kotlin paths are below
`android/app/src/main/kotlin/com/roadwaffle/ferry/`; new texts are in `strings_app_more.xml`.

| What | Where |
|---|---|
| Right click | `ui/common/RightClick.kt`: `Modifier.rightClick` (heard before the row's own gestures) and `PointedMenu`, which opens at the pointer |
| Keys | `ui/wide/Keys.kt`: Transfers (Ctrl Shift T), Refresh (Ctrl Shift R). Browse, Syncs and Recents were there on a phone already |
| Notices | `words/NoticeWords.kt`, `runtime/Notices.kt`; a locked vault has Unlock (`Destination.Vault`) |
| Turn Off after Stop | `runtime/StoppedSyncs.kt`, `ui/syncs/TurnOffStopped.kt` |
| The strip of running syncs | `ui/wide/StatusStrip.kt`; when it comes and goes is `StripTiming.kt`, pure; several runs are `RunningSyncs.kt`. In a folder it stands in `Foot` of `Layout.kt` |
| Automation | The switch is the app's own setting, `app.automation.use_ferry`; the core's `automation.allow_other_apps` was the narrower leave of 0.13 and is only put back to off. `runtime/Automation.kt`, `AutomationReceivers.kt` (`AutomationDoor` is the activity), `AskedFiles.kt` (which files are taken), `AskedNotice.kt`, `CarryWorker.kt`; the sentence is `words/AutomationWords.kt`; choosing is `ui/automation/ChooseMore.kt`. For people: `docs/guides/automation-android.md` |
| Tailscale | `runtime/Tailnet.kt` (pure), `ui/connections/Tailscale.kt` |
| S3, plain HTTP, one share | `ui/connections/ConnectionForm*.kt` |
| Git | `words/GitText.kt` (pure) with `ui/git/Written.kt`; `NewRequest` in `PullRequestScreens.kt`; Discard in `ChangesScreen.kt` and `DiffScreen.kt` |
| About, last start | `ui/settings/AboutScreen.kt`, `ui/diagnostics/DiagnosticsScreen.kt` |

Rules to keep: no request opens a vault, deletes, or answers a question; a file another app names is
read only from the storage every file manager shows; a name that is taken is always asked about.

Try it: `make android-walk-app-more DEVICE=<serial>` (`ONLY=right_click` for one step). It needs no
server. Its mouse is made with Android's `uinput`.

`MainActivity` is exported, so any app can start it with any extras. Where Ferry itself sends a person
(`Destination.opening`: notifications, the icon's shortcuts, `AutomationDoor` once it has checked the key)
goes through `.FromFerry`, an alias of the same screen that is not exported; `Destination.of` heeds nothing
else. Links (`ferry://`) and shared files come through `MainActivity` as before; they bring up no vault.

Found on the way (2027-01-02): the icon's three shortcuts opened nothing, in the released app too. Android
reads `targetPackage` in `shortcuts.xml` as it is written and resolves no `@string` there. So
`app/src/main/res/xml/shortcuts.xml` and `app/src/debug/res/xml/shortcuts.xml` are two files, and
`ShortcutsTest` holds them together. The walk had started the screens by itself and saw nothing; it now
presses the icon.

The main walk's `ONLY=` leaves out what a later step needs: `schedule` comes before `told_to_sign_in`, and
`make_sync` before `automation` in the walk of the views. Its step `phone_restarts` restarts the emulator.

## Request to the core (the Mac's): Stop should hold for a sync that runs on change

**Steps.** A folder of 6000 small files on the phone, *Sync to This Phone* (one tap; it runs when files
change). Press Stop while it runs.

**Seen** (emulator, Android 16): stopped at 1703 of 6000. Within a minute it ran again by itself: 1284 of
6000 and rising. Stop works only until the next such run, and each run that is stopped causes another.

**Why.** Two halves, and mending one alone does not help:

1. `core/crates/ferry-ffi/src/background.rs`, `run_ended`: the change that is noted for the sync is
   forgotten only when the run *settled*, and `settled` is `Done | DoneWithIssues`
   (`sync_runs.rs`, the call of `run_ended`). A run that was cancelled ends as `Failed`, so a change
   noted while it ran stays, `settle_then_run` has waited for the run to end, and `run_changed` starts
   the next.
2. Android's `ChangeWatcher` sees what the run itself wrote and calls `note_changed`, during the run and
   once more about two seconds after its last file. SPEC §5.7 allows that: it "costs one further run,
   which finds nothing to do". After a Stop that further run finds everything that was left.

**Proposal.** A run that ends because a person cancelled it (`code == "cancelled"`, not `out_of_time`)
forgets the changes noted for that sync until then, and for the trigger's delay after its end a
`note_changed` from a watcher is not counted for that sync. A change made through Ferry, a later one, a
schedule, opening Ferry and Sync Now count as ever. Nothing is lost: every run compares everything, so
the next one finds whatever came in between. SPEC §5.7 would say: *a person's Stop holds until something
changes anew*.

**iPhone and iPad.** Half 1 is the same core. Half 2 is not there, as far as the code says:
`apple/Ferry/Services/Background/FolderWatchers.swift` uses file presenters, which hear of *other*
processes that write with file coordination, and the core writes without. So an iPhone should go on by
itself only when another app, or Ferry outside the sync, changed something during the run that was
stopped. Read, not tried: there is no Mac here.

**Meanwhile, in the Android app:** once such a sync was stopped, *Turn Off* stands beside it: in the strip
(for ten seconds), in Syncing Now, on the sync's screen and on the run's, with the reason
(`runtime/StoppedSyncs.kt`, `ui/syncs/TurnOffStopped.kt`). It goes when the sync ran to its end or
somebody started it. Once the core holds a Stop, both files and their four uses can go.

Not done: several windows. Each needs its own stacks, keys and memory (`Shell`), and
`Destination.pending`, `RightClicked` and the share inbox are one for the whole app today. The QR code
of a Google client ID is read by the phone's own camera (SPEC §8.5), so Ferry asks for no camera.

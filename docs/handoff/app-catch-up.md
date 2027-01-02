# Android: servers, Git and the app itself

What "D" of `android-catch-up.md` asked for, and where it is. Kotlin paths are below
`android/app/src/main/kotlin/com/roadwaffle/ferry/`; new texts are in `strings_app_more.xml`.

| What | Where |
|---|---|
| Right click | `ui/common/RightClick.kt`: `Modifier.rightClick` (heard before the row's own gestures) and `PointedMenu`, which opens at the pointer |
| Keys | `ui/wide/Keys.kt`: Transfers (Ctrl Shift T), Refresh (Ctrl Shift R). Browse, Syncs and Recents were there on a phone already |
| Notices | `words/NoticeWords.kt`, `runtime/Notices.kt`; a locked vault has Unlock (`Destination.Vault`) |
| The strip of running syncs | `ui/wide/StatusStrip.kt`; when it comes and goes is `StripTiming.kt`, pure; several runs are `RunningSyncs.kt`. In a folder it stands in `Foot` of `Layout.kt` |
| Automation | `runtime/Automation.kt`, `AutomationReceivers.kt` (`AutomationDoor` is the activity), `AskedFiles.kt` (which files are taken), `AskedNotice.kt`, `CarryWorker.kt`; the sentence is `words/AutomationWords.kt`; choosing is `ui/automation/ChooseMore.kt`. For people: `docs/guides/automation-android.md` |
| Tailscale | `runtime/Tailnet.kt` (pure), `ui/connections/Tailscale.kt` |
| S3, plain HTTP, one share | `ui/connections/ConnectionForm*.kt` |
| Git | `words/GitText.kt` (pure) with `ui/git/Written.kt`; `NewRequest` in `PullRequestScreens.kt`; Discard in `ChangesScreen.kt` and `DiffScreen.kt` |
| About, last start | `ui/settings/AboutScreen.kt`, `ui/diagnostics/DiagnosticsScreen.kt` |

Rules to keep: no request opens a vault, deletes, or answers a question; a file another app names is
read only from the storage every file manager shows; a name that is taken is always asked about.

Try it: `make android-walk-app-more DEVICE=<serial>` (`ONLY=right_click` for one step). It needs no
server. Its mouse is made with Android's `uinput`.

Open, in the core: Stop ends the run, but a sync that runs when a file changes begins again within
seconds, because what the stopped run had copied counts as a change (SPEC §5.7). The app cannot take
that back.

Not done: several windows. Each needs its own stacks, keys and memory (`Shell`), and
`Destination.pending`, `RightClicked` and the share inbox are one for the whole app today. The QR code
of a Google client ID is read by the phone's own camera (SPEC §8.5), so Ferry asks for no camera.

# Welcome, Diagnostics, the keyboard, drawings, and what a screen reader needs (Android)

What exists, in `android/app/src/main/kotlin/com/roadwaffle/ferry/`:

- **Welcome**: `runtime/Welcome.kt` (when), `ui/welcome/WelcomeScreen.kt`. Three steps on a fresh install, until gone
  through or skipped. A file shared to Ferry, or a notification, comes first.
- **Diagnostics**: `ui/diagnostics/`. `runtime/WakeLog.kt` holds each time Ferry worked while closed, one JSON line a
  change in `support/background/wakes.jsonl`. It is begun before the work, so that a wake the process did not survive is
  there, and the next start adds why (`ApplicationExitInfo`). `DiagnosticReport.kt` writes the page to share.
- **Keys**: `ui/wide/Keys.kt` (the table), `ui/browse/FolderKeys.kt` (a folder's), `MainActivity` (those without Ctrl).
- **A touch and a sentence at the end** of a run or a transfer: `ui/Touches.kt`, for the whole app in one place.
- **Drawings**: `ui/common/Decoration.kt`. An `EmptyState` takes a `Drawing`. Nothing else may: SPEC §22.6 says where.
- **A row read as one line**, with its actions: `Modifier.worked` in `FolderKeys.kt`. A row that is a switch takes
  `Modifier.switched(on)`.

Run: `make android-test`, and `make android-walk-touches DEVICE=<serial>` (`ONLY=welcome,keys,reader,diagnostics,wakes,
drawings,crossing,large`). Every other walk passes over Welcome in `walk.fresh_install()`.

Not there:

- Export of the configuration: the core has none.
- No TalkBack was at hand. What it is given was read in the accessibility tree; nobody has listened to it.

What surprised:

- A `Surface` makes its child as large as itself. A one-dp node for announcements covered the whole window in the
  accessibility tree, and nothing else was left in it. It sits in a `Box` of its own.
- A bottom sheet does not close with Escape, as a dialog does. `Sheet.kt` does it.
- Android calls `onKeyShortcut` only for keys with Ctrl; the others arrive in `onKeyDown`.
- A row of a folder is one line for a screen reader, so a walk reads its name with `walk.words`, not from `text`.
- A walk switches Android's animations off, and then the drawings lie still. `crossing` switches them on.

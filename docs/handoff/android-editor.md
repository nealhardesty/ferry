# The text editor on Android

Written from SPEC §22.2 and the iPhone's editor. Everything is in `android/app/src/main/kotlin/com/roadwaffle/ferry/ui/editor/`.

## What exists

- `OpenText` is one text that is open: reading, saving, drafts, questions. `OpenTexts` has each of them once, so that two panes cannot hold two versions of one file. It outlives its screens while something is unsaved.
- `TextFiles` reads and writes through the core alone (`begin_save`). Nothing goes through a file of the app's.
- `Drafts` keeps unsaved text: a file in the app's storage, or memory alone for a vault.
- `EditorScreen`, `EditorBars`, `EditorDialogs` are the screen. `EditorView` is Sora Editor with Ferry's keys, keyboard, clipboard and TalkBack.
- `FoldedText` cuts a line of more than 4,000 characters into pieces for the screen. The mark between them is U+000D, which no text in memory has otherwise, since endings are made one on reading. `plain()` is always the text of the file.
- `color/` has the colors, all Ferry's own. They are made on a thread of their own, in small batches.
- `EditorEntries` has what other screens show of it: Edit in a file's menu, Notes Beside It, the question at launch.

## Sora Editor

`io.github.rosemoe:editor`, LGPL 2.1, the one library of that licence (`scripts/android/notices.py` knows it by name). Ferry changes nothing in it. Its duties are met by the notice, the licence's text and the way to build with another version, all in Acknowledgments. Whoever raises its version looks at `EditorView`, which overrides what its documentation does not promise.

## Trying it

- `make android-test` has the rules, the saves and the vault against the real core (`OpenTextTest`).
- `make android-walk-editor DEVICE=<serial> APK=<debug file>` uninstalls Ferry in that emulator and walks through it. `ONLY=vault,draft` does some steps. `server` needs `make stores-up`.

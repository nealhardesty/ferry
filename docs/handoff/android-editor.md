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

## What surprised

- **Gboard corrects although it is asked not to.** With "no suggestions" it still made "recieve" into "receive". Only in a field for a password that can be seen does it write what was typed, so the editor is one. Such a field has no Japanese or Chinese, and no dictation: whoever has a keyboard for a language that is composed keeps the plain field (`Typing.isComposed`).
- `adb shell input text` goes past all of that: the keyboard is only tried by tapping its keys. After an injected Ctrl, Gboard holds Ctrl for pressed, and its Backspace takes whole words. That is the test, not the editor.
- A Compose state compares with `equals`, and Sora's `Content` is equal when its words are. The text of an empty file never took the place of the empty one before it, and nothing typed in a new file was noticed. `OpenText.content` compares by identity.
- Sora says it cannot be edited for as long as it lays out the lines: `mayType` is what was meant, `isEditable` what it says now.
- Sora sends Enter from the keyboard round by the window, and the next letter can overtake it. `EditorView.Keyboard` writes it at once.
- Sora's Undo takes a replacement of nothing together with the deletion before it, and brings back both. `FoldedText.replace` makes an insertion of it.
- Sora takes the focus with every selection, also from the field one is searching in (`leavesFocus`).
- A WebView in Compose wraps its page unless it is told otherwise, and then `100vh` is zero.

## Not done

- Nobody has listened to it with TalkBack; what TalkBack is told is checked.
- The state of a Git repository after a save is tried by a unit test only (the folder is told of the save).
- It was not tried with Google Drive, nor on a phone that is not an emulator.

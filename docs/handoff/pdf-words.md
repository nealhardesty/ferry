# The words of a PDF on Android

Built 2027-01-01. What it does is SPEC §22.10. Everything is in `android/app/src/main/kotlin/com/roadwaffle/ferry/ui/viewers/pdf/words/`.

| What | Where |
|---|---|
| What the renderer says of each letter | `PdfSheet.words()` and `letters()` in `PdfSource.kt`; `PageLetters` |
| Letters to lines, in the order they are read: columns, turned pages, letters that come one by one | `PageRows` |
| Lines to paragraphs, and the column a finger is in | `Paragraphs` |
| A page's words, and where any part of them stands | `PageText`: search, selecting, text and voice all count in its `text` |
| Sentences; the language of a page; looking for words | `Sentences`, `Language`, `WordSearch` |
| One document's words, in memory only | `PdfWords`; `forget()` drops them |
| What lies over a page: the spoken sentence, a selection, its handles and the system's bar | `WordsLayer`, given a `WordsUse` |
| Show as Text, and its two rows for Reading Options | `TextPages`; `TextOptions` in `SpeechBar.kt` |
| Read Aloud: what is said when | `PdfSpeech`, which knows nothing of Android: `Voice` and `Stage` are stood in for in its test |
| The phone's voices; the sound, the lock screen and the service | `PhoneVoice`; `PhoneStage` and `SpeechService` in `SpeechService.kt` |
| Its buttons, and what is said when it cannot read | `SpeechBar`, `SpeechTroubles` |
| Text size and speed | `WordOptions`, kept by the core for every document |

## How to test

`make android-test` for the rules. `make android-walk-pdf-words DEVICE=<serial>` for the rest, in an emulator; `ONLY=aloud`
does one step. The emulators with Google's services have a voice (Speech Services by Google), so that Read Aloud is really
tried there; nobody has listened to it.

`Printed` in the tests makes a page as Android's renderer gives it. A surprise from a real document belongs there first.

## What Android's renderer gives (measured on Android 17, 2027-01-01)

- The text of a page is one string without places. A letter's box comes from `selectContent(i, i + 1)`, about 4 µs each.
  Boxes are whole points and as high as the letter happens to be, so a line's type size is told by kinds of letters.
- The text and `selectContent` do not count alike: after each word parted at the end of a line the number to ask for is
  two lower than the letter's place in the text. Words went missing until `LetterPlaces` compared every letter.
- Words come in the order the document draws them. Two columns drawn line by line come as one line; `PageRows` parts them.
- Hebrew and Arabic come in the order they are read. A turned page comes with its last line first.
- One emoji on a page makes each letter a line of its own. Japanese may come as radicals, which the system's search does not find.

## What surprised

- The voice sounds in the speech engine's process, so Android did not count Ferry among the apps that play, and the buttons
  of headphones went nowhere. `PhoneStage.beHeard` plays half a second of silence for that.
- A Compose layout that says it is higher than its room is put in the middle of it. Every zoom in One Page was too far
  down by half the rest until `wideAt` in `PdfCanvas.kt` said no more than the room.
- A speech engine that is only starting answers that it failed. `PhoneVoice` asks three times, and says that the phone has
  no voice only where no engine is installed.
- The page's number comes and goes by itself. The voice's buttons stand below it, or they slide from under a finger.
- The system's bar over a selection is in no `uiautomator` dump; the walk presses it by its place.

## Not there

- Recognize Text. ML Kit's disclosure page names usage data it collects and no way to switch it off; Tesseract would add
  about 13 MB of somebody's prebuilt code and language data. A recognizer in the Rust core would serve both apps.
- A selection over more than one page, and Read Aloud from Here in the text view (as on the iPhone).
- When the app lock closes over a document, the document goes and the voice with it.

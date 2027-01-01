# pdf-reader: the reader's own screen on Android (SPEC §22.10)

**What exists**, in `android/app/src/main/kotlin/com/roadwaffle/ferry/ui/viewers/pdf/`:

- `PdfReader.kt` is the state of one open document; each pane has its own. `PdfCanvas.kt` draws the pages.
- `PdfLooks.kt` is Reading Options, `PdfPaper.kt` the papers, `ReadingOptions.kt` what is the same in every document.
- `PdfFoot.kt` is the line through the document and the page's number, with the bars and without.
- `PdfContents.kt`, `PdfPeekCard.kt` (a finger held on a link), `SelfScroll.kt`.
- `PdfKeeper.kt` writes the place in order; `ReadingCaches.kt` keeps the pictures of Continue Reading.
- `ui/browse/ContinueReading.kt` and `RecentsScreen.kt`. `ContinueReadingSwitch(ferry)` can stand in Settings too.

**Test:** `make android-test`, and `make android-walk-pdf DEVICE=<serial>` (`ONLY=line,edges` for some of its steps).

**How the three parts meet** (this one, [the words](pdf-words.md) and [the file](pdf-file.md)):

- `reader.inside` is Ferry's own reading of the file (`PdfFile`): chapters, pictures, links. It is `null` where it cannot
  be read or counts its pages otherwise than the renderer. Then there are no chapters, no strokes and no time left in
  the chapter, pictures turn dark with their page, and links come from the renderer. Everything else works.
- `WordsLayer` lies over each page and selects a word that is held, except where `reader.linkAt` finds a link inside
  the document: that one is for `PdfTouches.hold`, which shows the card. A held web link selects its words.
- Two taps go to `fitColumn` first and then to zooming.
- Show as Text and its size stand in Reading Options, by `PdfLooks(words = …)`. `TextPages` takes its paper from there.
- `PdfReader.follow()` holds what must go on without a screen: the voice turns the pages, a vault that locks ends it,
  and scrolling by itself and reading aloud end each other.
- While it is read aloud, the time a page takes does not count for the time left.

**Missing:** Notes Beside It (no editor on Android).

**Surprises:** a `LazyColumn` page that is jumped to must stay "the page" until a finger moves it, since the last page
never comes to the top.

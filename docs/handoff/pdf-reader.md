# pdf-reader: the reader's own screen on Android (SPEC §22.10)

**What exists**, in `android/app/src/main/kotlin/com/roadwaffle/ferry/ui/viewers/pdf/`:

- `PdfReader.kt` is the state of one open document; each pane has its own. `PdfCanvas.kt` draws the pages.
- `PdfLooks.kt` is Reading Options, `PdfPaper.kt` the papers, `ReadingOptions.kt` what is the same in every document.
- `PdfFoot.kt` is the line through the document and the page's number, with the bars and without.
- `PdfContents.kt`, `PdfPeekCard.kt` (a finger held on a link), `SelfScroll.kt`.
- `PdfKeeper.kt` writes the place in order; `ReadingCaches.kt` keeps the pictures of Continue Reading.
- `ui/browse/ContinueReading.kt` and `RecentsScreen.kt`. `ContinueReadingSwitch(ferry)` can stand in Settings too.

**Test:** `make android-test`, and `make android-walk-pdf DEVICE=<serial>` (`ONLY=line,edges` for some of its steps).

**Seams for text, speech and selection:**

- `PdfLooks(words = …)` is the place of Show as Text and its size; `reader.asText` and `showAsText(on)` keep it.
- `PdfTouches(onHeld = …)` gets a finger held on anything that is no link. What a touch does is decided only there.
- `reader.within { it.… }` asks Ferry's own reading of the file (`PdfFile`), one question at a time.
- `reader.isSpoken` keeps the voice's time out of the person's pace.

**Without `PdfFile`** (its `open` gives `null`) there are no chapters, no strokes, no time left, and pictures turn dark
with their page. Everything else works. The walk says which steps it skipped for that.

**Merging with Save or Print Pages** (pdf-file): both opened the `PdfFile`. Keep `inside` and `askedForPassword` of this
side, from the other take `taking`, its menu entry and its sheet, and add its check `found.count == count` in `lookInside`.

**Missing:** Notes Beside It (no editor on Android). The card for a link begins at the head of the page it leads to,
since `PdfLink` does not say how far down it points.

**Surprises:** a `LazyColumn` page that is jumped to must stay "the page" until a finger moves it, since the last page
never comes to the top.

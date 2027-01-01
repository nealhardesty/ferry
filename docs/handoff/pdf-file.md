# pdf-file: what Ferry reads from a PDF by itself (Android)

**What exists**

- `android/…/ui/viewers/pdf/file/`: a small reader of PDF structure, written from ISO 32000, with no library and
  nothing of Android in it but `Rect`. `PdfFile.open(file, password)` gives chapters, where a page's pictures stand,
  what the author allows, its links, and a new document out of some pages. It is null where the file cannot be read by it.
  `PdfObjects` is the heart: an object is read when it is asked for. `PdfScan` looks through the file when the list
  of places is wrong. `PdfDrawing` reads the instructions of a page; `PdfExtract` and `PdfWriter` make the new one.
- `PdfTakePages.kt` (the sheet), `PdfPrinting.kt`, `PdfPageRange.kt`, and `runtime/TakenPages.kt`, which makes the
  files in `cache/ops/pages` and saves through the core's `upload`, never over a file.
- `PdfReader.inside` is the open `PdfFile`, there a moment after the pages are; `PdfReader.taking` opens the sheet.

**Running it**

- `make android-test`: `PdfStructureTest`, `PdfPicturesTest`, `PdfExtractTest`, `PdfLockTest`, `PdfPageRangeTest`,
  `TakenPagesTest`. The locked documents in `test/resources/pdf` were made with qpdf, so that the locks are
  checked against something Ferry did not write.
- `make android-walk-pdf-pages DEVICE=<serial>`: saves, prints and copies in an emulator.

**Limits, on purpose**

- A file is hostile input. Everything has a limit: how deep, how many, how much unpacks to how much. Past one the
  answer is null, empty or an `IOException`. What fails inside is a `PdfFault`.
- A page in the new document has lost its tags for screen readers, its place in articles, and media that plays.
  Fields of a form stay, each on its own; a signature keeps its look and is not valid any more.
- Only what a page uses of a shared list of pictures and fonts comes along, unless a form on it draws with the
  page's own list.

**What surprised**

- Android's renderer (17) follows a link that is an action (`/A` with GoTo) and passes over one that only names its
  place (`/Dest`), which many documents have. So new documents are written with the action, and `PdfFile.links` gives
  both kinds, on every Android. `PdfReader.linkAt` does not use it yet.
- qpdf refuses to open metadata locks below AES, so there is no RC4 document with plain metadata among the tests.
- Comparing rectangles with MuPDF: it gives them before the page is turned, and does not cut them by a path.

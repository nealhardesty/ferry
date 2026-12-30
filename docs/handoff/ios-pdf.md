# The PDF reader on iPhone and iPad

Built on 2026-12-30 on branch `ios-pdf`. What it does is SPEC §22.10; what surprised is SPEC §27, 2026-12-30.

## Where things are

| What | Where |
|---|---|
| Where a file was left, and bookmarks | `core/crates/ferry-db/src/reading.rs` (schema 10), `ferry-ffi/src/reading.rs`; inside a vault only in memory |
| What follows a rename, a move and a deletion | `ferry-db/src/places.rs`, reached only through `Ops::item_moved` and `Ops::item_deleted` |
| The reader itself: layout, page, zoom, margins | `apple/Ferry/Features/Viewers/PDF/PDFReader.swift` |
| The system's view, and what it does not do by itself: size, place in the scroll, keys, taps, links | `PDF/PDFCanvas.swift` |
| Search, contents, page pictures, margins, dark pages | `PDFSearch`, `PDFFind`, `PDFContents`, `PDFImages`, `PDFDark` |
| The viewer's bar, the page number, the swipe from file to file | `ViewerScreen.swift`, `PDFReaderView.swift`, `ViewerPager.swift` |
| The PDFs the tests read | `apple/Ferry/Core/PreviewPDF.swift`, made at run time; none is in the repository |

**The pager is a commit of its own**, after the reader's. It serves every kind of file. Taken back alone, the app stands
still as soon as a PDF's viewer goes to another file or opens its menu: then the reader has to go with it, or the focus
has to be kept out of its pages in another way.

**A page that turns is left alone** (0.11.0, after crashes found in the tests' own reports; SPEC §27, 2026-12-30). In the
reader whatever hands pages to PDFKit goes through `PDFReader.ask(_:)`, which waits for `PagerRest`. Something new that
changes the layout, the document or the page has to go the same way. No unit test can make the crash itself; `PageTurn` in
the unit tests sees each time whether the turner was given anything before its page had landed.

**The swipe from file to file is a scroll view of Ferry's own** (`PagesController` in `ViewerPager.swift`), with no page
controller of the system's: the page on screen, and a neighbour while some of it is in sight. Pages come and go at rest or
as a finger begins the next swipe, and the index is told at rest.

## How to test

`make ios-test ONLY=FerryUITests/PDFFlowTests`, `ONLY=FerryUITests/ViewerPagerFlowTests`, `ONLY=FerryTests/PDFReaderTests`,
`ONLY=FerryTests/ViewerPagerTests`; `readingLeavesNothing` in `VaultLiveTests` for vaults. `-FerryPageNumberStays YES`
keeps the page number on screen; `-FerryPreviewRoll YES` adds a folder of a hundred photos.

## Not done, or not proven

- **The paged layouts can still end the app.** On 2026-12-30 at 18:11, with every repair in place, PDFKit's own page
  turner failed on an iPad (one page at a time, a swipe while the bars came and went, the 18th of a run; 480 flicks
  before it on that iPad were good). Ferry had no call in the stack. Continuous scrolling and the pager from file to
  file have no `UIPageViewController`.

- **Devices.** Everything ran on simulators with iOS 27.3. No iPhone or iPad was held in a hand.
- **VoiceOver itself was not run**: labels, values and the adjustable page number are there by the code, and the pager
  answers the swipe of three fingers (`accessibilityScroll`), which only a unit test has tried.
- **Home and End** are wired; the simulator did not deliver them. Command Up and Down, which iPad keyboards have, are tested.
- **A file in a vault or on a server** is read from a working copy, as before. How long a very large one takes was not measured.
- **A rename by a sync** is not followed on its other side: the file begins anew there.
- **Dark Pages turns pictures into negatives.** Telling a picture from the page is not reliable with PDFKit.
- **Forms** are shown and cannot be filled in; what was typed would be lost, since the file is never written.

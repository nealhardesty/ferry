# The PDF reader on iPhone and iPad

Built on 2026-12-30 on branch `ios-pdf`. What it does is SPEC §22.10; what surprised is SPEC §27, 2026-12-30.

## Where things are

| What | Where |
|---|---|
| Where a file was left, and bookmarks | `core/crates/ferry-db/src/reading.rs` (schema 10), `ferry-ffi/src/reading.rs`; inside a vault only in memory |
| What follows a rename, a move and a deletion | `ferry-db/src/places.rs`, reached only through `Ops::item_moved` and `Ops::item_deleted` |
| The reader itself: layout, page, zoom, margins | `apple/Ferry/Features/Viewers/PDF/PDFReader.swift` |
| The system's views, one for the scroll or one for each spread, and what they do not do by themselves: size, place in the scroll, keys, taps, links | `PDF/PDFCanvas.swift` |
| Search, contents, page pictures, margins, dark pages | `PDFSearch`, `PDFFind`, `PDFContents`, `PDFImages`, `PDFDark` |
| The viewer's bar, the page number, the swipe from file to file | `ViewerScreen.swift`, `PDFReaderView.swift`, `ViewerPager.swift` |
| The row in which pages and files stand | `PageRow.swift`, `PagerRest.swift` |
| The PDFs the tests read | `apple/Ferry/Core/PreviewPDF.swift`, made at run time; none is in the repository |

**The pager is a commit of its own**, after the reader's. It serves every kind of file. Taken back alone, the app stands
still as soon as a PDF's viewer goes to another file or opens its menu: then the reader has to go with it, or the focus
has to be kept out of its pages in another way.

**Pages are turned by a scroll view of Ferry's own** (`PageRow.swift`), with no page controller of the system's: that one
ended the app within a swipe (SPEC §27, 2026-12-30), and `make ios-lint` refuses it. One row serves both the files a swipe
apart (`PagesController` in `ViewerPager.swift`, a page of SwiftUI's each) and the pages of a PDF (`PDFCanvas`, a `PDFSheet`
for each spread, all on one document). It holds the page on screen and one to either side. Pages come and go at rest or as
a finger begins the next swipe, a new size is laid out in one pass, and what is on screen is told at rest. Of a row in a
row the inner one has the finger, and keeps it at its ends.

A `PDFSheet` shows its own pages only: whatever moves the system's view elsewhere (a link, a selection, a key) comes to
`strayed`, the row turns and the view goes home. The sheets are used again and not made anew, for PDFKit holds each for
seconds (SPEC §27). Continuous Scroll is one `PDFSheet` with all pages, outside the row.

**A vault that locks closes its open files**, in every viewer (`Browse/VaultLock.swift`, SPEC §10.5), and what a person
does in a viewer keeps the vault open (`ViewerChrome.used`, called by `PaneWatch`, the viewer, the editor and the player).

## How to test

`make ios-test ONLY=FerryUITests/PDFFlowTests`, `ONLY=FerryUITests/ViewerPagerFlowTests`, `ONLY=FerryTests/PDFReaderTests`,
`ONLY=FerryTests/ViewerPagerTests`; `VaultLiveTests`, `VaultLockTests` and
`FerryUITests/VaultLockFlowTests` for vaults. `-FerryPageNumberStays YES`
keeps the page number on screen; `-FerryPreviewRoll YES` adds a folder of a hundred photos.

## Not done, or not proven

- **A closed document stays in memory for a while**: PDFKit works about 0.7 s on each page it has shown before it lets
  go, in the simulator. That holds for a document from a vault too, after the vault has locked. Nothing of it is written
  to the device.
- **A question for the owner.** Without the app lock the app switcher's picture shows whatever is open, a file of a vault
  too. SPEC §14.3 promises a blank picture only with the app lock. Should a vault's file be covered there always?
- **Devices.** Everything ran on simulators with iOS 27.3. No iPhone or iPad was held in a hand.
- **VoiceOver itself was not run**: labels, values and the adjustable page number are there by the code, and the pager
  answers the swipe of three fingers (`accessibilityScroll`), which only a unit test has tried.
- **Home and End** are wired; the simulator did not deliver them. Command Up and Down, which iPad keyboards have, are tested.
- **A file in a vault or on a server** is read from a working copy, as before. How long a very large one takes was not measured.
- **A rename by a sync** is not followed on its other side: the file begins anew there.
- **Dark Pages turns pictures into negatives.** Telling a picture from the page is not reliable with PDFKit.
- **Forms** are shown and cannot be filled in; what was typed would be lost, since the file is never written.

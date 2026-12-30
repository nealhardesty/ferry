# The PDF reader on iPhone and iPad

Built on 2026-12-30: the reader on branch `ios-pdf`, and reading on, as text and aloud on `ios-pdf-2`. What it does is SPEC §22.10; what surprised is SPEC §27, 2026-12-30.

## Where things are

| What | Where |
|---|---|
| Where a file was left, and bookmarks | `core/crates/ferry-db/src/reading.rs` (schemas 10 and 11), `ferry-ffi/src/reading.rs`; inside a vault only in memory |
| What follows a rename, a move and a deletion | `ferry-db/src/places.rs`, reached only through `Ops::item_moved` and `Ops::item_deleted` |
| The reader itself: layout, page, zoom, margins | `apple/Ferry/Features/Viewers/PDF/PDFReader.swift` |
| The system's view, and what it does not do by itself: size, place in the scroll, keys, taps, links | `PDF/PDFCanvas.swift` |
| Search, contents, page pictures, margins | `PDFSearch`, `PDFFind`, `PDFContents`, `PDFImages` |
| Reading Options, and what holds for every document | `PDFLooks`, `ReadingOptions`; the paper and the pictures on a page `PDFPaper` |
| The foot: the line through the book, the number, the way back | `PDFFoot` |
| Continue Reading | `RecentsView`, `ReadingPictures` |
| A page's words as paragraphs and sentences; new documents of some pages | `PDFWords` (an actor with a copy of its own) |
| Show as Text, Read Aloud, Recognize Text, Scroll by Itself | `PDFTextView`, `PDFSpeech`, `PDFScans`, `PDFSelfScroll` |
| Save or Print Pages, the look at a link, the other pane, notes | `PDFTakePages` |
| The viewer's bar, the page number, the swipe from file to file | `ViewerScreen.swift`, `PDFReaderView.swift`, `ViewerPager.swift` |
| The PDFs the tests read | `apple/Ferry/Core/PreviewPDF.swift`, made at run time; none is in the repository |

**The pager is a commit of its own**, after the reader's. It serves every kind of file. Taken back alone, the app stands
still as soon as a PDF's viewer goes to another file or opens its menu: then the reader has to go with it, or the focus
has to be kept out of its pages in another way.

**Sound in the background is a commit of its own** ("Read Aloud goes on with the screen locked"). Taken back, Read
Aloud stops when Ferry is left, and nothing else changes; the player pauses by itself then either way.

## How to test

`make ios-test ONLY=FerryUITests/PDFFlowTests`, `ONLY=FerryUITests/ViewerPagerFlowTests`, `ONLY=FerryTests/PDFReaderTests`,
`ONLY=FerryTests/ViewerPagerTests`; `readingLeavesNothing` in `VaultLiveTests` for vaults. `-FerryPageNumberStays YES`
keeps the page number on screen; `-FerryPreviewRoll YES` adds a folder of a hundred photos.

## Not done, or not proven

- **Devices.** Everything ran on simulators with iOS 27.3. No iPhone or iPad was held in a hand.
- **VoiceOver itself was not run**: labels, values and the adjustable page number are there by the code, and the pager is
  the system's `UIPageViewController`, whose swipe of three fingers is the system's. Nobody has tried it.
- **Home and End** are wired; the simulator did not deliver them. Command Up and Down, which iPad keyboards have, are tested.
- **A file in a vault or on a server** is read from a working copy, as before. How long a very large one takes was not measured.
- **A rename by a sync** is not followed on its other side: the file begins anew there.
- **On gray and black paper, drawings made of lines** are turned with the page; only pictures keep their colors.
- **No page curl.** `usePageViewController(_:withViewOptions:)` passes on the spacing and the spine, not the kind of
  movement (its header; not tried further).
- **Show as Text** is right for plain text in one or more columns. Tables, formulas and notes at the foot come as their
  lines happen to follow each other.
- **Forms** are shown and cannot be filled in; what was typed would be lost, since the file is never written.

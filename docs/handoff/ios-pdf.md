# The PDF reader on iPhone and iPad

Built on 2026-12-30: the reader on branch `ios-pdf`, and reading on, as text and aloud on `ios-pdf-2`. What it does is SPEC §22.10; what surprised is SPEC §27, 2026-12-30.

## Where things are

| What | Where |
|---|---|
| Where a file was left, and bookmarks | `core/crates/ferry-db/src/reading.rs` (schemas 10 and 11), `ferry-ffi/src/reading.rs`; inside a vault only in memory |
| What follows a rename, a move and a deletion | `ferry-db/src/places.rs`, reached only through `Ops::item_moved` and `Ops::item_deleted` |
| The reader itself: layout, page, zoom, margins | `apple/Ferry/Features/Viewers/PDF/PDFReader.swift` |
| The system's views, one for the scroll or one for each spread, and what they do not do by themselves: size, place in the scroll, keys, taps, links | `PDF/PDFCanvas.swift` |
| Search, contents, page pictures, margins | `PDFSearch`, `PDFFind`, `PDFContents`, `PDFImages` |
| Reading Options, and what holds for every document | `PDFLooks`, `ReadingOptions`; the paper and the pictures on a page `PDFPaper` |
| The foot: the line through the book, the number, the way back | `PDFFoot` |
| Continue Reading | `RecentsView`, `ReadingPictures` |
| A page's words as paragraphs and sentences; new documents of some pages | `PDFWords` (an actor with a copy of its own) |
| Show as Text, Read Aloud, Recognize Text, Scroll by Itself | `PDFTextView`, `PDFSpeech`, `PDFScans`, `PDFSelfScroll` |
| Save or Print Pages, the look at a link, the other pane, notes | `PDFTakePages` |
| The viewer's bar, the page number, the swipe from file to file | `ViewerScreen.swift`, `PDFReaderView.swift`, `ViewerPager.swift` |
| The row in which pages and files stand | `PageRow.swift`, `PagerRest.swift` |
| The PDFs the tests read | `apple/Ferry/Core/PreviewPDF.swift`, made at run time; none is in the repository |

**The pager is a commit of its own**, after the reader's. It serves every kind of file. Taken back alone, the app stands
still as soon as a PDF's viewer goes to another file or opens its menu: then the reader has to go with it, or the focus
has to be kept out of its pages in another way.

**Sound in the background is a commit of its own** ("Read Aloud goes on with the screen locked"). Taken back, Read
Aloud stops when Ferry is left, and nothing else changes; the player pauses by itself then either way.

**Pages are turned by a scroll view of Ferry's own** (`PageRow.swift`), with no page controller of the system's: that one
ended the app within a swipe (SPEC §27, 2026-12-30), and `make ios-lint` refuses it. One row serves both the files a swipe
apart (`PagesController` in `ViewerPager.swift`, a page of SwiftUI's each) and the pages of a PDF (`PDFCanvas`, a `PDFSheet`
for each spread, each with its own copy of the document). It holds the page on screen and one to either side. Pages come and go at rest or as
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

## Ten minutes with a real iPhone

What a simulator cannot show. Any PDF with text will do, a book with chapters is best.

1. **Read Aloud with the screen locked.** Menu, Read Aloud, lock the iPhone. The voice goes on; the lock screen has pause
   and a sentence back and on. With the app lock on, it says only "Ferry" there, without the name of the file.
2. **A call, or Siri, while it reads.** It pauses, and does not begin again by itself in the middle of the call.
3. **Headphones.** Their button pauses. Pulled out or switched off, the voice stops and does not go on aloud.
4. **A film.** Play one, lock, unlock: it stands paused where it was. On an iPad go to the Home Screen: it goes on in the
   small window. Lock the iPad then: does the sound go on, and did it in 0.11.0? A film in a vault pauses, without a window.
5. **A paper scan of your own.** Find in Document, Recognize Text: how long does the first page take, are the words right?
6. **VoiceOver on** (three clicks of the side button): page number up and down with one finger, three fingers turn the page,
   Reading Options says which layout and paper are chosen.
7. **By hand:** hold a link, tap twice on a column, draw the line through the book, turn at the edges, in the thumb's reach.
8. **At night:** paper Automatic, the system dark. Is it calm? Do photos keep their colors?

## Not done, or not proven

- **Two faults of PDFKit's** in 0.12.0 are mended since, in the simulator: a rare crash as a document is given to one more
  view (each view draws its own copy), and a standstill after about 95 documents in a short time (a page with text is no
  longer searched for forms). See SPEC §27, 2026-12-31. If more than 24 scans are being read at once, which takes very
  quick leafing through files, the words of the next ones cannot be selected until the file is opened again.
- **A closed document stays in memory for a while**: PDFKit works about 0.7 s on each page it has shown before it lets
  go, in the simulator. That holds for a document from a vault too, after the vault has locked. Nothing of it is written
  to the device.
- **Picture in picture** (SPEC §22.1) is as in 0.11.0 for files outside vaults, and gone for files in a vault. Not tried on
  a real iPad, whose 0.11.0 may not even have had it: that one did not declare sound in the background.
- **The look at a link** is not tried by a test on the iPad: the test returns early there.
- **A menu's choice that was lost twice on the iPad** is not explained (SPEC §27, 2026-12-31).
- **A question for the owner.** Without the app lock the app switcher's picture shows whatever is open, a file of a vault
  too. SPEC §14.3 promises a blank picture only with the app lock. Should a vault's file be covered there always?
- **Devices.** Everything ran on simulators with iOS 27.3. No iPhone or iPad was held in a hand.
- **VoiceOver itself was not run**: labels, values and the adjustable page number are there by the code, and the pager
  answers the swipe of three fingers (`accessibilityScroll`), which only a unit test has tried.
- **Home and End** are wired; the simulator did not deliver them. Command Up and Down, which iPad keyboards have, are tested.
- **A file in a vault or on a server** is read from a working copy, as before. How long a very large one takes was not measured.
- **A rename by a sync** is not followed on its other side: the file begins anew there.
- **On gray and black paper, drawings made of lines** are turned with the page; only pictures keep their colors.
- **No page curl.** `usePageViewController(_:withViewOptions:)` passes on the spacing and the spine, not the kind of
  movement (its header; not tried further).
- **Show as Text** is right for plain text in one or more columns. Tables, formulas and notes at the foot come as their
  lines happen to follow each other.
- **Forms** are shown and cannot be filled in; what was typed would be lost, since the file is never written.

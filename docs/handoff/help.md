# Help in the Android app

*Written 2027-01-01. SPEC §22.5; the iPhone's is `apple/Ferry/Features/Handbook/`.*

## What exists

- **18 pages** in `android/app/src/main/assets/help/<id>.md`. They are Android's own, with the iPhone's ids where both
  have the page. `phone`, `reading` and `iphone` are Android's alone. The iPhone's `shortcuts`, `icloud` and `sharing`
  have no page here: `iphone.md` says so in a line each.
- **The code** is in `ui/help/`: `HelpText.kt` reads the Markdown, `HelpBook.kt` has the list of pages and the search,
  `HelpScreens.kt` the two screens, `HelpLinks.kt` the routes and `HelpLink`, which any screen can use. The text is
  Compose's own and no web view, so it follows the phone's text size and colors, and TalkBack finds the headings.
- **Ways in:** Settings › Help, and a quiet link on Add Location, the connection forms, Set Up Google Drive, When,
  While Ferry Is Closed, App Lock and Vaults, New Vault, Vault Settings, Git and GitHub, Conflicts, Review Changes, and
  Syncs while it is empty.

## Writing a page

- `# Title`, one sentence in italics, then the page. Headings, paragraphs, `-` and `1.` lists, tables, and
  `> **Note:**` or `> **Caution:**`. Nothing else is read.
- **Bold is the name of something on the screen, and nothing else.** `HelpPagesTest` looks each one up in
  `res/values/strings*.xml`. Italics are for stress.
- A link is `[words](help:vaults)`, `[words](help:vaults#locking)` or `[words](ferry:new-sync)`. The screens that can
  be opened are in `HelpLinks.screens`. The same test follows every link, and every heading a screen asks for.
- `COMING` in that test has names that Help uses before the app has them. Take a name out when it is there.

## Running it

- `make android-test`, `make words-check` (reads these pages too).
- `make android-walk-help DEVICE=<serial>`: a fresh install, every page, search, links, dark, largest text, tablet.
- `make android-help-changes`: which iPhone pages changed since Android's were written. After reading one and putting
  Android's right: `make android-help-changes READ=<page>`. It never fails a build.

## What surprised us

- A dump of the screen (`uiautomator`) has a paragraph but not the links in it, so the walk presses a link by its place.
- Widening the window put Settings on top of a page opened from it. `Shell.openSettings` now leaves an open page alone.

## Unfinished

- Not tried: TalkBack itself, Help beside two panes, a foldable really unfolding, a real phone.

- Passages about the PDF reader's second part and the screen of one conflict were written from SPEC §22.10 and the
  iPhone's words, before those were in the app. Read `reading.md` and `conflicts.md` against the app once they are.
- A feature that comes to Android has to go out of `iphone.md`, "Not available yet".

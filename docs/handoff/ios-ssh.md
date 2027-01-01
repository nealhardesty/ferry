# Handoff: a computer over SSH on iPhone and iPad

Begun 2027-01-01 on branch `ssh-ios`. What the screens do: SPEC §16.2. The design and the core: [ssh.md](ssh.md).

## Where things are

| What | Where (`apple/Ferry/`) |
|---|---|
| The core's calls, for the screens; the error codes | `Core/TerminalCore.swift`, `LiveCore+Terminal.swift` |
| The stand-in: two computers and a shell that is none | `Core/PreviewTerminal.swift`, scenario `ssh` in `PreviewSetup.swift` |
| An address taken apart; a fingerprint from a key line; the line that adds a key | `Features/Connections/SSHAddress.swift` |
| The form, and the sheet with the fingerprint | `SSHForm.swift`, `SSHFormSections.swift`, beside it |
| The view that draws, over SwiftTerm | `Features/Terminal/TerminalSurface.swift` |
| One terminal: session, pasting, links, clipboard, endings | `TerminalModel.swift` |
| The terminals of a window, and the time iOS gives after Ferry is left | `TerminalKeeper.swift` |
| The screen and its menu; the row of keys | `TerminalScreen.swift`, `TerminalKeyRow.swift` |

## To run it

- `make ios-run`, with the launch arguments `-FerryPreviewCore YES -FerryPreviewScenario ssh -FerryWelcome skip` for the
  stand-in. Its shell knows `help echo ls size title link copy brackets flood quiet drop exit`.
- `make ios-test ONLY=FerryTests/SSHAddressTests,FerryTests/SSHFormTests,FerryTests/TerminalTests`, and
  `ONLY=FerryUITests/TerminalFlowTests`.

## Rules that are easy to break

- **The next output is asked for when the last is in the buffer** (`TerminalModel.run`). Feeding from a queue instead makes a flood
  grow in memory until iOS ends the app.
- **The surface belongs to the model**, not to the SwiftUI view: going back and returning keeps the screen.
- **A changed fingerprint is never a sign-in.** Both come as `needsSignIn`; `SshCode.isHostKey` tells them apart, and whatever shows
  the words or offers the step has to ask it.
- **A terminal is not part of what a window remembers**: `BrowsePane` records folders only.
- SwiftTerm prints typed text when an environment variable asks it to. `TerminalSurface.init` switches that off.

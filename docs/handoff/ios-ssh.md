# Handoff: a computer over SSH on iPhone and iPad

Begun 2027-01-01 on branch `ssh-ios`. What the screens do: SPEC §16.2. The design and the core: [ssh.md](ssh.md).

## Where things are

| What | Where (`apple/Ferry/`) |
|---|---|
| The core's calls, for the screens; the error codes | `Core/TerminalCore.swift`, `LiveCore+Terminal.swift` |
| Files in another way than before: the button and what it does | `Shared/Setup/OtherWay.swift` |
| The stand-in: four computers (one over tmux, one whose files come in another way now) and a shell that is none | `Core/PreviewTerminal.swift`, scenario `ssh` in `PreviewSetup.swift` |
| An address taken apart; a fingerprint from a key line; the line that adds a key | `Features/Connections/SSHAddress.swift` |
| The form, and the sheet with the fingerprint | `SSHForm.swift`, `SSHFormSections.swift`, beside it |
| The view that draws, over SwiftTerm | `Features/Terminal/TerminalSurface.swift` |
| One terminal: session, pasting, links, clipboard, endings | `TerminalModel.swift` |
| The terminals of a window, and the time iOS gives after Ferry is left | `TerminalKeeper.swift` |
| The title that says what carries it; the sessions of tmux | `TerminalSessions.swift` |
| The screen and its menu; the row of keys | `TerminalScreen.swift`, `TerminalKeyRow.swift` |

## To run it

- `make ios-run`, with the launch arguments `-FerryPreviewCore YES -FerryPreviewScenario ssh -FerryWelcome skip` for the
  stand-in. Its shell knows `help echo ls size title link copy brackets flood quiet drop away detach exit`. The
  computer "Studio" has tmux.
- `make ios-test ONLY=FerryTests/SSHAddressTests,FerryTests/SSHFormTests,FerryTests/TerminalTests`, and
  `ONLY=FerryUITests/TerminalFlowTests`.
- Against OpenSSH and `mosh-server` in the containers (`make stores-up`): `ONLY=FerryTests/SSHLiveTests`, and
  `FerryUITests/StoresFlowTests/testAComputerOverSSHIsAddedBrowsedAndItsTerminalUsed`. They skip, saying so, without them.
  Port 11028 (Dropbear, no files) has `testAComputerWithoutFilesIsAddedForItsTerminal`.

## Rules that are easy to break

- **The next output is asked for when the last is in the buffer** (`TerminalModel.run`). Feeding from a queue instead makes a flood
  grow in memory until iOS ends the app.
- **The surface belongs to the model**, not to the SwiftUI view: going back and returning keeps the screen.
- **A changed fingerprint is never a sign-in.** Both come as `needsSignIn`; `SshCode.isHostKey` tells them apart, and whatever shows
  the words or offers the step has to ask it.
- **A terminal is not part of what a window remembers**: `BrowsePane` records folders only.
- SwiftTerm prints typed text when an environment variable asks it to. `TerminalSurface.init` switches that off.
- **Over SSH a wish for the clipboard is in the text** and comes through SwiftTerm's `clipboardCopy`; over mosh it comes from
  `nextClipboard()`. Both end in `asksForClipboard`, and nothing else writes the clipboard.

## What surprised

- SwiftUI breaks a long fingerprint with a hyphen, which reads as one letter more. `HostKeyShown.breakable` allows a break after any letter.
- An example address in a `Text` with a literal becomes a mail link (Markdown). Interpolated, it stays text.
- A folder under a terminal says `hidesBar = false` after the terminal has said `true`. So the bar asks the way (`BrowsePane.isWithoutBar`).
- The terminal kept the keyboard after the other pane was chosen, and typing went to a screen out of sight. It gives it up now.
- `CSI ?1049l` and `CSI r` move the cursor; Connect Again therefore puts it below the last line itself (over tmux the core puts the terminal back into its first state). mosh clears the screen when it begins, so
  what stood there is moved up into the history first.
- A terminal throws away what is typed right behind a Control-C. Tests have to wait.
- The name given to `ErrorState` covered the names of the buttons in it. It is a container now (`children: .contain`).
- XCUITest is given the first 512 letters of an accessibility value, no more.

## Open

- **Not tried on a device:** a hardware keyboard (in the simulator Control, Option, Tab and the arrows arrive; Escape sent by XCUITest does not reach any
  view, so it is unproven), VoiceOver by ear, the time iOS gives after Ferry is left, and mosh through a real sleep or change of network.
- For a computer without files the core's summary says "this build cannot use it", which is not so. The form leaves the sentence out.
- A computer found by Bonjour is taken to listen on port 22.
- `scripts/ios/release-check.sh` should also ask for `Acknowledgements-SwiftTerm.txt` in the bundle, and SPEC §19.2 should name the Bonjour types
  `_ssh._tcp` and `_sftp-ssh._tcp`. Both are outside what this branch may change.

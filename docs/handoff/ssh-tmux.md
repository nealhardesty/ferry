# Handoff: terminal sessions that last (mosh, tmux, a plain shell)

Begun 2027-01-01 in the branch `ssh-tmux`. What it does is in SPEC §8.12 and §16.2, how it is built in ARCHITECTURE §7.10, what was learned
by running tmux in SPEC §27. This is the API for both apps, how to test, and what is open.

## The API

```
SshSettings.terminal: SshTerminal { Automatic, Mosh, Tmux, Plain }        // in place of `mosh: bool`; a saved `true` is Mosh, `false` Tmux
Core::open_terminal(connection_id, folder?, start: TerminalStart, size) -> TerminalSession
TerminalStart { GoOn, InFolder, New, Session { key } }
Core::terminal_support(connection_id) -> TerminalSupport { shell, mosh, tmux }

TerminalSession:
  state() / next_state(known) -> Connecting | Open | Waiting { since_ms } | Reconnecting { since_ms, trying } | Ended { exit_status?, error? }
  details() / next_details(known) -> TerminalDetails {
      way: TerminalWay { Ssh, Mosh, Tmux }?,      // None until it is known
      not_used: [code],                           // why the ways before it do not carry it: said once, quietly
      session: TerminalTmux { key, name, open_elsewhere, fits, can_fit }?,
      notice: code?,                              // to be said once; then notice_was_read()
      left_running: bool }                        // with Ended: the session goes on
  tmux_sessions() -> [TerminalTmuxSession { key, name, windows, used_ms, made_by_ferry, open_elsewhere, shown_here }]
  switch_to(key), new_session(), end_session(key), fit(bool)
  scroll(lines)        // back when more than nothing; tmux only, and not while a program asks for the mouse
  app_left()           // when the app goes to the back
  network_changed()    // when it comes to the front, and for Connect Now
  end()                // over tmux the session goes on
```

`over_mosh()` and `not_over_mosh()` are gone.

What an app does with it:

- **Open Terminal** is `GoOn`, **Open Terminal Here** `InFolder`, **New Terminal** `New`, **Connect Again** `Session` with the key it had; after
  a session that has ended it is `New`.
- `Reconnecting` is not the end. The keyboard stays; what is typed is kept and sent, or dropped with `terminal.typed-lost`. `trying: false`
  means that nothing more happens by itself: offer Connect Now, `network_changed()`.
- The core puts the terminal back into its first state before tmux draws again. An app has nothing to clear.
- `not_used` and `notice` are codes with words from `error_words`.
- Read `details()` when the state becomes `Open` and again when it is `Ended`: both are set before the state is.
- tmux draws on the second screen, which has no lines above it. A view that turns a finger into arrow keys there must stop doing so
  (`CSI ?1007l` for SwiftTerm), and call `scroll`.

## Decisions

- **The session last used, and not the last one of this device.** A person who leaves the laptop and takes the phone wants what was on the
  laptop. tmux's own clock says it, for all devices.
- **Sessions that are open elsewhere are never chosen,** only gone to by hand or gone back to.
- **mosh comes first and has a plain shell in it.** mosh with tmux inside would also bring scrolling back and a session that survives the app
  being ended by the system. It was not asked for; it is the next thing to build here.
- **No option is set for scrolling.** `mouse on` would have been the easy way, and it takes marking text with a finger away from the person's
  other terminals. Copy mode over a second channel needs nothing.
- **`session.rs` belongs to the files over SSH** (branch `ssh-shell-files`). Changed there: `Link` has `is_heard`, a question whether the
  computer still answers, and a link that did not answer is not used again. What counts as a sign of life is in `heard.rs`, a
  wrapper around the socket: bytes that come in, and a write that had to wait and got room. Without the second, an upload of large
  pieces over a slow line looks silent between two answers.

## Tests

`make stores-up`, then `make test-tmux`: ten versions of tmux, 2.3 to 3.6, a relay that cuts the line or lets it go silent, two devices on one
computer, odd names of folders and sessions, five login shells and start-up files, no tmux, no UTF-8 locale, a server of another version.
`make test-stores` runs them too. Screens: `ONLY=FerryTests/TerminalTests`, `ONLY=FerryUITests/TerminalFlowTests`.
Containers: 11041 (an account for each tmux), 11042 (tmux where Homebrew puts it), 11043 (no UTF-8 locale).

## Not proven, and limits

- **No real phone was used.** What iOS does to a terminal behind a locked screen was imitated by cutting and freezing the line. Scrolling
  was tried with one finger on a simulator. VoiceOver's labels are checked by tests; nobody has listened to them.
- While megabytes wait to be sent on a slow line, opening a terminal over tmux may take longer than its ten seconds. It is then a plain
  shell, and the quiet line says why.
- Over mosh there is no scrolling back, and the session ends when the system ends Ferry. mosh with tmux inside would change both.
- A connection of 0.13.0 with its switch for mosh off reads as Automatic. The switch was off for everybody who never touched it, and
  what was saved does not tell that from "switched off".
- From reading, not seen: if one step of scrolling gets no answer within 5 seconds, Ferry does not know that tmux looks back, and what
  is typed next could go to tmux's own scrolling keys. Left, because the simple mend may slow typing where scrolling cannot begin.
- A strip that says "Synced" still says so while a run waits; only a run that failed is told apart ("Its last sync did not finish").
- Seen once each while the Mac was overloaded (load above 100): three tests of `ferry-ffi` that count on time or on a free port. Two
  now wait longer. `locking_a_vault_the_app_or_the_core_takes_the_addresses_away` was left as it is: alone it passed 20 times of 20,
  and the likely cause, not proven, is another test that was given the port just set free.

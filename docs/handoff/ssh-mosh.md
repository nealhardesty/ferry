# Handoff: mosh, studied and written by us

Begun 2027-01-01. The crate is `core/crates/ferry-mosh`. The design it belongs to is `docs/handoff/ssh.md`.

## Where everything here comes from

Nobody who worked on this read the source of mosh, of a fork, or of a client made from it, nor its message definitions or tests. Used were:

- **[P]** the published paper: Winstein and Balakrishnan, "Mosh: An Interactive Remote Shell for Mobile Clients" (2012);
- **[M]** the manual pages `mosh(1)`, `mosh-server(1)`, `mosh-client(1)` of 1.4.0;
- **[R]** RFC 7253 (OCB), RFC 1950 and 1951 (zlib), RFC 6298 (round-trip time), and the public description of the protocol buffers encoding;
- **[E]** experiments of 2027-01-01 with the unchanged programs, 1.4.0 from Homebrew on macOS and from Alpine 3.22: `mosh-server` and
  `mosh-client` with a relay of our own between them, whose key we had; and then a small client of our own against `mosh-server`, one field
  changed at a time. The programs were run, never taken apart.

**The names of fields are ours.** Where a number stands below, an experiment showed it.

## What was learned

### The datagram

| Fact | How |
|---|---|
| The key is 22 characters of base64, 16 bytes, for AES-128 in OCB mode | [M] [P] |
| A datagram is 8 bytes in the clear, then the encrypted part with a tag of 16 bytes. The 8 bytes are a number, highest byte first, that grows by one with every datagram. Its top bit is set from the server and clear from the client | [E] first bytes of a recorded session |
| The nonce is 12 bytes: four zeros, then those 8 bytes. Nothing is authenticated beside it | [E] of three ways to make a nonce, this one opens every datagram; with the 8 bytes as associated data none opens |
| Opened, it begins with four numbers, highest byte first: 2 bytes time of sending in milliseconds (it runs over at 65,536); 2 bytes the time last received from the other side, `ffff` for none; 8 bytes the number of the message; 2 bytes the number of the part, its top bit set on the last part | [E] the clock of the recorder; a message of 29 parts; [P] for time and reply |
| The reply is the other side's time plus how long it was held, and each time is answered once | [E] 6575 answered as 6678 after 103 ms; `ffff` in all repeats after it; [P] |
| The server's datagrams have at most 1,252 bytes, and so have the client's | [E] a screen of random colors; 4,000 pasted characters |
| The parts put together are one zlib stream | [E] they begin `78 9c`; [R] |
| The server takes a datagram with an old or a repeated number if it opens. A repeated one changes nothing. It answers to the address of the newest number only | [E] number 0 again with new text, a replay from another port; [P] |

### The message

Protocol buffers encoding. Fields: **1** always 2, and the server ignores a message with 1 or 3 there; **2** the state the change starts from;
**3** the state it leads to; **4** the newest state had from the other side; **5** the oldest state the sender may still start from, so older ones
can be forgotten; **6** the change; **7** random bytes of random length, which may be left out.

- State 0 is known to both sides: nothing typed, and an empty screen of 80 by 24. [E] the answer to a size of 80 by 24 is an empty change, and to 100 by 30 a whole screen.
- A change from a state the server does not have is not applied and not answered. [E] 9 to 10 out of nothing; and 1 to 4 after saying "oldest is 2".
- A change to a state older than the newest is ignored. [E] 2 to 5 after 10.
- **From the client:** the state is everything typed since the start. A change from an older state must carry all since then: the server
  takes off what it already has, by count. [E] 2 to 4 with other text in place of state 3's ran nothing. Numbers may be skipped.
- **From the server: the start of a change may be any state not older than field 5,** also one we never confirmed, and the same target can come
  from two different starts. [E] with answers 600 ms late, `9 to 10` and then `8 to 11`; a lost state 2 came as `1 to 2` and then as `0 to 2`.
- No answer: the same is sent again, every 250 ms before the server knows the round trip and every 20 ms or so on a fast line.
- Nothing to say for 3 s: the server sends an empty change to a new state number. The client answers about 100 ms later. [P] says both. [E]
- **The end** is state 2^64-1. From the client: an empty change to it, and the server answers by confirming 2^64-1. From the server, when the program has
  ended: the last change leads to it; it was sent 16 times in 2 s without an answer, and then the server was gone. [E]

### The change, from the client

Field 1, repeated, in order: `{2: {4: typed bytes}}` or `{3: {5: columns, 6: rows}}`. [E] `echo hi`, a resized window.

### The change, from the server

Field 1, repeated, in order: `{3: {5: columns, 6: rows}}`, `{7: {8: n}}`, `{2: {4: bytes for a terminal}}`. [E]

- `7.8` is the "echo ack" of [P]: the client's state n was given to the program at least 50 ms ago. [E] it is always the number of a state of ours and comes 50 ms after the text.
- 24 sessions of random output gave only these: text, BEL, BS, LF, CR, `CSI r;c H`, `CSI H`, `CSI a;b r`, `CSI r`, `CSI 2 J`, `CSI K`, `CSI n X`, `CSI … m`
  (0, 1, 3, 4, 5, 7, 8, colors by 30 to 47, `38;5`, `48;5`, `38;2`, `48;2`), the modes `?5 ?9 ?25 ?1000 ?1001 ?1002 ?1003 ?1004 ?1005 ?1006 ?1015 ?2004`,
  and `OSC 0`, `1`, `2`, `52;c`. Faint and crossed-out text, links, the cursor's shape and the other screen do not arrive.
- The bytes count on everything the earlier state left: where the cursor is, **and the color in force** (`r` in red, then later a bare `x` that is red). After a new size the
  whole screen is sent, and modes that are on are said again.
- Scrolling is LF at the bottom, of the screen or of a region (`CSI 1;10 r`, LF, `CSI r`).
- A full row leaves the cursor in the last column and the next character wraps. The server counts that place as one further right, so its BS from there means "stay in the last
  column", though its own terminal moves to the one before. [E] `abcdef` up to the edge came as `abcdef BS` while the cursor stood in the last column.
- Three bells between two states come as one.
- Widths of characters are those of the server's C library, one code point at a time: U+1FAE8 has width 1 on Alpine 3.22 and 2 in today's tables. On Debian 12 and
  macOS 27 the server leaves out a character its table does not know.

### Arrow keys

The server changes `ESC O A` to `ESC [ A` (A to D) when the program has not asked for application cursor keys, and never the other way. It does not tell the client what the program asked for.
So the app's terminal must always be in application cursor mode (`CSI ?1h`), as `mosh-client` sets it. [E] ten cases, asked from inside the session.

### Where tmux and mosh-server disagree

Inside `tmux`, a blank in color in the last column, and a wide character of which a program overwrites one half, come out differently in `tmux capture-pane`
and in what the server sends. [E] The unchanged `mosh-client`, run over the same programs, showed the same as ours in both cases. So the tests avoid
both, and it is no fault to look for here.

## How the client is built

`seal` the cipher and replays · `wire` parts and messages · `screen` the model · `paint` from one screen to another, as bytes · `widths` ·
`predict` typed text shown early · `session` all of it without network or clock · `client` the socket, the clock and the API.

- **Why a model of a screen is needed.** A change can only be applied to the screen it starts from, and that may be any the server did not give up
  (above). Once a newer one is shown, the app's terminal is no longer in that state, and bytes cannot be taken back. So the core keeps up to 64 screens,
  rows shared between them, and writes for the app only what leads from the screen last shown to the newest. A change whose start is missing is not applied and
  not confirmed; the server then starts from one that was confirmed. When there are too many, one is dropped that was never confirmed, because the
  server may always count on the others.
- **The model is ours,** a small one over the parser `vte`: `vt100` does not know blinking or hidden text, and would show text a program hides.
  It is checked against `vt100` as a second opinion, with up to 40,000 random cases. Where the two differed and it mattered, the terminal inside `mosh-server` was asked.
- **An app that reads slowly** costs nothing: output is made when it is asked for, in one step to the newest screen.
- **Characters whose width is in doubt.** Towards the app, text is placed outright and the cursor again after every such character. Towards the server,
  `WIDTH_PROBE` runs before the shell, asks the terminal inside `mosh-server` where its cursor goes after one character of each version of Unicode, and leaves the
  answer in the session's clipboard text, from where the client takes it. [E] works on Alpine 3.22, Debian 12 and macOS 27. Of 72,750 characters asked of Alpine, 1,169 differ
  from today's table and 191 after the probe, of the emoji two (U+1F93B, U+1F946). The rest are rare marks and unassigned numbers. Without the probe, such a
  character shifts what follows it in its row until that row is drawn again.
- **The clipboard** (`OSC 52`) never travels in the bytes. It comes apart, as `Output::Clipboard`, and the app decides.
- **Typed text shown early** follows the paper, with stricter rules, in `predict.rs`. It leaves out arrow keys, typing in the middle of a line, wide characters and the last column.

## What `ferry-ffi` has to do

- Start it as `mosh-server new -c 256 -- sh -c <command>`, where the command is `WIDTH_PROBE` followed by `cd <folder>; exec "$SHELL" -l`, with a UTF-8 locale
  (`-l LANG=…` is the fallback), and read `MOSH CONNECT <port> <key>`. Without `-c 256` programs are told of 8 colors. Then `Client::start` within 60 seconds.
- The address is the one the SSH connection reached. On a network with IPv6 only it may be another than before: `Client::move_to`.
- `State::Connecting` for some seconds means that UDP does not get through: close, and use SSH.
- Call `network_changed` when the app comes to the front and when the network changes.
- Wait for `Client::probed` before the first `send`, with a limit: the probe reads the terminal, and would take typed text for the terminal's answers.
- `send` refuses more than 256 KB waiting.
- `close` ends the shell. A client that is only dropped does the same; an app that is killed leaves `mosh-server` running there, waiting, as with mosh itself
  (`MOSH_SERVER_NETWORK_TMOUT` in its environment limits that [M]; a week would be sensible).

## Running the tests

`cargo test --manifest-path core/Cargo.toml -p ferry-mosh` needs nothing. Against the real server, with Docker, half a minute, and five and a half with the silence:
`cargo test --manifest-path core/Cargo.toml -p ferry-mosh --test real_server -- --ignored`. They build the image `ferry-mosh-test`, and each removes its container.
`make test-mosh` runs them, and so does the nightly.

## Not done

- Not tried on a phone, nor over a real mobile network; a sleep of the device is only simulated (a clock that jumps, and a dead line).
- A session cannot go on after the system ended the app. With the key alone it must never be tried: numbers would be used twice under one key.
- Only `mosh-server` 1.4.0 was tried, and only over IPv4.
- The largest terminal is 500 by 500.
- Typed text shown early, one gap the paper's way has too: a program that stops showing keys in the middle of a row, without moving the cursor and without a
  control key before it, has the next keys shown for about a round trip, until the server disproves them. `Predict::Never` closes it.

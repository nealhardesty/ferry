//! A mosh client of Ferry's own: a terminal on another computer that lives
//! through sleep and changes of network.
//!
//! Written from the published paper, the manual pages and what unchanged
//! programs send and accept. Nobody who worked on it read mosh's source or
//! that of a client made from it; `docs/handoff/ssh-mosh.md` has every fact
//! with the experiment that showed it. Keep it that way.
//!
//! The crate knows nothing of SSH or of files. Somebody starts `mosh-server`
//! on the computer, by SSH for instance, and hands over the port and the key
//! it prints:
//!
//! ```no_run
//! # async fn f(server: std::net::SocketAddr, text: &str) -> Result<(), Box<dyn std::error::Error>> {
//! use ferry_mosh::{Client, Key, Options, Output, Predict, Size, SystemSockets};
//! let size = Size { columns: 80, rows: 24 };
//! let options = Options { server, key: Key::parse(text)?, size, predict: Predict::Slow };
//! let client = Client::start(options, SystemSockets)?;
//! client.send(b"ls\r")?;
//! while let Some(output) = client.next_output().await {
//!     match output {
//!         Output::Bytes(bytes) => { /* to the terminal */ }
//!         Output::Clipboard(text) => { /* ask the person, or ignore it */ }
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! # What an app must know
//!
//! - **The bytes own the terminal.** They begin by putting it in application
//!   cursor mode (`CSI ?1h`), and it must stay there: arrow keys have to arrive
//!   as `ESC O A`. The server turns them into `ESC [ A` for a program that
//!   wants that, and never the other way.
//! - **There is no scrollback.** The server sends screens, not a history; what
//!   scrolled away between two of them is never sent. `tmux` or a pager on the
//!   computer keeps one.
//! - **What does not arrive,** because the server leaves it out: faint and
//!   crossed-out text, links, the shape of the cursor, kinds of underline, and
//!   that a program asked for the other screen. Everything else does: colors,
//!   titles, the bell, bracketed paste, the mouse.
//! - **The clipboard is never touched by the bytes.** A program's wish comes as
//!   [`Output::Clipboard`], and the app may refuse it.
//! - **After a new size,** call [`Client::resize`]; the next output draws the
//!   whole screen. For a terminal made anew, call [`Client::redraw`].
//! - **When the app comes back to the front or the network changes,** call
//!   [`Client::network_changed`]. Without it the client notices too, after some
//!   seconds.
//! - **Start the client soon:** `mosh-server` gives up after 60 seconds without one.
//!
//! # Widths of characters
//!
//! The server counts columns with its computer's table, the app's terminal
//! with its own, and they differ about newer emoji. Towards the app nothing is
//! left to chance: each piece of text is placed outright, and after a character
//! in doubt the cursor is placed again. For the server's side there is
//! [`WIDTH_PROBE`], to be put in front of the shell's command: the server then
//! says what its table knows. Without the probe, a character it counts as
//! narrow and the client as wide shifts what follows it in its row, until that
//! row is drawn again; other rows stay right.
//!
//! # What is kept secret
//!
//! The key, what is typed and what is shown are in no error and no debug
//! output, and the crate logs nothing. Key and typed text are wiped from
//! memory when they are no longer needed.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod client;
mod paint;
mod predict;
mod screen;
mod seal;
mod session;
mod widths;
mod wire;

pub use client::{Client, MakingSocket, Options, Output, Sockets, State, SystemSockets};
pub use predict::Predict;
pub use screen::Size;
pub use seal::{BadKey, Key};
pub use session::{Ended, TooMuch};
pub use widths::WIDTH_PROBE;

#[cfg(test)]
mod screen_tests;
#[cfg(test)]
mod session_tests;

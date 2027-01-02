//! One terminal: what the app holds, and the seam to what carries it.
//!
//! [`TerminalSession`] knows nothing of SSH or of mosh. It is a queue of
//! output with a limit, a queue of input, a size and a state. Whatever
//! carries the terminal has the other ends of those, a [`Line`], and is one
//! `async` function over it: plain SSH is one, mosh is to be another.
//!
//! **Output has a limit.** An app that does not read fills the queue; the
//! carrier then stops taking from the connection, and the computer waits.
//! Memory does not grow.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, PoisonError, Weak};

use serde::Serialize;
use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::error::{ErrorKind, FerryError};

/// The size of a terminal, in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalSize {
    /// Characters in a line.
    pub columns: u32,
    /// Lines.
    pub rows: u32,
}

impl TerminalSize {
    /// A size a server takes: at least one by one, and no more than a
    /// thousand, whatever a view being laid out says.
    pub(crate) fn sane(self) -> Self {
        Self {
            columns: self.columns.clamp(1, 1_000),
            rows: self.rows.clamp(1, 1_000),
        }
    }
}

/// What a terminal on a computer can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalSupport {
    /// Whether the computer gives this account a shell. One that allows
    /// files only does not.
    pub shell: bool,
    /// Whether the computer has `mosh-server`, whatever
    /// [`SshSettings::mosh`](crate::SshSettings) is, so that an app can offer
    /// mosh while the switch is off. Whether UDP gets through shows only
    /// when a session is opened.
    pub mosh: bool,
}

/// Where a terminal is.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalState {
    /// Reaching the computer and signing in.
    Connecting,
    /// Open.
    Open,
    /// No word from the computer lately, and the session goes on (mosh
    /// only). Plain SSH ends instead.
    Waiting {
        /// When the computer was last heard, in Unix milliseconds.
        since_ms: i64,
    },
    /// Over.
    Ended {
        /// What the shell ended with, when the computer said.
        exit_status: Option<u32>,
        /// Why it ended, when it did not end by itself. Never anything that
        /// was typed or shown.
        error: Option<FerryError>,
    },
}

impl TerminalState {
    fn is_ended(&self) -> bool {
        matches!(self, Self::Ended { .. })
    }
}

/// How many pieces of output wait for the app, each at most
/// [`PIECE`] bytes.
const OUTPUT_PIECES: usize = 16;

/// How many texts for the clipboard wait for the app.
const CLIPBOARDS: usize = 4;

/// The most bytes in one piece of output.
pub(crate) const PIECE: usize = 32 * 1024;

/// How many calls of [`TerminalSession::send`] wait for the computer.
const INPUT_PIECES: usize = 64;

/// The most bytes [`TerminalSession::next_output`] returns at once.
const ANSWER: usize = 4 * PIECE;

struct Pane {
    state: watch::Sender<TerminalState>,
    size: watch::Sender<TerminalSize>,
    over_mosh: AtomicBool,
    /// Why mosh was wanted and does not carry it.
    not_over_mosh: OnceLock<&'static str>,
    /// Told when the network may be another.
    moved: Arc<Notify>,
    /// Cancelled when the app ends the session or lets go of it.
    done: CancellationToken,
}

/// A terminal on a computer ([`Core::open_terminal`](crate::Core::open_terminal)).
///
/// Read it in a loop with [`next_output`](Self::next_output) until that
/// answers nothing, and draw what comes: it is what a terminal is sent,
/// escape sequences and all, and a piece may end in the middle of a
/// character. Letting go of the object ends the session, as
/// [`end`](Self::end) does.
#[derive(uniffi::Object)]
pub struct TerminalSession {
    pane: Arc<Pane>,
    output: Mutex<mpsc::Receiver<Vec<u8>>>,
    clipboard: Mutex<mpsc::Receiver<String>>,
    input: mpsc::Sender<Vec<u8>>,
}

impl fmt::Debug for TerminalSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalSession")
            .field("state", &*self.pane.state.borrow())
            .finish_non_exhaustive()
    }
}

/// The carrier's ends of a [`TerminalSession`].
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
pub(crate) struct Line {
    pane: Arc<Pane>,
    /// What the computer sent, in pieces of at most [`PIECE`] bytes.
    /// Waiting for room here is what makes the computer wait.
    pub(crate) output: mpsc::Sender<Vec<u8>>,
    /// What a program there wants on the clipboard.
    pub(crate) clipboard: mpsc::Sender<String>,
    /// What the person typed.
    pub(crate) input: mpsc::Receiver<Vec<u8>>,
    /// The size now, and each change of it.
    pub(crate) size: watch::Receiver<TerminalSize>,
}

#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
impl Line {
    /// Cancelled when the app is done with the session.
    pub(crate) fn done(&self) -> CancellationToken {
        self.pane.done.clone()
    }

    /// Says where the session is. Nothing follows `Ended`.
    pub(crate) fn say(&self, state: TerminalState) {
        say(&self.pane, state);
    }

    /// Says what carries the session.
    pub(crate) fn carried_by_mosh(&self, mosh: bool) {
        self.pane.over_mosh.store(mosh, Ordering::SeqCst);
    }

    /// Says why mosh does not carry the session, though it was to.
    pub(crate) fn not_over_mosh(&self, code: &'static str) {
        let _ = self.pane.not_over_mosh.set(code);
    }

    /// Told each time the network may be another.
    pub(crate) fn moved(&self) -> Arc<Notify> {
        Arc::clone(&self.pane.moved)
    }

    /// Something that says where the session is, while the line is in use.
    pub(crate) fn stater(&self) -> Stater {
        Stater {
            pane: Arc::clone(&self.pane),
        }
    }

    /// Something that can say the end after the line itself was taken
    /// apart.
    pub(crate) fn ending(&self) -> Ending {
        Ending {
            pane: Arc::clone(&self.pane),
        }
    }
}

fn say(pane: &Pane, state: TerminalState) {
    pane.state.send_if_modified(|now| {
        if now.is_ended() || *now == state {
            return false;
        }
        *now = state;
        true
    });
}

/// Says where a session is, apart from its [`Line`].
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
pub(crate) struct Stater {
    pane: Arc<Pane>,
}

#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
impl Stater {
    pub(crate) fn say(&self, state: TerminalState) {
        say(&self.pane, state);
    }
}

/// The sessions that are open, for what concerns them all.
#[derive(Debug, Default)]
pub(crate) struct Terminals(std::sync::Mutex<Vec<Weak<TerminalSession>>>);

impl Terminals {
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    pub(crate) fn keep(&self, session: &Arc<TerminalSession>) {
        let mut sessions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.retain(|session| session.strong_count() > 0);
        sessions.push(Arc::downgrade(session));
    }

    /// The device reported another network.
    pub(crate) fn network_changed(&self) {
        let sessions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for session in sessions.iter().filter_map(Weak::upgrade) {
            session.network_changed();
        }
    }
}

/// Ends a session, whatever becomes of its carrier: one that stops without
/// saying why (a panic, the core stopping) still leaves the app an `Ended`.
pub(crate) struct Ending {
    pane: Arc<Pane>,
}

impl Ending {
    /// The session is over.
    pub(crate) fn say(&self, exit_status: Option<u32>, error: Option<FerryError>) {
        say(&self.pane, TerminalState::Ended { exit_status, error });
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        self.say(None, None);
    }
}

/// A new session and the carrier's side of it. `parent` is the core: when
/// it stops, the session does.
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
pub(crate) fn pair(size: TerminalSize, parent: &CancellationToken) -> (Arc<TerminalSession>, Line) {
    let (output, shown) = mpsc::channel(OUTPUT_PIECES);
    let (typed, input) = mpsc::channel(INPUT_PIECES);
    let (clipboard, clipboards) = mpsc::channel(CLIPBOARDS);
    let (size, sizes) = watch::channel(size.sane());
    let pane = Arc::new(Pane {
        state: watch::Sender::new(TerminalState::Connecting),
        size,
        over_mosh: AtomicBool::new(false),
        not_over_mosh: OnceLock::new(),
        moved: Arc::default(),
        done: parent.child_token(),
    });
    let session = Arc::new(TerminalSession {
        pane: Arc::clone(&pane),
        output: Mutex::new(shown),
        clipboard: Mutex::new(clipboards),
        input: typed,
    });
    let line = Line {
        pane,
        output,
        clipboard,
        input,
        size: sizes,
    };
    (session, line)
}

// The waits below are on queues in memory and need no runtime, so they are
// not handed to one: a wait the app gives up loses nothing that way.
#[uniffi::export]
impl TerminalSession {
    /// Waits for what the computer sends next. `None` when the session has
    /// ended and everything was read; [`state`](Self::state) then says how
    /// it ended.
    ///
    /// Ask again soon: after about three megabytes nobody has read, the
    /// computer is made to wait (half a megabyte is kept here, the rest is
    /// what an SSH connection lets a computer send ahead).
    pub async fn next_output(&self) -> Option<Vec<u8>> {
        let mut output = self.output.lock().await;
        let mut bytes = output.recv().await?;
        while bytes.len() + PIECE <= ANSWER
            && let Ok(more) = output.try_recv()
        {
            bytes.extend_from_slice(&more);
        }
        Some(bytes)
    }

    /// Sends what was typed or pasted. Waits while the computer is not
    /// taking it. What is sent before the session is open is kept and sent
    /// then.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `terminal.ended`, when the session is over.
    pub async fn send(&self, bytes: Vec<u8>) -> Result<(), FerryError> {
        let ended = || {
            FerryError::new(ErrorKind::Conflict, "terminal.ended")
                .with_retryable(false)
                .with_message("the terminal has ended")
        };
        if self.pane.done.is_cancelled() || self.pane.state.borrow().is_ended() {
            return Err(ended());
        }
        self.input.send(bytes).await.map_err(|_| ended())
    }

    /// Tells the computer the terminal's size, now and whenever it changes.
    pub fn resize(&self, size: TerminalSize) {
        let size = size.sane();
        self.pane.size.send_if_modified(|now| {
            let changed = *now != size;
            *now = size;
            changed
        });
    }

    /// Ends the session: the shell on the computer is hung up on, as when a
    /// terminal window is closed. Safe to call again.
    pub fn end(&self) {
        self.pane.done.cancel();
    }

    /// Where the session is.
    #[must_use]
    pub fn state(&self) -> TerminalState {
        self.pane.state.borrow().clone()
    }

    /// Waits until the session's state is another than `known`, and returns
    /// it. Returns at once when it already is, or when `known` is `Ended`.
    pub async fn next_state(&self, known: TerminalState) -> TerminalState {
        let mut states = self.pane.state.subscribe();
        if known.is_ended() {
            return self.state();
        }
        match states.wait_for(|state| *state != known).await {
            Ok(state) => state.clone(),
            // The sender lives as long as this object: not reached.
            Err(_) => self.state(),
        }
    }

    /// Whether mosh carries the session. Known once it is open.
    #[must_use]
    pub fn over_mosh(&self) -> bool {
        self.pane.over_mosh.load(Ordering::SeqCst)
    }

    /// Why SSH carries the session although the connection is set to use
    /// mosh: a code with words of its own
    /// ([`error_words`](crate::error_words)), to be said once and quietly.
    /// Nothing is wrong: the terminal works. `None` when mosh carries it, or
    /// was not wanted. Known once it is open.
    #[must_use]
    pub fn not_over_mosh(&self) -> Option<String> {
        self.pane.not_over_mosh.get().map(|&code| code.to_owned())
    }

    /// Waits for a text that a program on the computer wants on the
    /// clipboard. `None` when the session has ended. Whether to ask the
    /// person, to do it or to ignore it is for the app to decide; nobody has
    /// to call this.
    ///
    /// Over mosh only. Over SSH such a wish is among the bytes of
    /// [`next_output`](Self::next_output) (`OSC 52`), and the app's terminal
    /// view must not act on it by itself either.
    pub async fn next_clipboard(&self) -> Option<String> {
        self.clipboard.lock().await.recv().await
    }

    /// The app came back to the front: the computer is spoken to at once, on
    /// whatever network there is now. A change of network that is reported
    /// with [`Core::report_environment`](crate::Core::report_environment)
    /// does this by itself. Does nothing over SSH.
    pub fn network_changed(&self) {
        self.pane.moved.notify_one();
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.pane.done.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: TerminalSize = TerminalSize {
        columns: 80,
        rows: 24,
    };

    fn run<F: std::future::Future<Output = ()>>(work: F) {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(work);
    }

    #[test]
    fn output_arrives_in_order_and_ends_with_nothing() {
        run(async {
            let (session, line) = pair(SIZE, &CancellationToken::new());
            assert_eq!(session.state(), TerminalState::Connecting);
            line.say(TerminalState::Open);
            line.output.send(b"one ".to_vec()).await.unwrap();
            line.output.send(b"two".to_vec()).await.unwrap();
            line.ending().say(Some(3), None);
            drop(line);
            assert_eq!(session.next_output().await.unwrap(), b"one two");
            assert_eq!(session.next_output().await, None);
            let ended = TerminalState::Ended {
                exit_status: Some(3),
                error: None,
            };
            assert_eq!(session.state(), ended);
            assert_eq!(session.next_state(TerminalState::Open).await, ended);
            let refused = session.send(b"x".to_vec()).await.unwrap_err();
            assert_eq!(refused.detail().code, "terminal.ended");
        });
    }

    #[test]
    fn output_nobody_reads_stops_at_the_limit() {
        run(async {
            let (session, line) = pair(SIZE, &CancellationToken::new());
            let mut taken = 0;
            while line.output.try_send(vec![0; PIECE]).is_ok() {
                taken += 1;
            }
            assert_eq!(taken, OUTPUT_PIECES);
            // Reading makes room, and never more than the answer's limit.
            assert!(session.next_output().await.unwrap().len() <= ANSWER);
            assert!(line.output.try_send(vec![0; PIECE]).is_ok());
        });
    }

    #[test]
    fn letting_go_of_the_session_tells_the_carrier() {
        run(async {
            let (session, line) = pair(SIZE, &CancellationToken::new());
            let done = line.done();
            assert!(!done.is_cancelled());
            drop(session);
            assert!(done.is_cancelled());
        });
    }

    #[test]
    fn a_carrier_that_stops_without_a_word_still_ends_the_session() {
        run(async {
            let (session, line) = pair(SIZE, &CancellationToken::new());
            drop(line.ending());
            assert!(session.state().is_ended());
            // And nothing comes after the end.
            line.say(TerminalState::Open);
            assert!(session.state().is_ended());
        });
    }

    #[test]
    fn a_size_is_made_sane_and_only_a_change_is_told() {
        run(async {
            let (session, mut line) = pair(SIZE, &CancellationToken::new());
            session.resize(SIZE);
            assert!(!line.size.has_changed().unwrap());
            session.resize(TerminalSize {
                columns: 0,
                rows: 70_000,
            });
            assert!(line.size.has_changed().unwrap());
            let now = *line.size.borrow_and_update();
            assert_eq!((now.columns, now.rows), (1, 1_000));
        });
    }

    #[test]
    fn what_is_shown_is_not_in_debug_output() {
        run(async {
            let (session, line) = pair(SIZE, &CancellationToken::new());
            line.output.send(b"secret-text".to_vec()).await.unwrap();
            session.send(b"typed-text".to_vec()).await.unwrap();
            let shown = format!("{session:?}");
            assert!(!shown.contains("text"), "{shown}");
        });
    }
}

//! One terminal: what the app holds, and the seam to what carries it.
//!
//! [`TerminalSession`] knows nothing of SSH, mosh or tmux. It is a queue of
//! output with a limit, a queue of input, a size and a state. Whatever
//! carries the terminal has the other ends of those, a [`Line`], and is one
//! `async` function over it: plain SSH is one, mosh another, tmux the third.
//! What only tmux can do is behind [`Sessions`].
//!
//! **Output has a limit.** An app that does not read fills the queue; the
//! carrier then stops taking from the connection, and the computer waits.
//! Memory does not grow.

use std::fmt;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, PoisonError, Weak};

use serde::Serialize;
use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::error::{ErrorKind, FerryError};
use crate::runtime;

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
    /// [`SshSettings::terminal`](crate::SshSettings) is. Whether UDP gets
    /// through shows only when a session is opened.
    pub mosh: bool,
    /// Whether it has a `tmux` that works, whatever that setting is.
    pub tmux: bool,
}

/// Which session a terminal begins with where tmux carries it
/// ([`Core::open_terminal`](crate::Core::open_terminal)). Without tmux every
/// terminal is a new one.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalStart {
    /// Open Terminal: the session last used that nobody has open, or a new
    /// one.
    #[default]
    GoOn,
    /// Open Terminal Here: the one Ferry made for this folder, unless
    /// somebody has it open, or a new one.
    InFolder,
    /// New Terminal: a new one.
    New,
    /// The one a terminal had ([`TerminalTmux::key`]), whoever has it open.
    /// Is it gone, a new one, and [`TerminalDetails::notice`] says so.
    Session {
        /// Its key.
        key: String,
    },
}

/// What carries a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalWay {
    /// SSH alone: what runs in it ends with the connection.
    Ssh,
    /// mosh: it lives through sleep and another network.
    Mosh,
    /// tmux, over SSH: what runs in it goes on without a connection, and a
    /// terminal comes back to it.
    Tmux,
}

/// A tmux session on the computer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TerminalTmuxSession {
    /// Which one, for as long as it lives, whatever it is called.
    pub key: String,
    /// Its name, as `tmux ls` has it.
    pub name: String,
    /// How many windows it has.
    pub windows: u32,
    /// When somebody last opened it or typed in it, in Unix milliseconds by
    /// the computer's clock. What its programs print does not count.
    pub used_ms: i64,
    /// Whether Ferry made it.
    pub made_by_ferry: bool,
    /// Whether another terminal has it open: on another computer, or in
    /// another pane.
    pub open_elsewhere: bool,
    /// Whether it is the one this terminal shows.
    pub shown_here: bool,
}

/// The session a terminal shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TerminalTmux {
    /// Which one: for [`TerminalStart::Session`].
    pub key: String,
    /// Its name.
    pub name: String,
    /// Whether another terminal had it open when this one came to it.
    pub open_elsewhere: bool,
    /// Whether its windows have the size of this terminal. If not, they keep
    /// the size they have elsewhere, and this one shows the part around the
    /// cursor.
    pub fits: bool,
    /// Whether [`TerminalSession::fit`] can change that: tmux 3.2 and later.
    /// Before, a session open in two places is as small as the smaller
    /// (to 3.0) or as the one last typed in (3.1).
    pub can_fit: bool,
}

/// What is known of how a terminal is carried.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct TerminalDetails {
    /// What carries it. `None` until that is known.
    pub way: Option<TerminalWay>,
    /// Why the ways that were to be tried first do not carry it: codes with
    /// words of their own ([`error_words`](crate::error_words)), to be said
    /// once and quietly. Nothing is wrong: the terminal works.
    pub not_used: Vec<String>,
    /// The session, over tmux.
    pub session: Option<TerminalTmux>,
    /// Something to be said once, a code like those above:
    /// `terminal.tmux.was-gone`, `terminal.tmux.folder-gone`,
    /// `terminal.typed-lost`.
    pub notice: Option<String>,
    /// The terminal has ended and its session has not: it was left, and can
    /// be gone back to.
    pub left_running: bool,
}

/// What a terminal can do with sessions. Only tmux has them.
#[async_trait::async_trait]
pub(crate) trait Sessions: Send + Sync {
    async fn list(&self) -> Result<Vec<TerminalTmuxSession>, FerryError>;
    async fn switch_to(&self, key: &str) -> Result<(), FerryError>;
    async fn make(&self) -> Result<(), FerryError>;
    async fn end(&self, key: &str) -> Result<(), FerryError>;
    async fn fit(&self, fit: bool) -> Result<(), FerryError>;
    /// Asks which session is shown now, while there is a connection.
    async fn look(&self);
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
    /// The connection was lost, and what runs there goes on (tmux only):
    /// Ferry connects again by itself and is then in the same session.
    Reconnecting {
        /// When the connection was lost, in Unix milliseconds.
        since_ms: i64,
        /// Whether it still tries by itself. After a minute it stops, and
        /// [`TerminalSession::network_changed`] has it try again.
        trying: bool,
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
    details: watch::Sender<TerminalDetails>,
    /// What only tmux can do, while it carries the terminal.
    sessions: std::sync::Mutex<Option<Arc<dyn Sessions>>>,
    /// Lines to scroll that the computer has not been asked for yet: back
    /// when more than nothing.
    scroll: AtomicI32,
    scrolled: Notify,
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
    pub(crate) fn carried_by(&self, way: TerminalWay) {
        self.stater().change(|details| details.way = Some(way));
    }

    /// Says why a way that was to be tried first does not carry it.
    pub(crate) fn not_used(&self, code: &'static str) {
        self.stater()
            .change(|details| details.not_used.push(code.to_owned()));
    }

    /// Gives the session what only tmux can do, or takes it away.
    pub(crate) fn with_sessions(&self, sessions: Option<Arc<dyn Sessions>>) {
        *locked(&self.pane.sessions) = sessions;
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

    /// Changes what is known of how the session is carried.
    pub(crate) fn change(&self, change: impl FnOnce(&mut TerminalDetails)) {
        self.pane.details.send_if_modified(|now| {
            let before = now.clone();
            change(now);
            *now != before
        });
    }

    /// Waits for lines to scroll, and takes them all.
    pub(crate) async fn scroll(&self) -> i32 {
        loop {
            let lines = self.pane.scroll.swap(0, Ordering::SeqCst);
            if lines != 0 {
                return lines;
            }
            self.pane.scrolled.notified().await;
        }
    }
}

fn locked<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The sessions that are open, for what concerns them all.
#[derive(Debug, Default)]
pub(crate) struct Terminals {
    open: std::sync::Mutex<Vec<Weak<TerminalSession>>>,
    #[cfg(feature = "ssh")]
    pub(crate) seats: super::tmux::Seats,
    /// The computers that mosh did not get through to, and when that was
    /// seen: a terminal does not wait for it each time.
    #[cfg(feature = "ssh")]
    silent: std::sync::Mutex<std::collections::HashMap<std::net::IpAddr, std::time::Instant>>,
}

impl Terminals {
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    pub(crate) fn keep(&self, session: &Arc<TerminalSession>) {
        let mut sessions = locked(&self.open);
        sessions.retain(|session| session.strong_count() > 0);
        sessions.push(Arc::downgrade(session));
    }

    /// The device reported another network.
    pub(crate) fn network_changed(&self) {
        #[cfg(feature = "ssh")]
        locked(&self.silent).clear();
        for session in locked(&self.open).iter().filter_map(Weak::upgrade) {
            session.network_changed();
        }
    }

    /// Notes whether mosh got through to this address.
    #[cfg(feature = "ssh")]
    pub(crate) fn mosh_answered(&self, address: std::net::IpAddr, answered: bool) {
        let mut silent = locked(&self.silent);
        if answered {
            silent.remove(&address);
        } else {
            silent.insert(address, std::time::Instant::now());
        }
    }

    /// Whether mosh did not get through to this address within the last
    /// hour, on the network there is.
    #[cfg(feature = "ssh")]
    pub(crate) fn mosh_is_silent(&self, address: std::net::IpAddr) -> bool {
        const HOLDS: std::time::Duration = std::time::Duration::from_secs(3_600);
        locked(&self.silent)
            .get(&address)
            .is_some_and(|when| when.elapsed() < HOLDS)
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
        details: watch::Sender::default(),
        sessions: std::sync::Mutex::default(),
        scroll: AtomicI32::new(0),
        scrolled: Notify::new(),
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
        // Lines that still wait to be scrolled would be scrolled after this
        // and hide what it does. All text comes through here: keys, pasted
        // text, dictation. A new size drops nothing: who looks back then
        // goes on looking back.
        self.pane.scroll.store(0, Ordering::SeqCst);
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
    /// terminal window is closed. Over tmux what runs there goes on
    /// ([`end_session`](Self::end_session) ends it). Safe to call again.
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

    /// How the session is carried, as far as it is known now.
    #[must_use]
    pub fn details(&self) -> TerminalDetails {
        self.pane.details.borrow().clone()
    }

    /// Waits until that is another than `known`, and returns it.
    pub async fn next_details(&self, known: TerminalDetails) -> TerminalDetails {
        let mut details = self.pane.details.subscribe();
        match details.wait_for(|details| *details != known).await {
            Ok(details) => details.clone(),
            // The sender lives as long as this object: not reached.
            Err(_) => self.details(),
        }
    }

    /// The notice was read: it is not said again.
    pub fn notice_was_read(&self) {
        self.stater().change(|details| details.notice = None);
    }

    /// The tmux sessions on the computer, the one last used first.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `terminal.tmux.not-used`, when tmux does not carry
    /// this terminal; otherwise as using the connection fails. So do the
    /// four below.
    pub async fn tmux_sessions(&self) -> Result<Vec<TerminalTmuxSession>, FerryError> {
        let sessions = self.sessions()?;
        runtime::run(async move { sessions.list().await }).await
    }

    /// Shows another session here. The one before goes on without this
    /// terminal. One that another computer has open stays there, and keeps
    /// its size where tmux can do that ([`TerminalTmux::fits`]).
    ///
    /// # Errors
    ///
    /// Also `NotFound`, code `terminal.tmux.gone`, when it has ended.
    pub async fn switch_to(&self, key: String) -> Result<(), FerryError> {
        let sessions = self.sessions()?;
        runtime::run(async move { sessions.switch_to(&key).await }).await
    }

    /// Makes a new session in the folder the terminal was opened in, and
    /// shows it here. The one before goes on.
    ///
    /// # Errors
    ///
    /// As [`tmux_sessions`](Self::tmux_sessions).
    pub async fn new_session(&self) -> Result<(), FerryError> {
        let sessions = self.sessions()?;
        runtime::run(async move { sessions.make().await }).await
    }

    /// Ends a session **and every program in it**: ask first. When it is the
    /// one shown here, this terminal ends as well. One that is gone is no
    /// error.
    ///
    /// # Errors
    ///
    /// As [`tmux_sessions`](Self::tmux_sessions).
    pub async fn end_session(&self, key: String) -> Result<(), FerryError> {
        let sessions = self.sessions()?;
        runtime::run(async move { sessions.end(&key).await }).await
    }

    /// Gives the session's windows the size of this terminal, or leaves them
    /// the one they have elsewhere. Does nothing without
    /// [`TerminalTmux::can_fit`].
    ///
    /// # Errors
    ///
    /// As [`tmux_sessions`](Self::tmux_sessions).
    pub async fn fit(&self, fit: bool) -> Result<(), FerryError> {
        let sessions = self.sessions()?;
        runtime::run(async move { sessions.fit(fit).await }).await
    }

    /// Scrolls in the session: back by so many lines when they are more than
    /// nothing, towards the end when less. In a program that fills the
    /// screen it is the arrow keys. What is typed next goes to the end
    /// first. For a finger on the terminal; does nothing without tmux.
    ///
    /// Not needed, and not to be used, while a program there asks for the
    /// mouse: it then wants the wheel itself.
    pub fn scroll(&self, lines: i32) {
        if self.pane.details.borrow().session.is_none() {
            return;
        }
        let limit = 5_000;
        let _ = self
            .pane
            .scroll
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |now| {
                Some(now.saturating_add(lines).clamp(-limit, limit))
            });
        self.pane.scrolled.notify_one();
    }

    /// The app goes to the back, and the system may end its connections at
    /// any moment: notes which session is shown, which a person can have
    /// changed in tmux itself. Does nothing without tmux.
    pub async fn app_left(&self) {
        if let Ok(sessions) = self.sessions() {
            let _ = runtime::run(async move {
                sessions.look().await;
                Ok(())
            })
            .await;
        }
    }

    /// Waits for a text that a program on the computer wants on the
    /// clipboard. `None` when the session has ended. Whether to ask the
    /// person, to do it or to ignore it is for the app to decide; nobody has
    /// to call this.
    ///
    /// Over mosh only. Over SSH and tmux such a wish is among the bytes of
    /// [`next_output`](Self::next_output) (`OSC 52`), and the app's terminal
    /// view must not act on it by itself either.
    pub async fn next_clipboard(&self) -> Option<String> {
        self.clipboard.lock().await.recv().await
    }

    /// The app came back to the front: the computer is spoken to at once, on
    /// whatever network there is now. A change of network that is reported
    /// with [`Core::report_environment`](crate::Core::report_environment)
    /// does this by itself. Over tmux a line that is dead is found out
    /// within seconds, and made again. Does nothing over SSH alone.
    pub fn network_changed(&self) {
        self.pane.moved.notify_one();
    }
}

impl TerminalSession {
    fn stater(&self) -> Stater {
        Stater {
            pane: Arc::clone(&self.pane),
        }
    }

    fn sessions(&self) -> Result<Arc<dyn Sessions>, FerryError> {
        locked(&self.pane.sessions).clone().ok_or_else(|| {
            FerryError::new(ErrorKind::Unsupported, "terminal.tmux.not-used")
                .with_message("tmux does not carry this terminal")
        })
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

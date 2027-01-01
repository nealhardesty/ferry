//! One command that the daemon carries out for a terminal somewhere else.
//!
//! The command runs on a thread of its own, so it may wait for an answer
//! the way a program waits for its terminal. Everything here that waits
//! ends when the caller stops the command or goes away.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use ferry_wire::{Bytes, CallRequest, FromDaemon, Hidden, PIECE, ToDaemon};
use tokio_util::sync::CancellationToken;

use crate::outbox::Outbox;

/// A command under way.
#[derive(Debug)]
pub struct Call {
    /// What was asked for.
    pub request: CallRequest,
    outbox: Arc<Outbox>,
    /// What the caller answers. The sender goes when it can answer no more.
    answers: Mutex<mpsc::Receiver<ToDaemon>>,
    stop: CancellationToken,
    /// The daemon itself is stopping.
    daemon_stops: CancellationToken,
    /// It goes on when the caller goes away.
    goes_on: AtomicBool,
}

/// The side of a [`Call`] that the connection has.
#[derive(Debug)]
pub(crate) struct Caller {
    pub(crate) call: Arc<Call>,
    answers: Option<mpsc::Sender<ToDaemon>>,
}

fn gone() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "the terminal that started the command is gone",
    )
}

impl Call {
    /// Writes to the caller's standard output. Waits for a slow reader.
    pub fn out(&self, bytes: &[u8]) {
        for piece in bytes.chunks(PIECE) {
            let bytes = Bytes::from(piece);
            self.outbox.put(FromDaemon::Out { bytes }, piece.len());
        }
    }

    /// Writes to the caller's standard error. Waits for a slow reader.
    pub fn err(&self, bytes: &[u8]) {
        for piece in bytes.chunks(PIECE) {
            let bytes = Bytes::from(piece);
            self.outbox.put(FromDaemon::Err { bytes }, piece.len());
        }
    }

    /// Writes to the caller's standard error if it can go at once: for a
    /// line that the next one replaces. Never waits.
    pub fn err_at_once(&self, bytes: &[u8]) {
        self.outbox.offer(FromDaemon::Err {
            bytes: Bytes::from(bytes),
        });
    }

    fn ask_for(&self, question: FromDaemon) -> Option<ToDaemon> {
        let answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.outbox.put(question, 0) {
            return None;
        }
        answers.recv().ok()
    }

    /// Reads from the caller's standard input, at most `most` bytes.
    /// Nothing at its end.
    ///
    /// # Errors
    ///
    /// When it could not be read, or the caller is gone.
    pub fn read(&self, most: usize) -> std::io::Result<Bytes> {
        let most = u32::try_from(most.min(PIECE)).unwrap_or(u32::MAX);
        match self.ask_for(FromDaemon::Want { most }) {
            Some(ToDaemon::Input {
                bytes,
                failed: None,
            }) => Ok(bytes),
            Some(ToDaemon::Input {
                failed: Some(why), ..
            }) => Err(std::io::Error::other(why)),
            _ => Err(gone()),
        }
    }

    /// Asks the person at the caller's terminal for a secret.
    ///
    /// # Errors
    ///
    /// Why nobody could be asked, in words.
    pub fn ask(&self, question: &str) -> Result<Hidden, String> {
        let question = question.to_owned();
        match self.ask_for(FromDaemon::Ask { question }) {
            Some(ToDaemon::Answer {
                text: Some(text), ..
            }) => Ok(text),
            Some(ToDaemon::Answer {
                failed: Some(why), ..
            }) => Err(why),
            _ => Err(gone().to_string()),
        }
    }

    /// Opens an address in the caller's browser, and says whether it did.
    pub fn open(&self, address: &str) -> bool {
        let address = address.to_owned();
        matches!(
            self.ask_for(FromDaemon::Open { address }),
            Some(ToDaemon::Opened { ok: true })
        )
    }

    /// From here on the command does not stop when the caller goes away;
    /// it still stops at Ctrl-C and with the daemon.
    pub fn go_on(&self) {
        self.goes_on.store(true, Ordering::SeqCst);
    }

    /// Waits until the command should stop.
    pub async fn stopped(&self) {
        self.stop.cancelled().await;
    }

    /// Whether it is the daemon that stops, and not the person.
    #[must_use]
    pub fn daemon_stops(&self) -> bool {
        self.daemon_stops.is_cancelled()
    }
}

impl Caller {
    pub(crate) fn new(
        request: CallRequest,
        outbox: Arc<Outbox>,
        daemon_stops: &CancellationToken,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            call: Arc::new(Call {
                request,
                outbox,
                answers: Mutex::new(receiver),
                stop: daemon_stops.child_token(),
                daemon_stops: daemon_stops.clone(),
                goes_on: AtomicBool::new(false),
            }),
            answers: Some(sender),
        }
    }

    /// Passes on an answer.
    pub(crate) fn answer(&self, answer: ToDaemon) {
        if let Some(answers) = &self.answers {
            // An error means that the command has ended.
            let _ = answers.send(answer);
        }
    }

    /// Ctrl-C, or the daemon stops. Whatever waits for an answer goes on.
    pub(crate) fn stop(&mut self) {
        self.answers = None;
        self.call.outbox.hurry();
        self.call.stop.cancel();
    }

    /// The caller went away.
    pub(crate) fn leave(&mut self) {
        self.answers = None;
        self.call.outbox.close();
        if !self.call.goes_on.load(Ordering::SeqCst) {
            self.call.stop.cancel();
        }
    }
}

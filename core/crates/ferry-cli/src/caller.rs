//! Who gave the command, and the one way to reach them (ARCHITECTURE
//! §15.2).
//!
//! A command is the same function whether it runs in the process that was
//! typed or in the daemon. What differs is here: [`ThisTerminal`] is the
//! process's own terminal, folder and environment, and [`Elsewhere`] is a
//! terminal at the other end of the daemon's socket. The files of `cmd/`
//! reach neither the process nor its terminal by any other way, and
//! `tests/command_rules.rs` fails if one does.

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferry_daemon::call::Call;
use ferry_ffi::ErrorKind;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::fail::Failure;
use crate::prompt::{self, Secret};

/// Why a command stops before its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// Ctrl-C, or nobody is there any more.
    Person,
    /// The daemon it runs in is stopping.
    Daemon,
}

/// The terminal, the folder and the environment a command was given in.
pub(crate) trait Caller: Send + Sync {
    /// Writes to standard output, waiting for a slow reader.
    fn out(&self, bytes: &[u8]);
    /// Writes to standard error, waiting for a slow reader.
    fn err(&self, bytes: &[u8]);
    /// Writes a line that the next one replaces, and never waits: the
    /// core's threads call this.
    fn progress(&self, bytes: &[u8]);
    /// Whether standard error is a terminal.
    fn shows_progress(&self) -> bool;
    /// Reads standard input: at most `most` bytes, and none at its end.
    fn read(&self, most: usize) -> std::io::Result<Zeroizing<Vec<u8>>>;
    /// Asks the person for a secret, without showing what they type.
    fn ask(&self, question: &str) -> Result<Secret, Failure>;
    /// Opens an address in the person's browser.
    fn open(&self, address: &str) -> bool;
    /// A variable of the environment.
    fn variable(&self, name: &str) -> Option<String>;
    /// The folder the command was typed in.
    fn folder(&self) -> Option<PathBuf>;
    /// Waits until the command should stop.
    fn stopped(&self) -> Pin<Box<dyn Future<Output = Stop> + Send + '_>>;
    /// From here on the command does not end because its terminal closed.
    fn go_on(&self);
}

/// The variables a command may look at, beside those called `FERRY_…`:
/// where data and the setup file are kept when nothing says so, and whether
/// the person sits at another computer.
pub(crate) const OTHER_VARIABLES: &[&str] =
    &["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "SSH_CONNECTION"];

/// This process's own terminal.
#[derive(Debug, Default)]
pub(crate) struct ThisTerminal {
    stop: CancellationToken,
    /// A person is being waited for, so Ctrl-C has nothing to wind down.
    asking: AtomicBool,
}

impl ThisTerminal {
    /// Ctrl-C: the command stops, and winds down what it began. A second
    /// one, or one while a person is being waited for, ends the process.
    pub(crate) fn interrupt(&self) {
        prompt::restore_terminal();
        if self.stop.is_cancelled() || self.asking.load(Ordering::SeqCst) {
            std::process::exit(130);
        }
        self.stop.cancel();
    }

    fn while_asking<T>(&self, wait: impl FnOnce() -> T) -> T {
        self.asking.store(true, Ordering::SeqCst);
        let answer = wait();
        self.asking.store(false, Ordering::SeqCst);
        answer
    }
}

/// Reads standard input once, as much as is there, at most `most` bytes.
pub(crate) fn read_input(most: usize) -> std::io::Result<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(vec![0_u8; most]);
    loop {
        match std::io::stdin().lock().read(&mut bytes) {
            Ok(read) => {
                bytes.truncate(read);
                return Ok(bytes);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Writes to standard output. A reader that went away (`| head`) is not an
/// error worth a message: the tool just stops.
pub(crate) fn write_out(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

pub(crate) fn write_err(bytes: &[u8]) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(bytes);
    let _ = err.flush();
}

/// Opens an address in the browser of whoever sits at this computer. Only
/// a web address: nothing else is ever handed to the system to open.
pub(crate) fn open_browser(address: &str) -> bool {
    if !address.starts_with("https://") && !address.starts_with("http://") {
        return false;
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(address)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

impl Caller for ThisTerminal {
    fn out(&self, bytes: &[u8]) {
        write_out(bytes);
    }

    fn err(&self, bytes: &[u8]) {
        write_err(bytes);
    }

    fn progress(&self, bytes: &[u8]) {
        write_err(bytes);
    }

    fn shows_progress(&self) -> bool {
        std::io::stderr().is_terminal()
    }

    fn read(&self, most: usize) -> std::io::Result<Zeroizing<Vec<u8>>> {
        self.while_asking(|| read_input(most))
    }

    fn ask(&self, question: &str) -> Result<Secret, Failure> {
        self.while_asking(|| prompt::from_terminal(question))
            .map_err(no_terminal)
    }

    fn open(&self, address: &str) -> bool {
        open_browser(address)
    }

    fn variable(&self, name: &str) -> Option<String> {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    }

    fn folder(&self) -> Option<PathBuf> {
        std::env::current_dir().ok()
    }

    fn stopped(&self) -> Pin<Box<dyn Future<Output = Stop> + Send + '_>> {
        Box::pin(async {
            self.stop.cancelled().await;
            Stop::Person
        })
    }

    /// A process whose terminal closes is ended by the system.
    fn go_on(&self) {}
}

/// Nobody could be asked: `why`, in the system's words.
fn no_terminal(why: String) -> Failure {
    if why == prompt::NOT_TEXT {
        return Failure::new(ErrorKind::Unsupported, "cli.password.not-text", why);
    }
    Failure::new(
        ErrorKind::Locked,
        "cli.password.no-terminal",
        format!("there is no terminal to ask for it on ({why})"),
    )
}

/// A terminal at the other end of the daemon's socket.
#[derive(Debug)]
pub(crate) struct Elsewhere(pub(crate) Arc<Call>);

impl Caller for Elsewhere {
    fn out(&self, bytes: &[u8]) {
        self.0.out(bytes);
    }

    fn err(&self, bytes: &[u8]) {
        self.0.err(bytes);
    }

    fn progress(&self, bytes: &[u8]) {
        self.0.err_at_once(bytes);
    }

    fn shows_progress(&self) -> bool {
        self.0.request.terminal
    }

    fn read(&self, most: usize) -> std::io::Result<Zeroizing<Vec<u8>>> {
        self.0.read(most).map(|bytes| bytes.0)
    }

    fn ask(&self, question: &str) -> Result<Secret, Failure> {
        self.0
            .ask(question)
            .map(|answer| Zeroizing::new(answer.expose().to_owned()))
            .map_err(no_terminal)
    }

    fn open(&self, address: &str) -> bool {
        self.0.open(address)
    }

    fn variable(&self, name: &str) -> Option<String> {
        self.0
            .request
            .variables
            .get(name)
            .map(|value| value.expose().to_owned())
    }

    fn folder(&self) -> Option<PathBuf> {
        self.0.request.folder.as_ref().map(PathBuf::from)
    }

    fn stopped(&self) -> Pin<Box<dyn Future<Output = Stop> + Send + '_>> {
        Box::pin(async {
            self.0.stopped().await;
            if self.0.daemon_stops() {
                Stop::Daemon
            } else {
                Stop::Person
            }
        })
    }

    fn go_on(&self) {
        self.0.go_on();
    }
}

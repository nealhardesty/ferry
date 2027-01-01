//! Asking for a password without showing it, and the other ways to give
//! one that never put it on a command line.
//!
//! A password is taken from, in order: standard input when
//! `--password-stdin` was given (its first line); the environment
//! variable the caller names; the terminal, with the echo off. **Never
//! from an argument**: an argument is visible to every user of the
//! machine in `ps`, and stays in the shell's history.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Mutex, PoisonError};

use ferry_ffi::ErrorKind;
use rustix::termios::{LocalModes, OptionalActions, Termios, tcgetattr, tcsetattr};
use zeroize::Zeroizing;

use crate::app::App;
use crate::fail::Failure;

/// A secret, wiped from memory when dropped.
pub(crate) type Secret = Zeroizing<String>;

fn strip_line_end(mut text: Secret) -> Secret {
    while text.ends_with('\n') || text.ends_with('\r') {
        text.pop();
    }
    text
}

/// The first line of standard input.
pub(crate) fn from_stdin(app: &App) -> Result<Secret, Failure> {
    app.read_line()
        .map(strip_line_end)
        .map_err(|error| Failure::new(ErrorKind::Internal, "cli.password.stdin", error))
}

/// What [`from_terminal`] says of something typed that is not UTF-8.
pub(crate) const NOT_TEXT: &str = "what was typed is not text";

/// How the terminal was before its echo was turned off, while it is off.
static BEFORE: Mutex<Option<Termios>> = Mutex::new(None);

/// Gives the terminal its echo back, if a question has turned it off. For
/// Ctrl-C, which may come while a password is being typed.
pub(crate) fn restore_terminal() {
    let before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(before) = before
        && let Ok(terminal) = std::fs::File::open("/dev/tty")
    {
        let _ = tcsetattr(&terminal, OptionalActions::Flush, &before);
    }
}

/// Asks on this process's terminal, with the echo off. Uses `/dev/tty`, so
/// it works while standard input or output is a pipe. An error is in words.
pub(crate) fn from_terminal(question: &str) -> Result<Secret, String> {
    let mut terminal = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|error| error.to_string())?;
    let before = tcgetattr(&terminal).map_err(|error| error.to_string())?;
    let mut quiet = before.clone();
    quiet.local_modes.remove(LocalModes::ECHO);
    quiet.local_modes.insert(LocalModes::ECHONL);
    let _ = terminal.write_all(question.as_bytes());
    let _ = terminal.flush();
    *BEFORE.lock().unwrap_or_else(PoisonError::into_inner) = Some(before);
    if let Err(error) = tcsetattr(&terminal, OptionalActions::Flush, &quiet) {
        restore_terminal();
        return Err(error.to_string());
    }
    // Read a byte at a time: a buffered reader could take more than the
    // line and keep it where it is never wiped.
    let mut bytes = Zeroizing::new(Vec::new());
    let mut byte = [0_u8; 1];
    let read = loop {
        match terminal.read(&mut byte) {
            Ok(0) => break Ok(()),
            Ok(_) if byte[0] == b'\n' => break Ok(()),
            Ok(_) => bytes.push(byte[0]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => break Err(error),
        }
    };
    // Whatever happened, give the terminal back as it was.
    restore_terminal();
    read.map_err(|error| error.to_string())?;
    let text = String::from_utf8(std::mem::take(&mut *bytes)).map_err(|_| NOT_TEXT.to_owned())?;
    Ok(strip_line_end(Zeroizing::new(text)))
}

/// Asks on this process's terminal whether to go on. No is the answer of an
/// empty line, and where there is no terminal.
pub(crate) fn yes(question: &str) -> bool {
    let terminal = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty");
    let Ok(mut terminal) = terminal else {
        return false;
    };
    let _ = terminal.write_all(question.as_bytes());
    let _ = terminal.flush();
    let mut line = String::new();
    let _ = BufReader::new(terminal).read_line(&mut line);
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Where a secret may come from, for one command.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source<'a> {
    /// The environment variable that may hold it.
    pub env: &'a str,
    /// What to ask on the terminal.
    pub question: &'a str,
    /// Ask twice and compare, for a new password.
    pub confirm: bool,
}

/// Gets a secret from the first source that has one.
pub(crate) fn secret(app: &App, source: Source<'_>) -> Result<Secret, Failure> {
    if app.password_stdin {
        return from_stdin(app);
    }
    if let Some(value) = app.caller.variable(source.env) {
        return Ok(Zeroizing::new(value));
    }
    let first =
        app.caller
            .ask(&format!("{}: ", source.question))
            .map_err(|failure| match failure {
                Failure::Core(error) if error.detail().code == "cli.password.no-terminal" => {
                    Failure::new(
                        ErrorKind::Locked,
                        "cli.password.needed",
                        format!(
                            "a password is needed and there is no terminal to ask on: \
                         set {} or use --password-stdin",
                            source.env
                        ),
                    )
                }
                other => other,
            })?;
    if source.confirm {
        let second = app.caller.ask(&format!("{} again: ", source.question))?;
        if *first != *second {
            return Err(Failure::usage("the two did not match; nothing was done"));
        }
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_line_end_is_taken_off() {
        let stripped = strip_line_end(Zeroizing::new("  pass word \r\n".to_owned()));
        assert_eq!(stripped.as_str(), "  pass word ");
        assert_eq!(strip_line_end(Zeroizing::new(String::new())).as_str(), "");
    }
}

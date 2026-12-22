//! Asking for a password without showing it, and the other ways to give
//! one that never put it on a command line.
//!
//! A password is taken from, in order: standard input when
//! `--password-stdin` was given (its first line); the environment
//! variable the caller names; the terminal, with the echo off. **Never
//! from an argument**: an argument is visible to every user of the
//! machine in `ps`, and stays in the shell's history.

use std::io::{BufRead, Read, Write};

use ferry_ffi::ErrorKind;
use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
use zeroize::Zeroizing;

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
pub(crate) fn from_stdin() -> Result<Secret, Failure> {
    let mut text = Zeroizing::new(String::new());
    std::io::stdin()
        .lock()
        .read_line(&mut text)
        .map_err(|error| Failure::new(ErrorKind::Internal, "cli.password.stdin", error))?;
    Ok(strip_line_end(text))
}

/// Asks on the terminal, with the echo off. Uses `/dev/tty`, so it works
/// while standard input or output is a pipe.
pub(crate) fn from_terminal(question: &str) -> Result<Secret, Failure> {
    let no_terminal = |error: &dyn std::fmt::Display| {
        Failure::new(
            ErrorKind::Locked,
            "cli.password.no-terminal",
            format!("there is no terminal to ask for it on ({error})"),
        )
    };
    let mut terminal = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|error| no_terminal(&error))?;
    let before = tcgetattr(&terminal).map_err(|error| no_terminal(&error))?;
    let mut quiet = before.clone();
    quiet.local_modes.remove(LocalModes::ECHO);
    quiet.local_modes.insert(LocalModes::ECHONL);
    let _ = terminal.write_all(question.as_bytes());
    let _ = terminal.flush();
    tcsetattr(&terminal, OptionalActions::Flush, &quiet).map_err(|error| no_terminal(&error))?;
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
    let _ = tcsetattr(&terminal, OptionalActions::Flush, &before);
    read.map_err(|error| no_terminal(&error))?;
    let text = String::from_utf8(std::mem::take(&mut *bytes)).map_err(|_| {
        Failure::new(
            ErrorKind::Unsupported,
            "cli.password.not-text",
            "what was typed is not text",
        )
    })?;
    Ok(strip_line_end(Zeroizing::new(text)))
}

/// Where a secret may come from, for one command.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source<'a> {
    /// `--password-stdin` was given.
    pub stdin: bool,
    /// The environment variable that may hold it.
    pub env: &'a str,
    /// What to ask on the terminal.
    pub question: &'a str,
    /// Ask twice and compare, for a new password.
    pub confirm: bool,
}

/// Gets a secret from the first source that has one.
pub(crate) fn secret(source: Source<'_>) -> Result<Secret, Failure> {
    if source.stdin {
        return from_stdin();
    }
    if let Ok(value) = std::env::var(source.env) {
        return Ok(Zeroizing::new(value));
    }
    let first =
        from_terminal(&format!("{}: ", source.question)).map_err(|failure| match failure {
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
        let second = from_terminal(&format!("{} again: ", source.question))?;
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

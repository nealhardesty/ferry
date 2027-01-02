//! How a command fails: the exit status and what is said about it.
//!
//! The exit statuses are part of Ferry's public surface (SPEC §24.6):
//! scripts branch on them.

use std::path::Path;

use ferry_ffi::{ErrorKind, FerryError};

/// The command was not understood: a missing argument, an unknown flag.
pub(crate) const EXIT_USAGE: u8 = 2;
/// Another ferry has the data folder open.
pub(crate) const EXIT_BUSY: u8 = 12;
/// A sync run finished, and something needs a look: a conflict, a
/// skipped or failed file.
pub(crate) const EXIT_SYNC_ISSUES: u8 = 20;
/// A guard stopped a sync run before it changed anything.
pub(crate) const EXIT_SYNC_STOPPED: u8 = 21;
/// A sync run could not start now and will when it can.
pub(crate) const EXIT_SYNC_WAITING: u8 = 22;
/// A sync run could not be carried out.
pub(crate) const EXIT_SYNC_FAILED: u8 = 23;
/// Two files were compared and are not the same.
pub(crate) const EXIT_DIFFERENT: u8 = 24;
/// No daemon is running, where one was asked after.
pub(crate) const EXIT_NO_DAEMON: u8 = 25;

/// Why a command stopped.
#[derive(Debug)]
pub(crate) enum Failure {
    /// The command line was wrong. Nothing was attempted.
    Usage(String),
    /// The core, a store or this machine refused.
    Core(FerryError),
    /// Another ferry has the data folder open, and it was waited for long
    /// enough, or it cannot be asked. Nothing was done: a code, and who it
    /// is in words.
    Busy(&'static str, String),
    /// A daemon opened the data folder while this command was about to. Not
    /// shown: the command is given to the daemon instead, unless it has
    /// already read or written something.
    DaemonCame,
    /// The command already printed what happened as its result (a failed
    /// connection test's report); only the exit status is left to give.
    Quiet(u8),
}

impl From<FerryError> for Failure {
    fn from(error: FerryError) -> Self {
        Self::Core(error)
    }
}

impl From<ferry_config::Error> for Failure {
    fn from(error: ferry_config::Error) -> Self {
        use ferry_config::{Error, Problem};
        match error {
            Error::Core(error) => Self::Core(error),
            Error::Io(error) => Self::new(
                ErrorKind::Permission,
                "config.io",
                format!("the setup file could not be written: {error}"),
            ),
            Error::Words(words) => Self::new(ErrorKind::Conflict, "config.in-use", words),
            Error::Problem(problem) => Self::new(
                match problem {
                    Problem::Missing => ErrorKind::NotFound,
                    Problem::Unreadable(_) | Problem::Mistakes(_) => ErrorKind::Corrupt,
                    Problem::Empty | Problem::New => ErrorKind::Conflict,
                },
                problem.code(),
                &problem,
            ),
        }
    }
}

impl Failure {
    /// A mistake on the command line.
    pub(crate) fn usage(text: impl Into<String>) -> Self {
        Self::Usage(text.into())
    }

    /// A failure of this machine's file system, about `path`.
    pub(crate) fn io(code: &str, path: &Path, error: &std::io::Error) -> Self {
        Self::Core(FerryError::from_io(code, path, error))
    }

    /// A failure with a kind and a sentence.
    pub(crate) fn new(kind: ErrorKind, code: &str, message: impl std::fmt::Display) -> Self {
        Self::Core(FerryError::new(kind, code).with_message(message))
    }

    /// The process's exit status for this failure.
    pub(crate) fn exit(&self) -> u8 {
        match self {
            Self::Usage(_) => EXIT_USAGE,
            Self::Core(error) => exit_for(error.kind()),
            Self::Busy(..) | Self::DaemonCame => EXIT_BUSY,
            Self::Quiet(status) => *status,
        }
    }

    /// The stable code: `cli.usage`, or the core's.
    pub(crate) fn code(&self) -> String {
        match self {
            Self::Usage(_) => "cli.usage".to_owned(),
            Self::Core(error) => error.detail().code,
            Self::Busy(code, _) => (*code).to_owned(),
            Self::DaemonCame => "cli.daemon.came".to_owned(),
            Self::Quiet(_) => String::new(),
        }
    }

    /// What to tell a person, without the `ferry:` in front.
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Usage(text) | Self::Busy(_, text) => text.clone(),
            Self::DaemonCame => {
                "a daemon has just opened the data folder: give the command again".to_owned()
            }
            Self::Quiet(_) => String::new(),
            Self::Core(error) => {
                let detail = error.detail();
                // Git's codes have a sentence each, and what comes with one
                // is the server's or the library's own words.
                let of_git = detail.code.starts_with("git.") || detail.code.starts_with("github.");
                let words = of_git
                    .then(|| ferry_ffi::error_words(detail.code.clone()))
                    .flatten();
                let mut text = match (words, &detail.message) {
                    (Some(words), Some(message)) => format!("{words} ({message})"),
                    (Some(words), None) => words,
                    (None, Some(message)) => message.clone(),
                    (None, None) => describe(error.kind()).to_owned(),
                };
                if let Some(path) = &detail.path
                    && !text.contains(path.as_str())
                {
                    text = format!("{path}: {text}");
                }
                format!("{text} [{}]", detail.code)
            }
        }
    }

    /// What to tell a person, without the code: for a note beside a result.
    pub(crate) fn plainly(&self) -> String {
        let text = self.text();
        let code = format!(" [{}]", self.code());
        text.strip_suffix(&code).unwrap_or(&text).to_owned()
    }

    /// What to try next, when there is something.
    pub(crate) fn hint(&self) -> Option<&'static str> {
        let code = self.code();
        Some(match code.as_str() {
            "cli.usage" => "Try 'ferry help'.",
            "cli.busy" => "--wait SECONDS waits longer.",
            "cli.daemon.other-version" => {
                "'ferry daemon restart' starts this version; what is under way goes on afterwards."
            }
            "config.mistake" | "config.unreadable" => {
                "Correct that line, or 'ferry config restore' writes the last good file again \
                 and keeps yours beside it."
            }
            "cli.sync.held" => "'ferry config apply' tries it again.",
            "config.new" => "'ferry config apply --yes' starts it all.",
            "vault.locked" | "vault.password.needed" => {
                "Give the password at the prompt, in FERRY_VAULT_PASSWORD, or on standard input \
                 with --password-stdin. 'ferry vault unlock NAME --keep' stores it so later \
                 commands do not ask."
            }
            "vault.unsupported" => {
                "This vault is in a format Ferry does not read (SPEC §10.1). Open it with \
                 Cryptomator and migrate it to format 8."
            }
            "cli.secrets.keyring.locked" => {
                "Once it is open, 'ferry secrets move' puts them where they can always be read."
            }
            "store.ssh.files-another-way" | "store.ssh.files-failed" => {
                "'ferry connection files NAME --other-way' uses the way that works now. Syncs \
                 there then start again with a first run, which deletes nothing."
            }
            "store.backend.not-built" => {
                "This build of ferry leaves that kind of connection out. 'ferry doctor' lists \
                 what was built."
            }
            _ => return None,
        })
    }
}

/// The exit status for each kind of error (SPEC §24.6).
pub(crate) const fn exit_for(kind: ErrorKind) -> u8 {
    match kind {
        ErrorKind::Internal => 1,
        ErrorKind::Auth => 3,
        ErrorKind::Unreachable => 4,
        ErrorKind::NotFound => 5,
        ErrorKind::Permission => 6,
        ErrorKind::Conflict => 7,
        ErrorKind::Unsupported => 8,
        ErrorKind::Corrupt => 9,
        ErrorKind::Quota => 10,
        ErrorKind::Locked => 11,
        // What a shell reports for a command stopped by Ctrl-C.
        ErrorKind::Cancelled => 130,
    }
}

/// Every exit status and what it means, for `ferry help exit-codes`.
pub(crate) const EXIT_TABLE: &[(u8, &str)] = &[
    (0, "done"),
    (1, "a bug in ferry, or a failure it has no better word for"),
    (2, "the command line was wrong; nothing was attempted"),
    (
        3,
        "wrong or missing credentials, a wrong vault password included",
    ),
    (4, "the server could not be reached"),
    (5, "no such file, folder, location, connection or vault"),
    (6, "the server or this machine refused permission"),
    (
        7,
        "something is in the way: it already exists, or it is in use",
    ),
    (
        8,
        "this kind of location, this vault format or this build cannot do that",
    ),
    (
        9,
        "damaged data: a vault that fails its checks, a short download, a setup file with a \
         mistake",
    ),
    (10, "out of space or over quota"),
    (11, "locked: a vault that needs its password"),
    (
        EXIT_BUSY,
        "busy: another ferry has the data folder open; nothing was done",
    ),
    (
        EXIT_SYNC_ISSUES,
        "a sync ran and had problems: a conflict, a skipped or failed file",
    ),
    (
        EXIT_SYNC_STOPPED,
        "a sync needs approval and has changed nothing: 'ferry sync approve'",
    ),
    (
        EXIT_SYNC_WAITING,
        "a sync is waiting: a server out of reach, or a condition unmet",
    ),
    (EXIT_SYNC_FAILED, "a sync run failed"),
    (
        EXIT_DIFFERENT,
        "'ferry diff' compared two files and they differ, or could not be compared as text",
    ),
    (
        EXIT_NO_DAEMON,
        "no daemon is running: 'ferry daemon status', or 'ferry status' with syncs that need one",
    ),
    (130, "canceled"),
];

const fn describe(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Auth => "the credentials were refused",
        ErrorKind::Unreachable => "it could not be reached",
        ErrorKind::NotFound => "there is no such thing",
        ErrorKind::Permission => "permission was refused",
        ErrorKind::Conflict => "something is in the way",
        ErrorKind::Unsupported => "that is not supported here",
        ErrorKind::Corrupt => "the data is damaged",
        ErrorKind::Quota => "there is no space left",
        ErrorKind::Locked => "it is locked",
        ErrorKind::Cancelled => "canceled",
        ErrorKind::Internal => "something went wrong inside ferry",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_own_exit_status_and_the_table_lists_it() {
        let kinds = [
            ErrorKind::Internal,
            ErrorKind::Auth,
            ErrorKind::Unreachable,
            ErrorKind::NotFound,
            ErrorKind::Permission,
            ErrorKind::Conflict,
            ErrorKind::Unsupported,
            ErrorKind::Corrupt,
            ErrorKind::Quota,
            ErrorKind::Locked,
            ErrorKind::Cancelled,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for kind in kinds {
            let status = exit_for(kind);
            assert!(status != 0 && status != EXIT_USAGE);
            assert!(seen.insert(status), "{kind:?} shares {status}");
            assert!(EXIT_TABLE.iter().any(|(listed, _)| *listed == status));
        }
        assert_eq!(EXIT_TABLE.len(), kinds.len() + 2 + 7);
    }

    #[test]
    fn the_text_names_the_path_once_and_ends_with_the_code() {
        let failure = Failure::Core(
            FerryError::new(ErrorKind::NotFound, "store.not_found").with_path("a/b.txt"),
        );
        assert_eq!(
            failure.text(),
            "a/b.txt: there is no such thing [store.not_found]"
        );
        assert_eq!(failure.exit(), 5);
        let usage = Failure::usage("missing <name>");
        assert_eq!((usage.exit(), usage.code().as_str()), (2, "cli.usage"));
        assert!(usage.hint().is_some());
    }
}

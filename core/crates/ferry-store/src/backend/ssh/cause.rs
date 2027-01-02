//! Why a command did not do what it was asked, read from what it said.
//!
//! The programs differ in their words, and end them all with the system's
//! own text for the reason, which is the same on Linux with either of its C
//! libraries, on the BSDs and on macOS as long as they speak English, which
//! they are told to. What is not recognised is said to be unknown.

use crate::error::{Error, NameViolation, Reason};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cause {
    Missing,
    Denied,
    ReadOnly,
    Full,
    Exists,
    NotEmpty,
    NameTooLong,
    NotAFolder,
    IsAFolder,
    AnotherDisk,
    Busy,
    BadName,
    /// The disk itself is in trouble, or a server behind it.
    Trouble,
    /// This computer has no command for it.
    NotOffered,
    Unknown,
}

/// The system's texts. `sh` has words of its own for two of them.
const TEXTS: [(&str, Cause); 33] = [
    ("No such file or directory", Cause::Missing),
    ("nonexistent directory", Cause::Missing),
    ("Directory nonexistent", Cause::Missing),
    ("Permission denied", Cause::Denied),
    ("Operation not permitted", Cause::Denied),
    ("Access denied", Cause::Denied),
    ("Read-only file system", Cause::ReadOnly),
    ("No space left on device", Cause::Full),
    ("Disk quota exceeded", Cause::Full),
    ("Disc quota exceeded", Cause::Full),
    ("Quota exceeded", Cause::Full),
    ("No free inodes", Cause::Full),
    ("File exists", Cause::Exists),
    ("file exists", Cause::Exists),
    ("cannot overwrite existing file", Cause::Exists),
    ("Directory not empty", Cause::NotEmpty),
    ("File name too long", Cause::NameTooLong),
    ("Filename too long", Cause::NameTooLong),
    ("Not a directory", Cause::NotAFolder),
    ("Is a directory", Cause::IsAFolder),
    ("is a directory", Cause::IsAFolder),
    ("Cross-device link", Cause::AnotherDisk),
    ("cross-device link", Cause::AnotherDisk),
    ("Resource busy", Cause::Busy),
    ("resource busy", Cause::Busy),
    ("Text file busy", Cause::Busy),
    ("Illegal byte sequence", Cause::BadName),
    ("Invalid argument", Cause::BadName),
    ("I/O error", Cause::Trouble),
    ("Input/output error", Cause::Trouble),
    ("Stale file handle", Cause::Trouble),
    ("Stale NFS file handle", Cause::Trouble),
    ("Transport endpoint is not connected", Cause::Trouble),
];

impl Cause {
    /// The reason a message ends with. A name in front of it may hold any
    /// text, so only the end counts.
    pub(super) fn of(text: &str) -> Self {
        // The programs written in Rust add a number (Ubuntu 25.10).
        let said = match text.trim_end().rsplit_once(" (os error ") {
            Some((said, number)) if number.ends_with(')') => said,
            _ => text.trim_end(),
        };
        let said = said.trim_end_matches(['.', '\'', '"']);
        TEXTS
            .iter()
            .find(|(words, _)| said.ends_with(words))
            .map_or(Self::Unknown, |&(_, cause)| cause)
    }

    /// Of several messages, one for a line, the first that is more than
    /// something not being there.
    pub(super) fn worst(text: &str) -> Self {
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(Self::of)
            .find(|&cause| cause != Self::Missing)
            .unwrap_or(if text.trim().is_empty() {
                Self::Unknown
            } else {
                Self::Missing
            })
    }

    /// The error a person is told. `doing` is what was being done.
    pub(super) fn error(self, doing: &str) -> Error {
        match self {
            Self::Missing => Error::not_found("no such file or folder"),
            Self::Denied => {
                Error::permission(format!("the computer does not let this account {doing}"))
            }
            Self::ReadOnly => Error::permission("the computer's disk can only be read"),
            // Trying again does not make room.
            Self::Full => Error::quota("the computer's disk is full").with_retryable(false),
            Self::Exists => {
                Error::conflict("something is already there").with_reason(Reason::AlreadyExists)
            }
            Self::NotEmpty => {
                Error::conflict("the folder is not empty").with_reason(Reason::FolderNotEmpty)
            }
            Self::NameTooLong => {
                Error::unsupported("the name is longer than the computer can hold")
                    .with_reason(Reason::Name(NameViolation::NameTooLong))
            }
            Self::NotAFolder => Error::conflict("a file is where a folder is needed")
                .with_reason(Reason::NotAFolder),
            Self::IsAFolder => {
                Error::conflict("a folder is there, not a file").with_reason(Reason::IsAFolder)
            }
            Self::AnotherDisk => {
                Error::unsupported("the place is on another disk").with_reason(Reason::AnotherDisk)
            }
            Self::Busy => Error::permission("the computer is using this itself"),
            Self::BadName => Error::unsupported("the computer cannot hold this name"),
            Self::Trouble => Error::unreachable("the computer cannot reach its own disk"),
            Self::NotOffered => Error::missing_ability(doing),
            Self::Unknown => Error::permission(format!(
                "the computer could not {doing}, and does not say why"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_message_says_why() {
        for (text, cause) in [
            (
                "stat: cannot statx '/a': No such file or directory",
                Cause::Missing,
            ),
            (
                "stat: can't stat '/a': No such file or directory\n",
                Cause::Missing,
            ),
            (
                "/bin/sh: 3: cannot create /x/y: Directory nonexistent",
                Cause::Missing,
            ),
            (
                "sh: can't create /x/y: nonexistent directory",
                Cause::Missing,
            ),
            (
                "rm: /a/Permission denied: No such file or directory",
                Cause::Missing,
            ),
            (
                "mkdir: can't create directory '/a': File exists",
                Cause::Exists,
            ),
            (
                "/bin/sh: line 4: /a: cannot overwrite existing file",
                Cause::Exists,
            ),
            ("scp: /full/big: No space left on device", Cause::Full),
            (
                "mv: cannot move 'a' to 'b': Device or resource busy",
                Cause::Busy,
            ),
            (
                "stat: cannot stat '/a': No such file or directory (os error 2)",
                Cause::Missing,
            ),
            ("Killed", Cause::Unknown),
            ("", Cause::Unknown),
        ] {
            assert_eq!(Cause::of(text), cause, "{text}");
        }
    }

    #[test]
    fn of_several_the_worst_counts() {
        let gone = "find: '/a': No such file or directory\n";
        assert_eq!(Cause::worst(gone), Cause::Missing);
        assert_eq!(
            Cause::worst(&format!("{gone}find: '/b': Permission denied\n")),
            Cause::Denied
        );
        // A name with a line break in it cannot make a failure look like
        // something that is merely gone.
        let odd = "find: '/b: No such file or directory\nx': Input/output error";
        assert_eq!(Cause::worst(odd), Cause::Trouble);
        assert_eq!(Cause::worst(""), Cause::Unknown);
    }
}

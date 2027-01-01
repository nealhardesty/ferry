//! The messages (ARCHITECTURE §15.3).
//!
//! A connection is for one thing. It begins with [`ToDaemon::Hello`] and
//! the daemon's own; then the caller asks for a command, for the state of
//! every sync, or for the daemon to stop.
//!
//! **`Hello`, `OtherVersion` and `Shutdown` never change their form**, so
//! that a new `ferry` can tell an old daemon to stop.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use crate::state::StatePart;

/// Which messages this build speaks. Raised with every change to them, for
/// the builds between two versions; two versions never talk anyway.
pub const PROTOCOL: u32 = 1;

/// Text that is a secret or may be one: wiped when dropped, and never shown
/// by `{:?}`.
#[derive(Clone, PartialEq, Eq)]
pub struct Hidden(Zeroizing<String>);

impl Hidden {
    /// The text itself.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<String> for Hidden {
    fn from(text: String) -> Self {
        Self(Zeroizing::new(text))
    }
}

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Hidden(…)")
    }
}

impl Serialize for Hidden {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Hidden {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from).map(Self::from)
    }
}

/// Bytes as they are: in JSON, base64. What a command reads may be a
/// password, so they are wiped when dropped and never shown by `{:?}`.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Bytes(pub Zeroizing<Vec<u8>>);

impl From<&[u8]> for Bytes {
    fn from(bytes: &[u8]) -> Self {
        Self(Zeroizing::new(bytes.to_vec()))
    }
}

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bytes({})", self.0.len())
    }
}

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let text = Zeroizing::new(data_encoding::BASE64.encode(&self.0));
        to.serialize_str(&text)
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = Zeroizing::new(String::deserialize(from)?);
        data_encoding::BASE64
            .decode(text.as_bytes())
            .map(|bytes| Self(Zeroizing::new(bytes)))
            // Not the decoder's words: they say where, which helps nobody.
            .map_err(|_| serde::de::Error::custom("not base64"))
    }
}

/// A command to carry out, as it was typed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallRequest {
    /// The words after `ferry`.
    pub args: Vec<String>,
    /// The folder it was typed in. `None` when it has gone, or has a name
    /// that is not text.
    pub folder: Option<String>,
    /// Standard error is a terminal, so progress is worth showing.
    pub terminal: bool,
    /// The variables a command may look at: those called `FERRY_…`, and
    /// the two that say where data is kept. Any of them may be a secret.
    pub variables: BTreeMap<String, Hidden>,
}

/// From `ferry` to the daemon.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToDaemon {
    /// The first message of every connection.
    Hello {
        /// The build: `BuildInfo::summary`.
        version: String,
        /// [`PROTOCOL`].
        protocol: u32,
    },
    /// Carry out a command.
    Run(CallRequest),
    /// The answer to [`FromDaemon::Want`]: what was read, and nothing at
    /// the end of the input.
    Input {
        /// The bytes.
        bytes: Bytes,
        /// Why it could not be read, when it could not.
        failed: Option<String>,
    },
    /// The answer to [`FromDaemon::Ask`].
    Answer {
        /// What was typed.
        text: Option<Hidden>,
        /// Why nobody could be asked, when there is no answer.
        failed: Option<String>,
    },
    /// The answer to [`FromDaemon::Open`].
    Opened {
        /// Whether a browser was started.
        ok: bool,
    },
    /// Ctrl-C: stop the command.
    Stop,
    /// Send the state of every sync, and keep it up to date.
    Watch,
    /// Stop the daemon.
    Shutdown,
}

/// From the daemon to `ferry`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromDaemon {
    /// The answer to a hello of the same version.
    Hello(DaemonInfo),
    /// The answer to a hello of another version. Only `Shutdown` is
    /// listened to after it.
    OtherVersion(DaemonInfo),
    /// The daemon will not do it, and says why. Nothing was started.
    Refused {
        /// Why, in words.
        why: String,
        /// The daemon is stopping: ask again in a moment.
        stopping: bool,
    },
    /// The command begins. Until this arrives nothing has been done, and
    /// the command can safely be given again.
    Started,
    /// Standard output.
    Out {
        /// The bytes.
        bytes: Bytes,
    },
    /// Standard error.
    Err {
        /// The bytes.
        bytes: Bytes,
    },
    /// The command reads standard input. It is never sent unasked: a
    /// command that does not read it must leave it to whoever does.
    Want {
        /// The most bytes to send.
        most: u32,
    },
    /// Ask the person for a secret, without showing what is typed.
    Ask {
        /// The question.
        question: String,
    },
    /// Open an address in the person's browser.
    Open {
        /// The address.
        address: String,
    },
    /// The command ended.
    Exit {
        /// Its exit status.
        status: u8,
    },
    /// A part of the state.
    State(StatePart),
    /// The daemon is stopping. It closes the connection once it has.
    Stopping,
}

/// Which daemon answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonInfo {
    /// The build: `BuildInfo::summary`.
    pub version: String,
    /// Its [`PROTOCOL`].
    pub protocol: u32,
    /// Its process.
    pub pid: u32,
    /// When it started, in Unix milliseconds.
    pub started_ms: i64,
    /// What started it: `run` or `start`.
    pub started_by: String,
    /// The data folder it has open.
    pub data_dir: String,
    /// Where it keeps secrets: `keychain`, `file`, `memory` or `none`.
    pub secrets: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_never_shown_and_goes_there_and_back() {
        let message = ToDaemon::Run(CallRequest {
            args: vec!["ls".into()],
            folder: None,
            terminal: false,
            variables: [("FERRY_VAULT_PASSWORD".into(), "hunter2".to_owned().into())].into(),
        });
        assert!(!format!("{message:?}").contains("hunter2"));
        let input = ToDaemon::Input {
            bytes: b"hunter2\n".as_slice().into(),
            failed: None,
        };
        assert!(!format!("{input:?}").contains("hunter2"));
        let text = serde_json::to_string(&input).unwrap();
        let back: ToDaemon = serde_json::from_str(&text).unwrap();
        let ToDaemon::Input { bytes, .. } = back else {
            panic!("another message");
        };
        assert_eq!(bytes.0.as_slice(), b"hunter2\n");
    }

    /// These three must be read by every later version.
    #[test]
    fn the_messages_that_never_change_have_not() {
        let text = |message: &ToDaemon| serde_json::to_string(message).unwrap();
        assert_eq!(
            text(&ToDaemon::Hello {
                version: "1".into(),
                protocol: 7
            }),
            r#"{"hello":{"version":"1","protocol":7}}"#
        );
        assert_eq!(text(&ToDaemon::Shutdown), r#""shutdown""#);
        let other = FromDaemon::OtherVersion(DaemonInfo {
            version: "1".into(),
            protocol: 7,
            pid: 2,
            started_ms: 3,
            started_by: "run".into(),
            data_dir: "/d".into(),
            secrets: "file".into(),
        });
        assert_eq!(
            serde_json::to_string(&other).unwrap(),
            r#"{"other_version":{"version":"1","protocol":7,"pid":2,"started_ms":3,"started_by":"run","data_dir":"/d","secrets":"file"}}"#
        );
    }
}

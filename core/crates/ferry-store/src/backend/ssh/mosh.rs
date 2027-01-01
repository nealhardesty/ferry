//! What `mosh-server` answers when it is started. Its key is in there, so
//! nothing of the answer is ever shown or put in an error.

use std::fmt;
use std::net::{IpAddr, SocketAddr};

use zeroize::Zeroizing;

use super::quote;

/// What came of starting `mosh-server`.
#[non_exhaustive]
pub enum MoshStart {
    /// It waits for its client.
    Started {
        /// The address this connection reached, and the UDP port it waits at.
        server: SocketAddr,
        /// The key, as it printed it. For one client, once.
        key: Zeroizing<String>,
    },
    /// The computer has none.
    Missing,
    /// It found no UTF-8 locale to run in.
    NoUtf8,
    /// It did not start, for another reason.
    Failed,
}

impl fmt::Debug for MoshStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Started { server, .. } => write!(f, "Started({server})"),
            Self::Missing => f.write_str("Missing"),
            Self::NoUtf8 => f.write_str("NoUtf8"),
            Self::Failed => f.write_str("Failed"),
        }
    }
}

/// Reads the answer: `MOSH CONNECT <port> <key>`, among other lines, which a
/// login message may have put before it.
pub(super) fn read(output: &[u8], at: IpAddr) -> MoshStart {
    let Ok(text) = std::str::from_utf8(output) else {
        return MoshStart::Failed;
    };
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if (words.next(), words.next()) == (Some("MOSH"), Some("CONNECT"))
            && let Some(port) = words.next().and_then(|port| port.parse().ok())
            && let Some(key) = words.next()
        {
            return MoshStart::Started {
                server: SocketAddr::new(at, port),
                key: Zeroizing::new(key.to_owned()),
            };
        }
    }
    if text.contains(quote::NO_MOSH) {
        MoshStart::Missing
    } else if text.contains("UTF-8") {
        MoshStart::NoUtf8
    } else {
        MoshStart::Failed
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_found_among_other_lines_and_its_key_is_not_shown() {
        let at = IpAddr::from([192, 168, 1, 9]);
        let text = b"Welcome!\r\n\r\nMOSH CONNECT 60003 4NeCCgvZFe2RnPgrcU1PQw\r\n\r\nmosh-server";
        let start = read(text, at);
        assert_eq!(format!("{start:?}"), "Started(192.168.1.9:60003)");
        let MoshStart::Started { key, .. } = start else {
            panic!("{start:?}");
        };
        assert_eq!(key.as_str(), "4NeCCgvZFe2RnPgrcU1PQw");
    }

    #[test]
    fn why_it_did_not_start_is_told_apart() {
        let said = |text: &str| format!("{:?}", read(text.as_bytes(), IpAddr::from([1, 1, 1, 1])));
        assert_eq!(said("ferry-no-mosh\n"), "Missing");
        assert_eq!(
            said("mosh-server needs a UTF-8 native locale to run.\n"),
            "NoUtf8"
        );
        assert_eq!(said("Illegal instruction\n"), "Failed");
        assert_eq!(said("MOSH CONNECT x y"), "Failed");
        assert_eq!(said(""), "Failed");
    }
}

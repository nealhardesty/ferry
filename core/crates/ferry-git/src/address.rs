//! A remote's address (SPEC §11.1): `https://`, and nothing secret in it.

use percent_encoding::percent_decode_str;

use crate::error::{Error, Kind, Result};

/// The address of a remote: `https://`, without a user name or token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    url: String,
    host: String,
}

/// An address as somebody gave it, with what was hidden in it apart.
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedAddress {
    /// The address.
    pub address: Address,
    /// The user name and password or token that were in it. They belong
    /// in the secret store.
    pub secret: Option<(String, String)>,
}

impl std::fmt::Debug for ParsedAddress {
    /// Never prints what was hidden in the address.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedAddress")
            .field("address", &self.address)
            .field("secret", &self.secret.as_ref().map(|_| "***"))
            .finish()
    }
}

fn invalid() -> Error {
    Error::new(Kind::Unsupported, "git.remote.invalid")
}

impl Address {
    /// Reads an address somebody typed or a repository holds.
    ///
    /// # Errors
    ///
    /// `Unsupported`: `git.remote.ssh` for an SSH address,
    /// `git.remote.invalid` for anything else that is not `https://`.
    /// `http://` is taken for this device alone (`127.0.0.1`,
    /// `localhost`), where there is no network to listen on.
    pub fn parse(text: &str) -> Result<ParsedAddress> {
        let text = text.trim();
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("ssh://")
            || lower.starts_with("git+ssh://")
            || (!text.contains("://") && text.contains('@') && text.contains(':'))
        {
            return Err(Error::new(Kind::Unsupported, "git.remote.ssh"));
        }
        let (scheme, rest) = match lower.split_once("://") {
            Some((scheme @ ("https" | "http"), _)) => {
                (scheme.to_owned(), &text[scheme.len() + 3..])
            }
            Some(_) => return Err(invalid()),
            // "github.com/owner/name", as people type it.
            None if text.contains('.') && text.contains('/') && !text.starts_with(['/', '.']) => {
                ("https".to_owned(), text)
            }
            None => return Err(invalid()),
        };
        let (authority, path) = match rest.find('/') {
            Some(at) => rest.split_at(at),
            None => (rest, ""),
        };
        let (secret, host) = match authority.rsplit_once('@') {
            Some((secret, host)) => (Some(secret), host),
            None => (None, authority),
        };
        let host = host.to_ascii_lowercase();
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let path = path.trim_end_matches('/');
        let bad = |c: char| c.is_whitespace() || c.is_control() || c == '\\';
        if host.is_empty() || host.contains(bad) || path.is_empty() || path.contains(bad) {
            return Err(invalid());
        }
        let name = host.rsplit_once(':').map_or(host.as_str(), |(name, port)| {
            if port.bytes().all(|b| b.is_ascii_digit()) {
                name
            } else {
                &host
            }
        });
        if scheme == "http" && !matches!(name, "127.0.0.1" | "localhost" | "[::1]") {
            return Err(invalid().saying("http:// would send the token where anyone can read it"));
        }
        let secret = secret.and_then(|secret| {
            let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
            let (user, password) = secret.split_once(':').unwrap_or((secret, ""));
            match (decode(user), decode(password)) {
                (user, password) if password.is_empty() => {
                    // A token alone, as GitHub's own examples have it. A
                    // plain user name is not one.
                    (user.len() >= 20).then(|| ("x-access-token".to_owned(), user))
                }
                both => Some(both),
            }
        });
        Ok(ParsedAddress {
            address: Self {
                url: format!("{scheme}://{host}{path}"),
                host,
            },
            secret,
        })
    }

    /// The address as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// The host, with its port when it has one.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// A folder name for a clone of it.
    #[must_use]
    pub fn folder_name(&self) -> String {
        let last = self.url.rsplit('/').next().unwrap_or_default();
        let name = percent_decode_str(last).decode_utf8_lossy().into_owned();
        let name = name.strip_suffix(".git").unwrap_or(&name);
        let name: String = name
            .chars()
            .filter(|c| !matches!(c, '/' | '\\' | ':' | '\0'))
            .collect();
        match name.trim_matches(['.', ' ']) {
            "" => "repository".to_owned(),
            name => name.to_owned(),
        }
    }

    /// `owner/name`, when it is on GitHub.
    #[must_use]
    pub fn github_name(&self) -> Option<String> {
        if !matches!(self.host.as_str(), "github.com" | "www.github.com") {
            return None;
        }
        let path = self.url.split_once("://")?.1.split_once('/')?.1;
        let path = path.strip_suffix(".git").unwrap_or(path);
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        let (owner, name) = (parts.next()?, parts.next()?);
        parts.next().is_none().then(|| format!("{owner}/{name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_keeps_no_secret() {
        for (text, url, secret) in [
            (
                "https://github.com/ada/notes.git",
                "https://github.com/ada/notes.git",
                None,
            ),
            (
                "https://ada:p%40ss@Git.Example.org:8443/ada/notes/",
                "https://git.example.org:8443/ada/notes",
                Some(("ada", "p@ss")),
            ),
            (
                "https://not_a_real_token_1234567890@github.com/ada/notes",
                "https://github.com/ada/notes",
                Some(("x-access-token", "not_a_real_token_1234567890")),
            ),
            ("https://ada@example.org/x", "https://example.org/x", None),
            ("github.com/ada/notes", "https://github.com/ada/notes", None),
            (
                "http://127.0.0.1:3000/ada/notes",
                "http://127.0.0.1:3000/ada/notes",
                None,
            ),
        ] {
            let parsed = Address::parse(text).unwrap();
            assert_eq!(parsed.address.as_str(), url);
            assert_eq!(
                parsed
                    .secret
                    .as_ref()
                    .map(|(u, p)| (u.as_str(), p.as_str())),
                secret
            );
            assert!(!format!("{parsed:?}").contains("1234567890"));
        }
    }

    #[test]
    fn what_ferry_cannot_use_is_refused_by_name() {
        for (text, code) in [
            ("git@github.com:ada/notes.git", "git.remote.ssh"),
            ("ssh://git@github.com/ada/notes.git", "git.remote.ssh"),
            ("http://example.org/ada/notes", "git.remote.invalid"),
            ("http://localhost.example.org/x", "git.remote.invalid"),
            ("file:///etc/passwd", "git.remote.invalid"),
            ("/srv/notes", "git.remote.invalid"),
            ("https://example.org", "git.remote.invalid"),
            ("https:///x", "git.remote.invalid"),
            ("", "git.remote.invalid"),
            ("ext::sh -c touch% /tmp/x", "git.remote.invalid"),
        ] {
            let error = Address::parse(text).unwrap_err();
            assert_eq!(error.code(), Some(code), "{text}");
        }
    }

    #[test]
    fn names_are_read_from_it() {
        let of = |text: &str| Address::parse(text).unwrap().address;
        assert_eq!(
            of("https://github.com/ada/notes.git").folder_name(),
            "notes"
        );
        assert_eq!(of("https://example.org/a/b%20c").folder_name(), "b c");
        assert_eq!(of("https://example.org/...").folder_name(), "repository");
        assert_eq!(
            of("https://github.com/ada/notes.git")
                .github_name()
                .as_deref(),
            Some("ada/notes")
        );
        assert_eq!(of("https://example.org/ada/notes").github_name(), None);
        assert_eq!(of("https://github.com.example.org/a/b").github_name(), None);
    }
}

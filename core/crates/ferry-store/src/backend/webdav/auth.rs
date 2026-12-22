//! Signing in to a WebDAV server: Basic and Digest (RFC 7617, RFC 7616).
//!
//! The server says which it wants. Nothing is sent until it has asked, so
//! a password never goes to a server that did not ask for one, and a server
//! that offers Digest is never sent the password itself.

use std::fmt::Write as _;

use data_encoding::{BASE64, HEXLOWER};
use md5::Md5;
use sha2::{Digest as _, Sha256};

/// How Ferry signs in to a WebDAV server.
#[derive(Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum DavAuth {
    /// No sign-in: a public or address-restricted server.
    #[default]
    None,
    /// A user name and password, sent as Basic or Digest, whichever the
    /// server asks for (Digest when it offers both).
    Password {
        /// The user name.
        user: String,
        /// The password, or an app password where the service has them.
        password: String,
    },
    /// A bearer token, sent with every request.
    Bearer(String),
}

impl std::fmt::Debug for DavAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Password { user, .. } => {
                write!(f, "Password {{ user: {user:?}, password: <hidden> }}")
            }
            Self::Bearer(_) => f.write_str("Bearer(<hidden>)"),
        }
    }
}

/// The hash a Digest challenge names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Algorithm {
    Md5,
    Md5Sess,
    Sha256,
    Sha256Sess,
}

impl Algorithm {
    fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "md5" => Some(Self::Md5),
            "md5-sess" => Some(Self::Md5Sess),
            "sha-256" => Some(Self::Sha256),
            "sha-256-sess" => Some(Self::Sha256Sess),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Md5Sess => "MD5-sess",
            Self::Sha256 => "SHA-256",
            Self::Sha256Sess => "SHA-256-sess",
        }
    }

    fn is_session(self) -> bool {
        matches!(self, Self::Md5Sess | Self::Sha256Sess)
    }

    fn is_sha256(self) -> bool {
        matches!(self, Self::Sha256 | Self::Sha256Sess)
    }

    fn hash(self, text: &str) -> String {
        if self.is_sha256() {
            HEXLOWER.encode(&Sha256::digest(text.as_bytes()))
        } else {
            HEXLOWER.encode(&Md5::digest(text.as_bytes()))
        }
    }
}

/// One `WWW-Authenticate` challenge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Challenge {
    Basic,
    Digest(DigestChallenge),
}

/// What a Digest challenge carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DigestChallenge {
    pub(super) realm: String,
    pub(super) nonce: String,
    pub(super) opaque: Option<String>,
    pub(super) algorithm: Algorithm,
    /// The server offers `qop=auth`. Without it the 1999 form is used.
    pub(super) qop_auth: bool,
    /// The server says the nonce expired and the password was not wrong.
    pub(super) stale: bool,
}

/// Splits `key=value, key="quoted, value"` into pairs.
fn parameters(text: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some(equals) = rest.find('=') else { break };
        let key = rest[..equals]
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_ascii_lowercase();
        rest = rest[equals + 1..].trim_start();
        let value;
        if let Some(quoted) = rest.strip_prefix('"') {
            let mut out = String::new();
            let mut chars = quoted.char_indices();
            let mut end = quoted.len();
            while let Some((at, c)) = chars.next() {
                match c {
                    '\\' => {
                        if let Some((_, escaped)) = chars.next() {
                            out.push(escaped);
                        }
                    }
                    '"' => {
                        end = at + 1;
                        break;
                    }
                    other => out.push(other),
                }
            }
            value = out;
            rest = quoted.get(end..).unwrap_or_default();
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_owned();
            rest = &rest[end..];
        }
        rest = rest.trim_start().trim_start_matches(',').trim_start();
        pairs.push((key, value));
    }
    pairs
}

/// Reads the challenges in the `WWW-Authenticate` headers of one reply and
/// picks the strongest Ferry can answer: Digest with SHA-256, Digest with
/// MD5, then Basic.
pub(super) fn strongest<'a>(headers: impl Iterator<Item = &'a str>) -> Option<Challenge> {
    let mut best: Option<(u8, Challenge)> = None;
    let mut offer = |rank: u8, challenge: Challenge| {
        if best.as_ref().is_none_or(|(held, _)| rank > *held) {
            best = Some((rank, challenge));
        }
    };
    for header in headers {
        let header = header.trim();
        let (scheme, rest) = header
            .split_once(char::is_whitespace)
            .unwrap_or((header, ""));
        if scheme.eq_ignore_ascii_case("basic") {
            offer(1, Challenge::Basic);
        } else if scheme.eq_ignore_ascii_case("digest") {
            let pairs = parameters(rest);
            let get = |key: &str| {
                pairs
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.clone())
            };
            let algorithm = match get("algorithm") {
                None => Some(Algorithm::Md5),
                Some(name) => Algorithm::parse(&name),
            };
            let qop = get("qop");
            let qop_auth = qop.as_deref().is_some_and(|list| {
                list.split(',')
                    .any(|q| q.trim().eq_ignore_ascii_case("auth"))
            });
            // A challenge Ferry cannot answer is passed over: an unknown
            // hash, or integrity protection of the body alone.
            let (Some(algorithm), Some(nonce)) = (algorithm, get("nonce")) else {
                continue;
            };
            if qop.is_some() && !qop_auth {
                continue;
            }
            let challenge = DigestChallenge {
                realm: get("realm").unwrap_or_default(),
                nonce,
                opaque: get("opaque"),
                algorithm,
                qop_auth,
                stale: get("stale").is_some_and(|stale| stale.eq_ignore_ascii_case("true")),
            };
            offer(
                if algorithm.is_sha256() { 3 } else { 2 },
                Challenge::Digest(challenge),
            );
        }
    }
    best.map(|(_, challenge)| challenge)
}

/// `Basic` credentials (RFC 7617), in UTF-8.
pub(super) fn basic(user: &str, password: &str) -> String {
    format!(
        "Basic {}",
        BASE64.encode(format!("{user}:{password}").as_bytes())
    )
}

fn quoted(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The `Authorization` value answering a Digest challenge for one request.
///
/// `count` is how many requests have used this nonce, this one included;
/// `client_nonce` is fresh randomness chosen once per server nonce.
pub(super) fn digest(
    challenge: &DigestChallenge,
    user: &str,
    password: &str,
    method: &str,
    uri: &str,
    count: u32,
    client_nonce: &str,
) -> String {
    let algorithm = challenge.algorithm;
    let h = |text: &str| algorithm.hash(text);
    let mut a1 = h(&format!("{user}:{}:{password}", challenge.realm));
    if algorithm.is_session() {
        a1 = h(&format!("{a1}:{}:{client_nonce}", challenge.nonce));
    }
    let a2 = h(&format!("{method}:{uri}"));
    let nc = format!("{count:08x}");
    let response = if challenge.qop_auth {
        h(&format!(
            "{a1}:{}:{nc}:{client_nonce}:auth:{a2}",
            challenge.nonce
        ))
    } else {
        h(&format!("{a1}:{}:{a2}", challenge.nonce))
    };
    let mut header = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{response}\", algorithm={}",
        quoted(user),
        quoted(&challenge.realm),
        quoted(&challenge.nonce),
        quoted(uri),
        algorithm.name(),
    );
    if challenge.qop_auth {
        let _ = write!(
            header,
            ", qop=auth, nc={nc}, cnonce=\"{}\"",
            quoted(client_nonce)
        );
    }
    if let Some(opaque) = &challenge.opaque {
        let _ = write!(header, ", opaque=\"{}\"", quoted(opaque));
    }
    header
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn rfc_challenge(algorithm: &str) -> DigestChallenge {
        let header = format!(
            "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm={algorithm}, \
             nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", \
             opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""
        );
        match strongest([header.as_str()].into_iter()).unwrap() {
            Challenge::Digest(challenge) => challenge,
            Challenge::Basic => panic!("not digest"),
        }
    }

    /// The worked example of RFC 7616 §3.9.1, both hashes.
    #[test]
    fn the_examples_in_rfc_7616() {
        let cnonce = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        let sign = |algorithm: &str| {
            digest(
                &rfc_challenge(algorithm),
                "Mufasa",
                "Circle of Life",
                "GET",
                "/dir/index.html",
                1,
                cnonce,
            )
        };
        let md5 = sign("MD5");
        assert!(
            md5.contains("response=\"8ca523f5e9506fed4657c9700eebdbec\""),
            "{md5}"
        );
        assert!(md5.contains("nc=00000001"));
        assert!(md5.contains("qop=auth,"));
        assert!(md5.contains("opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""));
        assert!(md5.contains("uri=\"/dir/index.html\""));
        assert!(
            !md5.contains("Circle of Life"),
            "the password is never sent"
        );
        let sha = sign("SHA-256");
        assert!(
            sha.contains(
                "response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""
            ),
            "{sha}"
        );
        assert!(sha.contains("algorithm=SHA-256"));
    }

    /// The example of RFC 2617 §3.5, which RFC 7616 kept: the 1999 form
    /// with `qop=auth`, and the same server without `qop`.
    #[test]
    fn the_example_in_rfc_2617() {
        let header = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", \
                      nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", \
                      opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";
        let Some(Challenge::Digest(challenge)) = strongest([header].into_iter()) else {
            panic!("not digest");
        };
        assert_eq!(
            challenge.algorithm,
            Algorithm::Md5,
            "MD5 when no algorithm is named"
        );
        let signed = digest(
            &challenge,
            "Mufasa",
            "Circle Of Life",
            "GET",
            "/dir/index.html",
            1,
            "0a4f113b",
        );
        assert!(
            signed.contains("response=\"6629fae49393a05397450978507c4ef1\""),
            "{signed}"
        );

        // RFC 2069 compatibility: no qop at all.
        let old =
            "Digest realm=\"testrealm@host.com\", nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\"";
        let Some(Challenge::Digest(challenge)) = strongest([old].into_iter()) else {
            panic!("not digest");
        };
        assert!(!challenge.qop_auth);
        let signed = digest(
            &challenge,
            "Mufasa",
            "Circle Of Life",
            "GET",
            "/dir/index.html",
            1,
            "x",
        );
        assert!(
            signed.contains("response=\"670fd8c2df070c60b045671b8b24ff02\""),
            "{signed}"
        );
        assert!(!signed.contains("qop="));
        assert!(!signed.contains("cnonce"));
    }

    #[test]
    fn the_strongest_answerable_challenge_is_chosen() {
        let basic = "Basic realm=\"dav\"";
        let md5 = "Digest realm=\"dav\", nonce=\"n1\", qop=\"auth\"";
        let sha = "Digest realm=\"dav\", nonce=\"n2\", qop=\"auth\", algorithm=SHA-256";
        let unknown = "Digest realm=\"dav\", nonce=\"n3\", algorithm=SHA-512-256";
        let body_only = "Digest realm=\"dav\", nonce=\"n4\", qop=\"auth-int\"";
        let pick = |headers: &[&str]| strongest(headers.iter().copied());
        assert_eq!(pick(&[basic]), Some(Challenge::Basic));
        assert!(matches!(pick(&[basic, md5]), Some(Challenge::Digest(c)) if c.nonce == "n1"));
        assert!(matches!(pick(&[md5, sha, basic]), Some(Challenge::Digest(c)) if c.nonce == "n2"));
        assert_eq!(pick(&[unknown, body_only, basic]), Some(Challenge::Basic));
        assert_eq!(pick(&[unknown]), None);
        assert_eq!(pick(&["Negotiate", "NTLM"]), None);
        assert_eq!(pick(&[]), None);
        // Stale is read; so are odd spacing, case and escapes.
        let odd = "DIGEST  Realm=\"a \\\"b\\\", c\" ,NONCE=abc , stale=TRUE,qop=auth";
        let Some(Challenge::Digest(challenge)) = pick(&[odd]) else {
            panic!("not digest");
        };
        assert_eq!(challenge.realm, "a \"b\", c");
        assert_eq!(challenge.nonce, "abc");
        assert!(challenge.stale && challenge.qop_auth);
    }

    #[test]
    fn basic_is_base64_of_user_and_password_in_utf8() {
        // RFC 7617 §2 and §2.1.
        assert_eq!(
            basic("Aladdin", "open sesame"),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(basic("test", "123\u{a3}"), "Basic dGVzdDoxMjPCow==");
    }

    #[test]
    fn nothing_secret_is_in_debug_output() {
        let auth = DavAuth::Password {
            user: "ferry".into(),
            password: "hunter2".into(),
        };
        let text = format!("{auth:?} {:?}", DavAuth::Bearer("tok-123".into()));
        assert!(
            !text.contains("hunter2") && !text.contains("tok-123"),
            "{text}"
        );
        assert!(text.contains("ferry"));
    }
}

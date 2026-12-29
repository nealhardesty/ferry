//! WebDAV (SPEC §8.6, ARCHITECTURE §7.6).
//!
//! A client of Ferry's own on `reqwest`, and not OpenDAL's WebDAV service,
//! because what makes WebDAV usable for sync is exactly what a general
//! client leaves out: Digest sign-in, setting a modified time
//! (`X-OC-Mtime`, `PROPPATCH`), refusing to overwrite on `MOVE` and `COPY`,
//! reading raw properties, and finding out by trial what one particular
//! server does. WebDAV servers differ more than any other kind Ferry talks
//! to, so little is assumed and much is probed ([`WebDavStore::probe`]).
//!
//! # How the verbs are used
//!
//! | Call | Requests |
//! |---|---|
//! | `stat` | `PROPFIND` depth 0 |
//! | `list` | `PROPFIND` depth 1 |
//! | `walk` | `list`, folder by folder: `Depth: infinity` is refused by most servers |
//! | `read` | `PROPFIND` (a `GET` of a folder answers 200 with a web page on some servers), then `GET` with `Range` |
//! | `write` | `PUT` to a temporary name beside the file, then `MOVE` over it |
//! | `create_dir` | `MKCOL`, parents first |
//! | `delete` | `DELETE`, after making sure a folder is empty: WebDAV's `DELETE` takes the whole tree |
//! | `rename` | `MOVE` with `Overwrite: F` |
//! | `copy` | `COPY` with `Overwrite: F` |
//! | `set_modified` | `PROPPATCH` of `lastmodified`, then a check that it took |
//!
//! # Writes
//!
//! A `PUT` straight onto the file leaves half a file behind if the
//! connection drops, on most servers. So by default the body goes to
//! `.~tmp-<random>-<name>` in the same folder and is moved into place
//! when the server has all of it ([`WebDavConfig::with_temp_names`]). That
//! is what lets the store declare [`Ability::AtomicWrites`], and, because
//! `MOVE` with `Overwrite: F` is refused when something is there,
//! [`Ability::WriteIfAbsent`]. A temporary file whose upload died is
//! deleted at once, or in the background if the caller went away.
//!
//! `If-Match` on `PUT` is not relied on: servers exist that ignore it and
//! overwrite (rclone's is one), so [`Ability::WriteIfVersion`] is never
//! declared.

mod auth;
mod xml;

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::{StreamExt, stream};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use reqwest::header::{HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};

use crate::ability::{Abilities, Ability, NameRules};
use crate::backend::net::{self, Redirects, TlsOptions};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp, Version};
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::path::RelPath;
use crate::probe;
use crate::store::{
    ChangeCursor, ChangePage, Precondition, ProbeOutcome, ProbeReport, Store, Usage, WriteOptions,
};

pub use auth::DavAuth;
use auth::{Challenge, DigestChallenge};
use xml::Resource;

/// What begins the name of a file that is still being uploaded.
pub const TEMP_PREFIX: &str = crate::own::TEMP_INFIX;

/// How many times a request the server answered with `423 Locked` is sent
/// again, and the first wait; each later wait is twice the one before.
const LOCKED_RETRIES: u32 = 4;
const LOCKED_WAIT: Duration = Duration::from_millis(40);

/// Everything but the characters RFC 3986 calls unreserved is encoded in a
/// path segment.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Where a WebDAV location is and how to sign in.
#[derive(Clone)]
#[non_exhaustive]
pub struct WebDavConfig {
    /// The folder's address, for example
    /// `https://cloud.example.com/remote.php/dav/files/alice`. It is the
    /// root of the location: nothing above it is touched.
    pub url: String,
    /// The sign-in.
    pub auth: DavAuth,
    /// Certificates to trust beyond the public ones (ARCHITECTURE §7.8).
    pub tls: TlsOptions,
    /// Upload to a temporary name and move it into place. On by default.
    pub temp_names: bool,
}

impl WebDavConfig {
    /// A location at `url` with no sign-in.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            auth: DavAuth::None,
            tls: TlsOptions::default(),
            temp_names: true,
        }
    }

    /// Signs in with a user name and password (Basic or Digest, as the
    /// server asks).
    ///
    /// Over `http://`, Basic sends the password where anyone on the network
    /// can read it. The apps warn before saving such a location (SPEC §8.6).
    #[must_use]
    pub fn with_password(mut self, user: impl Into<String>, password: impl Into<String>) -> Self {
        self.auth = DavAuth::Password {
            user: user.into(),
            password: password.into(),
        };
        self
    }

    /// Signs in with a bearer token.
    #[must_use]
    pub fn with_bearer(mut self, token: impl Into<String>) -> Self {
        self.auth = DavAuth::Bearer(token.into());
        self
    }

    /// Sets the certificate options.
    #[must_use]
    pub fn with_tls(mut self, tls: TlsOptions) -> Self {
        self.tls = tls;
        self
    }

    /// Chooses whether uploads go to a temporary name first. Turning it
    /// off halves the requests of a write and gives up
    /// [`Ability::AtomicWrites`] and [`Ability::WriteIfAbsent`]; it is for
    /// servers where `MOVE` is broken or slow.
    #[must_use]
    pub fn with_temp_names(mut self, on: bool) -> Self {
        self.temp_names = on;
        self
    }
}

impl fmt::Debug for WebDavConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebDavConfig")
            .field("url", &without_userinfo(&self.url))
            .field("auth", &self.auth)
            .field("temp_names", &self.temp_names)
            .finish_non_exhaustive()
    }
}

/// An address with any `user:password@` removed, for messages.
fn without_userinfo(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let authority_end = rest.find('/').unwrap_or(rest.len());
            match rest[..authority_end].rfind('@') {
                Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
                None => url.to_owned(),
            }
        }
        None => url.to_owned(),
    }
}

/// What the store knows about signing in to this server.
enum Session {
    /// Nothing has been asked yet.
    Unknown,
    /// The server asked for Basic.
    Basic,
    /// The server asked for Digest.
    Digest {
        challenge: DigestChallenge,
        client_nonce: String,
        count: u32,
    },
}

struct Core {
    client: reqwest::Client,
    /// `scheme://host[:port]`.
    origin: String,
    /// The path of the location's root: encoded, starting with `/`, with no
    /// trailing slash; empty when the root is the server's root.
    base_path: String,
    /// The same path decoded, to recognise it in a server's `href`.
    base_decoded: String,
    auth: DavAuth,
    session: Mutex<Session>,
    /// Held while missing folders are created, so that two writes from
    /// this store never race to make the same folder: servers built on
    /// Go's WebDAV library answer 423 to whichever loses.
    making_folders: tokio::sync::Mutex<()>,
    temp_names: bool,
    label: String,
}

/// One WebDAV folder.
///
/// Cloning is cheap and shares the connection and the sign-in.
#[derive(Clone)]
pub struct WebDavStore {
    core: Arc<Core>,
    abilities: Abilities,
}

impl fmt::Debug for WebDavStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebDavStore")
            .field("location", &self.core.label)
            .finish()
    }
}

/// A reply whose body has not been read.
struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    response: reqwest::Response,
}

impl Reply {
    async fn text(self, path: &RelPath) -> Result<String> {
        self.response
            .text()
            .await
            .map_err(|error| net::from_reqwest(&error).or_path(path))
    }
}

fn conflict(message: &str, reason: Reason, path: &RelPath) -> Error {
    Error::conflict(message).with_reason(reason).with_path(path)
}

fn refused_ability(what: &str, path: &RelPath) -> Error {
    Error::missing_ability(what).with_path(path)
}

/// Reads a status the store did not expect as a storage error
/// (ARCHITECTURE §5.1).
fn status_error(status: StatusCode, headers: &HeaderMap, path: &RelPath) -> Error {
    let code = status.as_u16();
    let error =
        match code {
            401 => Error::auth("the server did not accept the sign-in"),
            403 => Error::permission("the server refused access"),
            404 | 410 => return Error::not_found_at(path),
            // A lock held by another client: wait, then try again.
            423 => Error::new(ErrorKind::Locked, "the file is locked on the server")
                .with_retryable(true),
            409 | 412 => Error::conflict(format!("the server refused the change (HTTP {code})")),
            // No room. Trying again will not make room.
            507 | 413 => Error::new(ErrorKind::Quota, "the server has no room for this")
                .with_retryable(false),
            429 => {
                let slow = Error::new(ErrorKind::Quota, "the server asked for fewer requests");
                match retry_after(headers) {
                    Some(wait) => slow.with_retry_after(wait),
                    None => slow,
                }
            }
            // A redirect is never followed with a WebDAV verb: the request
            // would be replayed, body and credentials, somewhere unvetted.
            300..=399 => Error::unsupported(
                "the server redirected the request; use the address it redirects to",
            ),
            405 | 501 => Error::unsupported(format!(
                "the server does not support this request here (HTTP {code})"
            )),
            500..=599 => {
                let down = Error::unreachable(format!("the server could not answer (HTTP {code})"));
                match retry_after(headers) {
                    Some(wait) => down.with_retry_after(wait),
                    None => down,
                }
            }
            _ => Error::internal(format!(
                "the server gave an unexpected answer (HTTP {code})"
            )),
        };
    error.with_path(path)
}

/// `Retry-After` in its seconds form.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds: u64 = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds.min(3_600)))
}

/// An ETag as a version tag: the text between the quotes, so that the tag
/// is the same wherever the server quoted it. A weak tag keeps its mark.
fn version_of(etag: &str) -> Version {
    let etag = etag.trim();
    let bare = etag
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(etag);
    Version::new(bare)
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0_u8; bytes];
    if getrandom::fill(&mut buffer).is_err() {
        // No system randomness: the time will do for a name that only has
        // to differ from its neighbours.
        let now = Timestamp::now().as_millis().unsigned_abs();
        for (i, byte) in buffer.iter_mut().enumerate() {
            *byte = (now >> ((i % 8) * 8)) as u8;
        }
    }
    data_encoding::HEXLOWER.encode(&buffer)
}

impl WebDavStore {
    /// Connects to a folder. Nothing is sent until the first call.
    ///
    /// # Errors
    ///
    /// `Unsupported` when the address is not `http://` or `https://`, or
    /// carries a password (which would end up in logs: use
    /// [`WebDavConfig::with_password`]).
    pub fn new(config: WebDavConfig) -> Result<Self> {
        let url = config.url.trim();
        let Some((scheme, rest)) = url.split_once("://") else {
            return Err(Error::unsupported(
                "a WebDAV address starts with https:// or http://",
            ));
        };
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "https" && scheme != "http" {
            return Err(Error::unsupported(
                "a WebDAV address starts with https:// or http://",
            ));
        }
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let (authority, path) = match rest.find('/') {
            Some(slash) => (&rest[..slash], &rest[slash..]),
            None => (rest, ""),
        };
        if authority.is_empty() {
            return Err(Error::unsupported("a WebDAV address names a server"));
        }
        if authority.contains('@') {
            return Err(Error::unsupported(
                "give the user name and password separately, not inside the address",
            ));
        }
        // The path is decoded and encoded again, so that it is in one known
        // form whether it was typed with spaces or pasted with %20.
        let mut encoded = String::new();
        let mut decoded = String::new();
        for segment in path.split('/').filter(|segment| !segment.is_empty()) {
            let Ok(plain) = percent_decode_str(segment).decode_utf8() else {
                return Err(Error::unsupported("the WebDAV address is not valid UTF-8"));
            };
            encoded.push('/');
            encoded.extend(utf8_percent_encode(&plain, SEGMENT));
            decoded.push('/');
            decoded.push_str(&plain);
        }
        let origin = format!("{scheme}://{authority}");
        let client = net::http_client(&config.tls, Redirects::Refuse)?;

        let mut abilities = Abilities::none()
            .with(Ability::Write)
            .with(Ability::ModifiedTimes)
            .with(Ability::VersionTags)
            .with(Ability::Rename)
            .with(Ability::AtomicRename)
            .with(Ability::Copy)
            .with(Ability::EmptyFolders)
            .with(Ability::CaseSensitive)
            .with(Ability::NormalizationSensitive)
            .with(Ability::RangeReads)
            .with_modified_precision_ms(1_000)
            .with_names(NameRules::object_key().with_max_path_bytes(0));
        abilities.set(Ability::AtomicWrites, config.temp_names);
        abilities.set(Ability::WriteIfAbsent, config.temp_names);

        Ok(Self {
            core: Arc::new(Core {
                client,
                label: format!("{origin}{decoded}"),
                origin,
                base_path: encoded,
                base_decoded: decoded,
                auth: config.auth,
                session: Mutex::new(Session::Unknown),
                making_folders: tokio::sync::Mutex::new(()),
                temp_names: config.temp_names,
            }),
            abilities,
        })
    }

    /// This location, declaring what a probe found (ARCHITECTURE §6.3):
    /// every ability the probe tried and found missing is withdrawn, and
    /// the two it can only find by trying, setting a modified time and
    /// reporting usage, are declared when it found them.
    #[must_use]
    pub fn with_probed(&self, report: &ProbeReport) -> Self {
        let mut abilities = self.abilities;
        for check in &report.checks {
            match check.outcome {
                ProbeOutcome::Absent => abilities.set(check.ability, false),
                ProbeOutcome::Present
                    if matches!(check.ability, Ability::SetModified | Ability::Usage) =>
                {
                    abilities.set(check.ability, true);
                }
                _ => {}
            }
        }
        abilities.names = abilities.names.intersect(&report.abilities.names);
        Self {
            core: Arc::clone(&self.core),
            abilities: abilities.coherent(),
        }
    }

    /// This location with one ability declared or withdrawn, for a server
    /// whose behaviour is already known.
    #[must_use]
    pub fn with_ability(&self, ability: Ability, on: bool) -> Self {
        let mut abilities = self.abilities;
        abilities.set(ability, on);
        Self {
            core: Arc::clone(&self.core),
            abilities,
        }
    }

    // ---- addresses ------------------------------------------------------------

    /// The path part of an entry's address, encoded.
    fn uri(&self, path: &RelPath, folder: bool) -> String {
        let mut uri = self.core.base_path.clone();
        for segment in path.segments() {
            uri.push('/');
            uri.extend(utf8_percent_encode(segment, SEGMENT));
        }
        if folder || path.is_root() {
            uri.push('/');
        }
        uri
    }

    fn url(&self, uri: &str) -> String {
        format!("{}{uri}", self.core.origin)
    }

    /// The path an `href` in a server's answer names, if it is inside this
    /// location. The root is the empty path.
    fn path_of(&self, href: &str) -> Option<RelPath> {
        // An href is an absolute path or a whole address.
        let path = match href.split_once("://") {
            Some((_, rest)) => rest.find('/').map_or("", |slash| &rest[slash..]),
            None => href,
        };
        let decoded = percent_decode_str(path).decode_utf8().ok()?;
        let inside = decoded.strip_prefix(self.core.base_decoded.as_str())?;
        if !(inside.is_empty() || inside.starts_with('/')) {
            return None;
        }
        let inside = inside.trim_matches('/');
        if inside.is_empty() {
            Some(RelPath::root())
        } else {
            RelPath::new(inside).ok()
        }
    }

    // ---- requests ---------------------------------------------------------------

    /// The `Authorization` value for one request, if the store knows how
    /// to sign in yet.
    fn authorization(&self, method: &Method, uri: &str) -> Option<String> {
        match &self.core.auth {
            DavAuth::None => None,
            DavAuth::Bearer(token) => Some(format!("Bearer {token}")),
            DavAuth::Password { user, password } => {
                let mut session = self
                    .core
                    .session
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                match &mut *session {
                    Session::Unknown => None,
                    Session::Basic => Some(auth::basic(user, password)),
                    Session::Digest {
                        challenge,
                        client_nonce,
                        count,
                    } => {
                        *count = count.saturating_add(1);
                        Some(auth::digest(
                            challenge,
                            user,
                            password,
                            method.as_str(),
                            uri,
                            *count,
                            client_nonce,
                        ))
                    }
                }
            }
        }
    }

    /// Takes a `401`'s challenge. `true` when the request is worth sending
    /// again: the store had not signed in yet, or its Digest nonce expired.
    fn accept_challenge(&self, headers: &HeaderMap, was_signed: bool) -> bool {
        if !matches!(self.core.auth, DavAuth::Password { .. }) {
            return false;
        }
        let offered = headers
            .get_all(reqwest::header::WWW_AUTHENTICATE)
            .iter()
            .filter_map(|value| value.to_str().ok());
        let Some(challenge) = auth::strongest(offered) else {
            return false;
        };
        let mut session = self
            .core
            .session
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match challenge {
            Challenge::Basic => {
                // Signed with Basic and refused: the password is wrong.
                let again = !was_signed || !matches!(*session, Session::Basic);
                *session = Session::Basic;
                again
            }
            Challenge::Digest(challenge) => {
                let again =
                    !was_signed || challenge.stale || !matches!(*session, Session::Digest { .. });
                *session = Session::Digest {
                    challenge,
                    client_nonce: random_hex(16),
                    count: 0,
                };
                again
            }
        }
    }

    fn build(
        &self,
        method: &Method,
        uri: &str,
        headers: &[(&'static str, String)],
    ) -> (reqwest::RequestBuilder, bool) {
        let mut request = self.core.client.request(method.clone(), self.url(uri));
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let signed = match self.authorization(method, uri) {
            Some(value) => {
                let mut value =
                    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static(""));
                value.set_sensitive(true);
                request = request.header(reqwest::header::AUTHORIZATION, value);
                true
            }
            None => false,
        };
        (request, signed)
    }

    /// Sends a request with no body, or a small one that can be sent again,
    /// signing in on the way if the server asks.
    async fn send(
        &self,
        method: Method,
        uri: &str,
        headers: &[(&'static str, String)],
        body: Option<&str>,
        path: &RelPath,
    ) -> Result<Reply> {
        // Twice at most for a challenge, and once more if a Digest nonce
        // went stale between the two. A 423 is waited out a few times: it
        // is most often the server's own momentary lock around another
        // request on the same folder, gone in milliseconds.
        let mut challenges = 0;
        let mut locked = 0_u32;
        loop {
            let (mut request, signed) = self.build(&method, uri, headers);
            if let Some(body) = body {
                request = request
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/xml; charset=utf-8",
                    )
                    .body(body.to_owned());
            }
            let response = request
                .send()
                .await
                .map_err(|error| net::from_reqwest(&error).or_path(path))?;
            let status = response.status();
            if status == StatusCode::UNAUTHORIZED
                && challenges < 2
                && self.accept_challenge(response.headers(), signed)
            {
                challenges += 1;
                continue;
            }
            if status == StatusCode::LOCKED && locked < LOCKED_RETRIES {
                locked += 1;
                tokio::time::sleep(LOCKED_WAIT * 2_u32.pow(locked - 1)).await;
                continue;
            }
            return Ok(Reply {
                status,
                headers: response.headers().clone(),
                response,
            });
        }
    }

    /// Makes sure the store knows how the server wants it to sign in,
    /// before a request whose body cannot be sent twice.
    async fn sign_in_first(&self) -> Result<()> {
        let unknown = matches!(self.core.auth, DavAuth::Password { .. })
            && matches!(
                *self
                    .core
                    .session
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner),
                Session::Unknown
            );
        if unknown {
            self.propfind(&RelPath::root(), true, 0, xml::PROPFIND_BODY)
                .await?;
        }
        Ok(())
    }

    /// `PROPFIND`. `Ok(None)` when nothing is at the address.
    async fn propfind(
        &self,
        path: &RelPath,
        folder: bool,
        depth: u8,
        body: &str,
    ) -> Result<Option<Vec<Resource>>> {
        let uri = self.uri(path, folder);
        let headers = [("Depth", depth.to_string())];
        let method = Method::from_bytes(b"PROPFIND").map_err(|_| Error::internal("PROPFIND"))?;
        let reply = self.send(method, &uri, &headers, Some(body), path).await?;
        match reply.status.as_u16() {
            207 => Ok(Some(
                xml::multistatus(&reply.text(path).await?).map_err(|e| e.or_path(path))?,
            )),
            404 | 410 => Ok(None),
            // Some servers redirect a folder asked for without its slash.
            301 | 302 | 307 | 308 if !folder => {
                Box::pin(self.propfind(path, true, depth, body)).await
            }
            // A plain 200 to PROPFIND is a web server that is not WebDAV.
            200 => Err(
                Error::unsupported("the server at this address does not speak WebDAV")
                    .with_path(path),
            ),
            _ => Err(status_error(reply.status, &reply.headers, path)),
        }
    }

    fn entry_of(path: RelPath, resource: &Resource) -> Entry {
        if resource.is_collection {
            Entry::folder(path)
        } else {
            Entry::file(path, resource.size.unwrap_or(0))
                .with_modified(resource.modified)
                .with_version(resource.etag.as_deref().map(version_of))
        }
    }

    /// `stat`, with "nothing there" as `None`.
    async fn find(&self, path: &RelPath) -> Result<Option<Entry>> {
        let Some(resources) = self.propfind(path, false, 0, xml::PROPFIND_BODY).await? else {
            return Ok(None);
        };
        // The answer to a depth-0 request is the one resource asked about.
        Ok(resources
            .first()
            .map(|resource| Self::entry_of(path.clone(), resource)))
    }

    /// Makes sure the folder a new entry goes into exists, creating it and
    /// any missing folders above it.
    ///
    /// # Errors
    ///
    /// `Conflict`/`NotAFolder` when something in the way is a file.
    async fn ensure_parent(&self, path: &RelPath) -> Result<()> {
        let _one_at_a_time = self.core.making_folders.lock().await;
        let mut missing = Vec::new();
        let mut parent = path.parent();
        while let Some(folder) = parent {
            if folder.is_root() {
                break;
            }
            match self.find(&folder).await? {
                Some(entry) if entry.is_folder() => break,
                Some(_) => {
                    return Err(conflict(
                        "a file is where a folder is needed",
                        Reason::NotAFolder,
                        &folder,
                    ));
                }
                None => {
                    parent = folder.parent();
                    missing.push(folder);
                }
            }
        }
        for folder in missing.iter().rev() {
            self.mkcol(folder).await?;
        }
        Ok(())
    }

    async fn mkcol(&self, path: &RelPath) -> Result<()> {
        let method = Method::from_bytes(b"MKCOL").map_err(|_| Error::internal("MKCOL"))?;
        let reply = self
            .send(method, &self.uri(path, true), &[], None, path)
            .await?;
        match reply.status.as_u16() {
            200..=299 => Ok(()),
            // Already there: another writer made it first. Fine, if it is
            // a folder.
            405 => match self.find(path).await? {
                Some(entry) if entry.is_folder() => Ok(()),
                Some(_) => Err(conflict(
                    "a file is there, not a folder",
                    Reason::NotAFolder,
                    path,
                )),
                None => Err(status_error(reply.status, &reply.headers, path)),
            },
            _ => Err(status_error(reply.status, &reply.headers, path)),
        }
    }

    /// `MOVE` or `COPY` of one entry to another address.
    async fn transfer(
        &self,
        verb: &'static [u8],
        from_uri: &str,
        to_uri: &str,
        overwrite: bool,
        path: &RelPath,
    ) -> Result<StatusCode> {
        let method = Method::from_bytes(verb).map_err(|_| Error::internal("verb"))?;
        let headers = [
            ("Destination", self.url(to_uri)),
            ("Overwrite", if overwrite { "T" } else { "F" }.to_owned()),
            ("Depth", "infinity".to_owned()),
        ];
        let reply = self.send(method, from_uri, &headers, None, path).await?;
        Ok(reply.status).and_then(|status| {
            if status.is_success() || status == StatusCode::PRECONDITION_FAILED {
                Ok(status)
            } else {
                Err(status_error(status, &reply.headers, path))
            }
        })
    }

    async fn delete_uri(&self, uri: &str, path: &RelPath) -> Result<()> {
        let reply = self.send(Method::DELETE, uri, &[], None, path).await?;
        if reply.status.is_success() {
            Ok(())
        } else {
            Err(status_error(reply.status, &reply.headers, path))
        }
    }

    /// Sets a modified time with `PROPPATCH` and reports whether the server
    /// now shows it.
    async fn patch_modified(&self, uri: &str, path: &RelPath, time: Timestamp) -> Result<bool> {
        let seconds = time.as_millis().div_euclid(1_000);
        let method = Method::from_bytes(b"PROPPATCH").map_err(|_| Error::internal("PROPPATCH"))?;
        let body = xml::proppatch_mtime(seconds);
        let reply = self.send(method, uri, &[], Some(&body), path).await?;
        match reply.status.as_u16() {
            // 207 may still carry a refusal inside; the caller looks.
            200..=299 => Ok(true),
            401 => Err(status_error(reply.status, &reply.headers, path)),
            500..=599 if reply.status.as_u16() != 501 => {
                Err(status_error(reply.status, &reply.headers, path))
            }
            _ => Ok(false),
        }
    }

    /// The modified time the server shows at an address.
    async fn shown_modified(&self, uri: &str, path: &RelPath) -> Result<Option<Timestamp>> {
        let headers = [("Depth", "0".to_owned())];
        let method = Method::from_bytes(b"PROPFIND").map_err(|_| Error::internal("PROPFIND"))?;
        let reply = self
            .send(method, uri, &headers, Some(xml::PROPFIND_BODY), path)
            .await?;
        if reply.status.as_u16() != 207 {
            return Err(status_error(reply.status, &reply.headers, path));
        }
        let resources = xml::multistatus(&reply.text(path).await?).map_err(|e| e.or_path(path))?;
        Ok(resources.first().and_then(|resource| resource.modified))
    }

    /// Makes the file at `uri` carry `time`, by whichever way this server
    /// has, and fails with `Unsupported` if it has none.
    async fn apply_modified(
        &self,
        uri: &str,
        path: &RelPath,
        time: Timestamp,
        accepted_on_put: bool,
    ) -> Result<()> {
        let wanted = Timestamp::from_secs(time.as_millis().div_euclid(1_000));
        if accepted_on_put {
            return Ok(());
        }
        if self.shown_modified(uri, path).await? == Some(wanted) {
            return Ok(());
        }
        if self.patch_modified(uri, path, time).await?
            && self.shown_modified(uri, path).await? == Some(wanted)
        {
            return Ok(());
        }
        Err(refused_ability("set a modified time", path))
    }

    /// `PUT` of a body that can be sent once.
    async fn put(
        &self,
        uri: &str,
        path: &RelPath,
        body: Body,
        options: &WriteOptions,
    ) -> Result<Reply> {
        let mut headers: Vec<(&'static str, String)> = Vec::new();
        if let Some(time) = options.modified {
            // ownCloud's header, which Nextcloud and rclone also honour.
            headers.push(("X-OC-Mtime", time.as_millis().div_euclid(1_000).to_string()));
        }
        let expected = options.expected_size.or_else(|| body.size());
        let (mut request, _) = self.build(&Method::PUT, uri, &headers);
        if let Some(size) = expected {
            // With a length the server can refuse an oversized file before
            // receiving it, and servers that cannot take a chunked upload
            // are not asked to.
            request = request.header(reqwest::header::CONTENT_LENGTH, size);
        }
        let counted = counted(body.into_stream(), options.expected_size, path.clone());
        let response = request
            .body(reqwest::Body::wrap_stream(counted))
            .send()
            .await
            .map_err(|error| net::from_reqwest(&error).or_path(path))?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            // The body is gone; the challenge is kept for the next attempt.
            let stale = self.accept_challenge(response.headers(), true);
            return Err(if stale {
                Error::unreachable("the sign-in expired during the upload").with_path(path)
            } else {
                status_error(status, response.headers(), path)
            });
        }
        if !status.is_success() {
            return Err(match status.as_u16() {
                // The folder is missing or is a file: the caller checked,
                // so someone changed it meanwhile.
                409 | 404 => conflict(
                    "the folder for this file is not there",
                    Reason::NotAFolder,
                    path,
                ),
                _ => status_error(status, response.headers(), path),
            });
        }
        Ok(Reply {
            status,
            headers: response.headers().clone(),
            response,
        })
    }
}

/// Passes a body through, failing it when it is not the size promised.
fn counted(
    inner: ByteStream,
    expected: Option<u64>,
    path: RelPath,
) -> impl futures_core::Stream<Item = Result<Bytes>> + Send + 'static {
    stream::unfold((inner, 0_u64, false), move |(mut inner, written, done)| {
        let path = path.clone();
        async move {
            if done {
                return None;
            }
            let mismatch = |written: u64, more: bool| {
                let got = if more {
                    format!("at least {written}")
                } else {
                    written.to_string()
                };
                Error::corrupt(format!(
                    "{} bytes were promised and {got} arrived",
                    expected.unwrap_or_default()
                ))
                .with_reason(Reason::SizeMismatch)
                .with_path(&path)
            };
            match inner.next().await {
                Some(Ok(chunk)) => {
                    let written = written.saturating_add(chunk.len() as u64);
                    if expected.is_some_and(|expected| written > expected) {
                        Some((Err(mismatch(written, true)), (inner, written, true)))
                    } else {
                        Some((Ok(chunk), (inner, written, false)))
                    }
                }
                Some(Err(error)) => Some((Err(error.or_path(&path)), (inner, written, true))),
                None if expected.is_some_and(|expected| written != expected) => {
                    Some((Err(mismatch(written, false)), (inner, written, true)))
                }
                None => None,
            }
        }
    })
}

/// A temporary upload, deleted unless it was moved into place.
struct Temp {
    store: WebDavStore,
    uri: Option<String>,
    path: RelPath,
}

impl Temp {
    fn kept(&mut self) {
        self.uri = None;
    }

    async fn discard(&mut self) {
        if let Some(uri) = self.uri.take() {
            let _ = self.store.delete_uri(&uri, &self.path).await;
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if let Some(uri) = self.uri.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let (store, path) = (self.store.clone(), self.path.clone());
            runtime.spawn(async move {
                let _ = store.delete_uri(&uri, &path).await;
            });
        }
    }
}

/// Cuts a whole-file stream down to a range, for a server that ignored
/// `Range` and sent everything.
fn sliced(inner: ByteStream, skip: u64, take: Option<u64>) -> ByteStream {
    Box::pin(stream::unfold(
        (inner, skip, take, false),
        |(mut inner, mut skip, mut take, done)| async move {
            if done || take == Some(0) {
                return None;
            }
            loop {
                match inner.next().await {
                    None => return None,
                    Some(Err(error)) => return Some((Err(error), (inner, skip, take, true))),
                    Some(Ok(mut chunk)) => {
                        let length = chunk.len() as u64;
                        if skip >= length {
                            skip -= length;
                            continue;
                        }
                        // Below the chunk's length, which fits in memory.
                        let _ = chunk.split_to(skip as usize);
                        skip = 0;
                        if let Some(left) = take {
                            if (chunk.len() as u64) > left {
                                chunk.truncate(left as usize);
                            }
                            take = Some(left - chunk.len() as u64);
                        }
                        return Some((Ok(chunk), (inner, skip, take, false)));
                    }
                }
            }
        },
    ))
}

#[async_trait]
impl Store for WebDavStore {
    fn abilities(&self) -> Abilities {
        self.abilities
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let resources = match self.propfind(dir, true, 1, xml::PROPFIND_BODY).await {
            Ok(Some(resources)) => resources,
            // Asked for with a slash, a file answers 404 or 405 on some
            // servers. Ask what is really there.
            Ok(None) | Err(_) if !dir.is_root() => match self.find(dir).await? {
                Some(entry) if entry.is_folder() => Vec::new(),
                Some(_) => {
                    return Err(conflict(
                        "a file is there, not a folder",
                        Reason::NotAFolder,
                        dir,
                    ));
                }
                None => return Err(Error::not_found_at(dir)),
            },
            Ok(None) => return Err(Error::not_found_at(dir)),
            Err(error) => return Err(error),
        };
        let mut entries = Vec::with_capacity(resources.len());
        for resource in &resources {
            let Some(path) = self.path_of(&resource.href) else {
                continue;
            };
            if path == *dir {
                if !resource.is_collection {
                    return Err(conflict(
                        "a file is there, not a folder",
                        Reason::NotAFolder,
                        dir,
                    ));
                }
                continue;
            }
            // Only what is directly inside, and never an upload in flight.
            if path.parent().as_ref() != Some(dir) || path.name().starts_with(TEMP_PREFIX) {
                continue;
            }
            entries.push(Ok(Self::entry_of(path, resource)));
        }
        Ok(Box::pin(stream::iter(entries)))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        crate::walk_by_listing(Arc::new(self.clone()), dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.find(path)
            .await?
            .ok_or_else(|| Error::not_found_at(path))
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        // A GET of a folder answers 200 with a web page on some servers, so
        // what is there is asked first. The size also settles a range.
        let entry = self.stat(path).await?;
        if entry.is_folder() {
            return Err(conflict(
                "a folder is there, not a file",
                Reason::IsAFolder,
                path,
            ));
        }
        let size = entry.size.unwrap_or(0);
        let mut headers = Vec::new();
        let mut window = None;
        if let Some(range) = range {
            let (start, end) = range.clamp(size);
            if start >= end {
                return Ok(Box::pin(stream::empty()));
            }
            headers.push(("Range", format!("bytes={start}-{}", end - 1)));
            window = Some((start, end - start));
        }
        let reply = self
            .send(Method::GET, &self.uri(path, false), &headers, None, path)
            .await?;
        let at = path.clone();
        let body =
            |response: reqwest::Response| -> ByteStream {
                Box::pin(response.bytes_stream().map(move |chunk| {
                    chunk.map_err(|error| net::from_reqwest(&error).or_path(&at))
                }))
            };
        match (reply.status.as_u16(), window) {
            (206, _) | (200, None) => Ok(body(reply.response)),
            // The server ignored the range and sent the whole file.
            (200, Some((offset, length))) => Ok(sliced(body(reply.response), offset, Some(length))),
            (416, _) => Ok(Box::pin(stream::empty())),
            _ => Err(status_error(reply.status, &reply.headers, path)),
        }
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        if path.is_root() {
            return Err(conflict("the root is a folder", Reason::IsAFolder, path));
        }
        if options.modified.is_some() && !self.abilities.has(Ability::SetModified) {
            return Err(refused_ability("set a modified time", path));
        }
        let if_absent = match &options.precondition {
            Precondition::None => false,
            Precondition::Absent if self.abilities.has(Ability::WriteIfAbsent) => true,
            Precondition::Absent => {
                return Err(refused_ability("write only when nothing is there", path));
            }
            Precondition::Version(_) => {
                return Err(refused_ability("write only over a known version", path));
            }
        };
        match self.find(path).await? {
            Some(entry) if entry.is_folder() => {
                return Err(conflict(
                    "a folder is there, not a file",
                    Reason::IsAFolder,
                    path,
                ));
            }
            Some(_) if if_absent => {
                return Err(conflict(
                    "a file is already there",
                    Reason::AlreadyExists,
                    path,
                ));
            }
            Some(_) => {}
            None => self.ensure_parent(path).await?,
        }
        self.sign_in_first().await?;
        let final_uri = self.uri(path, false);

        if !self.core.temp_names {
            let written = self.put(&final_uri, path, body, &options).await;
            let reply = match written {
                Ok(reply) => reply,
                Err(error) => {
                    // Whatever part arrived is not the file. Best effort:
                    // this mode does not promise atomic writes.
                    if error.kind() != ErrorKind::Auth {
                        let _ = self.delete_uri(&final_uri, path).await;
                    }
                    return Err(error);
                }
            };
            if let Some(time) = options.modified {
                let accepted = mtime_accepted(&reply.headers);
                self.apply_modified(&final_uri, path, time, accepted)
                    .await?;
            }
            return self.stat(path).await;
        }

        let parent = path.parent().unwrap_or_else(RelPath::root);
        let mut temp_uri = self.uri(&parent, true);
        // The name is kept short and recognisable; the random part alone
        // makes it unique.
        let stem: String = path.name().chars().take(40).collect();
        let temp_name = format!("{TEMP_PREFIX}{}-{stem}", random_hex(8));
        temp_uri.extend(utf8_percent_encode(&temp_name, SEGMENT));
        let mut temp = Temp {
            store: self.clone(),
            uri: Some(temp_uri.clone()),
            path: path.clone(),
        };
        let reply = match self.put(&temp_uri, path, body, &options).await {
            Ok(reply) => reply,
            Err(error) => {
                temp.discard().await;
                return Err(error);
            }
        };
        if let Some(time) = options.modified {
            let accepted = mtime_accepted(&reply.headers);
            if let Err(error) = self.apply_modified(&temp_uri, path, time, accepted).await {
                temp.discard().await;
                return Err(error);
            }
        }
        // The one step in which the new content appears.
        match self
            .transfer(b"MOVE", &temp_uri, &final_uri, !if_absent, path)
            .await
        {
            Ok(status) if status == StatusCode::PRECONDITION_FAILED => {
                temp.discard().await;
                Err(conflict(
                    "a file is already there",
                    Reason::AlreadyExists,
                    path,
                ))
            }
            Ok(_) => {
                temp.kept();
                self.stat(path).await
            }
            Err(error) => {
                temp.discard().await;
                Err(error)
            }
        }
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Ok(());
        }
        match self.find(path).await? {
            Some(entry) if entry.is_folder() => Ok(()),
            Some(_) => Err(conflict(
                "a file is there, not a folder",
                Reason::NotAFolder,
                path,
            )),
            None => {
                self.ensure_parent(path).await?;
                self.mkcol(path).await
            }
        }
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Err(Error::unsupported("the root cannot be deleted").with_path(path));
        }
        let entry = self.stat(path).await?;
        if entry.is_folder() {
            // WebDAV's DELETE removes a folder and everything in it. The
            // contract's delete does not, so the folder is looked into
            // first. (Uploads in flight count: they are someone's data.)
            let inside = self
                .propfind(path, true, 1, xml::PROPFIND_BODY)
                .await?
                .unwrap_or_default();
            let occupied = inside
                .iter()
                .filter_map(|resource| self.path_of(&resource.href))
                .any(|found| found != *path);
            if occupied {
                return Err(conflict(
                    "the folder is not empty",
                    Reason::FolderNotEmpty,
                    path,
                ));
            }
        }
        self.delete_uri(&self.uri(path, entry.is_folder()), path)
            .await
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if from.is_root() || to.is_root() {
            return Err(Error::unsupported("the root cannot be renamed").with_path(from));
        }
        if to != from && to.starts_with(from) {
            return Err(Error::unsupported("a folder cannot be moved into itself").with_path(to));
        }
        let source = self.stat(from).await?;
        if from == to {
            return Ok(source);
        }
        if self.find(to).await?.is_some() {
            return Err(conflict(
                "the destination already exists",
                Reason::AlreadyExists,
                to,
            ));
        }
        self.ensure_parent(to).await?;
        let folder = source.is_folder();
        let status = self
            .transfer(
                b"MOVE",
                &self.uri(from, folder),
                &self.uri(to, folder),
                false,
                from,
            )
            .await?;
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(conflict(
                "the destination already exists",
                Reason::AlreadyExists,
                to,
            ));
        }
        self.stat(to).await
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let source = self.stat(from).await?;
        if source.is_folder() {
            return Err(conflict(
                "a folder cannot be copied",
                Reason::IsAFolder,
                from,
            ));
        }
        if to.is_root() || self.find(to).await?.is_some() {
            return Err(conflict(
                "the destination already exists",
                Reason::AlreadyExists,
                to,
            ));
        }
        self.ensure_parent(to).await?;
        let status = self
            .transfer(
                b"COPY",
                &self.uri(from, false),
                &self.uri(to, false),
                false,
                from,
            )
            .await?;
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(conflict(
                "the destination already exists",
                Reason::AlreadyExists,
                to,
            ));
        }
        self.stat(to).await
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        if !self.abilities.has(Ability::SetModified) {
            return Err(refused_ability("set a modified time", path));
        }
        let entry = self.stat(path).await?;
        let uri = self.uri(path, entry.is_folder());
        if !self.patch_modified(&uri, path, time).await? {
            return Err(refused_ability("set a modified time", path));
        }
        let after = self.stat(path).await?;
        let wanted = Timestamp::from_secs(time.as_millis().div_euclid(1_000));
        if after.is_file() && after.modified != Some(wanted) {
            // The server said yes and did nothing: it cannot.
            return Err(refused_ability("set a modified time", path));
        }
        Ok(after)
    }

    async fn changes(&self, _cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        Err(Error::missing_ability("report changes"))
    }

    async fn usage(&self) -> Result<Usage> {
        if !self.abilities.has(Ability::Usage) {
            return Err(Error::missing_ability("report usage"));
        }
        let root = RelPath::root();
        let found = self.propfind(&root, true, 0, xml::QUOTA_BODY).await?;
        let resource = found.and_then(|resources| resources.into_iter().next());
        let (used, available) = resource
            .map(|resource| (resource.quota_used, resource.quota_available))
            .unwrap_or_default();
        if used.is_none() && available.is_none() {
            return Err(Error::missing_ability("report usage"));
        }
        let total = used
            .zip(available)
            .map(|(used, free)| used.saturating_add(free));
        Ok(Usage::new(used, available, total))
    }

    /// The generic probe, run with the two abilities that can only be
    /// found by trying, a settable modified time and usage, switched on.
    /// Declare what it finds with [`WebDavStore::with_probed`].
    async fn probe(&self) -> Result<ProbeReport> {
        let trial = self
            .with_ability(Ability::SetModified, true)
            .with_ability(Ability::Usage, true);
        let mut report = probe::run(&trial).await?;
        for check in &mut report.checks {
            check.declared = self.abilities.has(check.ability);
        }
        Ok(report)
    }
}

/// Whether the server said it took the `X-OC-Mtime` of a `PUT`.
fn mtime_accepted(headers: &HeaderMap) -> bool {
    headers
        .get("x-oc-mtime")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("accepted"))
}

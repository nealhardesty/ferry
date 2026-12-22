//! Uploads (SPEC §8.5): one request for a small file, a resumable session
//! in pieces for a large one.
//!
//! Three things shape this module.
//!
//! **Bytes go out as they come in.** The timeout layer measures progress by
//! how often a write asks its body for more (ARCHITECTURE §6.4). If a piece
//! were read whole and then sent, a slow connection would look stalled for
//! as long as the piece took to send. So a request's body is fed from the
//! source *while* it is being sent, and a copy of what has gone out is kept
//! only until Drive confirms it.
//!
//! **An interrupted piece is resumed, not restarted.** When a piece fails
//! part-way, Drive is asked how much it holds and sending continues from
//! there, out of the kept copy. A file of a gigabyte does not start again
//! because one piece was cut off. Only when the session itself is gone does
//! the error go up, for the retry layer to start the write afresh.
//!
//! **Nothing appears unless it is whole and right.** Drive creates the file
//! only when the last byte arrives, so the last piece is held back until
//! the source is known to have ended exactly where it said it would
//! (`Corrupt`/`SizeMismatch` otherwise), and what Drive stored is compared
//! with an MD5 taken on the way out.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{StreamExt, stream};
use md5::{Digest, Md5};
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, HeaderName};
use reqwest::{Method, RequestBuilder, Response, Url};
use tokio::sync::mpsc;

use super::api::{FILE_FIELDS, FileResource};
use super::fault;
use super::http::{Call, DriveConnection, failure, read_json};
use super::mime;
use crate::body::{Body, ByteStream};
use crate::error::{Error, Reason, Result};

/// Drive's unit for pieces of a resumable upload: every piece but the last
/// is a multiple of this.
pub(crate) const PIECE_UNIT: u64 = 256 * 1024;

/// How much is taken from the source at a time.
const BITE: u64 = 64 * 1024;

/// How uploads are cut up (SPEC §8.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadSettings {
    /// Files up to this size go in one request; larger ones use a
    /// resumable session. Google's limit for a single request is 5 MB.
    pub single_request_limit: u64,
    /// The size of each piece of a resumable upload. Rounded up to a
    /// multiple of 256 KiB, as Drive requires.
    pub piece_size: u64,
    /// How many times in a row a piece may fail and be resumed before the
    /// failure is passed on.
    pub resume_attempts: u32,
    /// The wait before the first resume; doubled each time after.
    pub resume_delay: Duration,
}

impl Default for UploadSettings {
    /// SPEC §8.5: resumable above 5 MB, in 8 MiB pieces.
    fn default() -> Self {
        Self {
            single_request_limit: 5_000_000,
            piece_size: 8 * 1024 * 1024,
            resume_attempts: 3,
            resume_delay: Duration::from_millis(500),
        }
    }
}

impl UploadSettings {
    fn piece(&self) -> u64 {
        self.piece_size.max(1).div_ceil(PIECE_UNIT) * PIECE_UNIT
    }
}

/// What an upload makes or replaces.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    /// The file whose content is replaced, or `None` to create one.
    pub(crate) existing: Option<String>,
    /// The metadata to send with it.
    pub(crate) metadata: serde_json::Value,
    /// The media type of the bytes.
    pub(crate) media_type: &'static str,
}

/// The body of a write, read in bites, with an MD5 of everything taken.
struct Source {
    stream: ByteStream,
    /// A bite read from the stream and not yet handed on.
    carry: Option<Bytes>,
    taken: u64,
    digest: Md5,
    ended: bool,
}

impl Source {
    fn new(body: Body) -> Self {
        Self {
            stream: body.into_stream(),
            carry: None,
            taken: 0,
            digest: Md5::new(),
            ended: false,
        }
    }

    /// Makes sure a bite is waiting, unless the source has ended. Returns
    /// whether one is.
    async fn fill(&mut self) -> Result<bool> {
        while self.carry.is_none() && !self.ended {
            match self.stream.next().await {
                Some(Ok(bite)) if bite.is_empty() => {}
                Some(Ok(bite)) => self.carry = Some(bite),
                Some(Err(error)) => return Err(error),
                None => self.ended = true,
            }
        }
        Ok(self.carry.is_some())
    }

    /// Up to `max` bytes, or `None` at the end.
    async fn take(&mut self, max: u64) -> Result<Option<Bytes>> {
        if !self.fill().await? {
            return Ok(None);
        }
        let Some(mut bite) = self.carry.take() else {
            return Ok(None);
        };
        let max = usize::try_from(max).unwrap_or(usize::MAX).max(1);
        if bite.len() > max {
            self.carry = Some(bite.split_off(max));
        }
        self.digest.update(&bite);
        self.taken += bite.len() as u64;
        Ok(Some(bite))
    }

    /// Whether the source has nothing more.
    async fn at_end(&mut self) -> Result<bool> {
        Ok(!self.fill().await?)
    }
}

/// The bytes taken from the source that Drive has not yet confirmed.
#[derive(Default)]
struct Window {
    /// The offset in the file of the first byte held.
    start: u64,
    bites: VecDeque<Bytes>,
    len: u64,
}

impl Window {
    fn end(&self) -> u64 {
        self.start + self.len
    }

    fn push(&mut self, bite: Bytes) {
        self.len += bite.len() as u64;
        self.bites.push_back(bite);
    }

    /// Lets go of everything before `offset`.
    fn discard_to(&mut self, offset: u64) {
        while let Some(first) = self.bites.front_mut() {
            let size = first.len() as u64;
            if self.start + size <= offset {
                self.start += size;
                self.len -= size;
                self.bites.pop_front();
            } else if self.start < offset {
                let cut = offset - self.start;
                let _ = first.split_to(usize::try_from(cut).unwrap_or(usize::MAX));
                self.start += cut;
                self.len -= cut;
                break;
            } else {
                break;
            }
        }
        if self.bites.is_empty() && self.start < offset {
            self.start = offset;
        }
    }

    /// The held bytes in `from..to`.
    fn slice(&self, from: u64, to: u64) -> Vec<Bytes> {
        let mut out = Vec::new();
        let mut at = self.start;
        for bite in &self.bites {
            let next = at + bite.len() as u64;
            if next > from && at < to {
                let lo = usize::try_from(from.saturating_sub(at)).unwrap_or(0);
                let hi = usize::try_from(to.min(next) - at).unwrap_or(bite.len());
                out.push(bite.slice(lo..hi));
            }
            at = next;
        }
        out
    }
}

/// What one request's body is made of, in order.
struct Parts {
    prefix: Bytes,
    /// Bytes already taken from the source, sent again.
    replay: Vec<Bytes>,
    /// How many more bytes to take from the source.
    fresh: u64,
    /// Hold the last bytes back until the source is seen to end here.
    ends_here: bool,
    suffix: Bytes,
}

/// How a streamed request ended, when the source did not fail.
enum Sent {
    Answer(Response),
    /// The request did not complete. Worth resuming.
    Lost(Error),
}

fn size_mismatch(what: &str) -> Error {
    Error::corrupt(format!("the content to upload {what}")).with_reason(Reason::SizeMismatch)
}

/// Feeds a request's body. Returns early, without error, when the request
/// has stopped listening.
async fn feed(
    tx: mpsc::Sender<std::io::Result<Bytes>>,
    parts: Parts,
    source: &mut Source,
    mut window: Option<&mut Window>,
) -> Result<()> {
    macro_rules! push {
        ($bytes:expr) => {
            if tx.send(Ok($bytes)).await.is_err() {
                return Ok(());
            }
        };
    }
    if parts.ends_here && parts.fresh == 0 && !source.at_end().await? {
        return Err(size_mismatch("is longer than was said"));
    }
    if !parts.prefix.is_empty() {
        push!(parts.prefix);
    }
    for bite in parts.replay {
        push!(bite);
    }
    let mut left = parts.fresh;
    let mut held = None;
    while left > 0 {
        let Some(bite) = source.take(left.min(BITE)).await? else {
            return Err(size_mismatch("is shorter than was said"));
        };
        left -= bite.len() as u64;
        if let Some(window) = window.as_deref_mut() {
            window.push(bite.clone());
        }
        if left == 0 && parts.ends_here {
            held = Some(bite);
        } else {
            push!(bite);
        }
    }
    if let Some(last) = held {
        // The file comes into being when these bytes arrive, so first be
        // sure nothing follows them.
        if !source.at_end().await? {
            return Err(size_mismatch("is longer than was said"));
        }
        push!(last);
    }
    if !parts.suffix.is_empty() {
        push!(parts.suffix);
    }
    Ok(())
}

/// Sends a request whose body is taken from the source as it goes.
///
/// # Errors
///
/// Only the source's own failure, or a size that is not what was said. The
/// request is dropped, unfinished, so Drive makes nothing of it.
async fn send_streamed(
    request: RequestBuilder,
    parts: Parts,
    source: &mut Source,
    window: Option<&mut Window>,
) -> Result<Sent> {
    let (tx, rx) = mpsc::channel::<std::io::Result<Bytes>>(4);
    let body = reqwest::Body::wrap_stream(stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    }));
    let sending = request.body(body).send();
    let feeding = feed(tx, parts, source, window);
    tokio::pin!(sending);
    tokio::pin!(feeding);
    let mut fed = false;
    loop {
        tokio::select! {
            biased;
            answer = &mut sending => {
                return Ok(match answer {
                    Ok(response) => Sent::Answer(response),
                    Err(error) => Sent::Lost(fault::transport(error)),
                });
            }
            result = &mut feeding, if !fed => {
                result?;
                fed = true;
            }
        }
    }
}

/// Uploads `body` as `target` and returns the file Drive made of it.
pub(crate) async fn upload(
    connection: &DriveConnection,
    settings: &UploadSettings,
    target: &Target,
    body: Body,
    declared: Option<u64>,
) -> Result<FileResource> {
    let mut source = Source::new(body);
    let mut window = Window::default();
    let total = match declared {
        Some(size) => Some(size),
        None => {
            // No size was given: read just far enough to tell a small file
            // from a large one.
            while window.len <= settings.single_request_limit {
                match source.take(BITE).await? {
                    Some(bite) => window.push(bite),
                    None => break,
                }
            }
            source.at_end().await?.then_some(source.taken)
        }
    };
    let file = match total {
        Some(size) if size <= settings.single_request_limit => {
            single(connection, target, &mut source, &window, size).await?
        }
        _ => resumable(connection, settings, target, &mut source, window, total).await?,
    };
    verify(connection, file, &mut source).await
}

/// Checks what Drive stored against what was sent.
async fn verify(
    connection: &DriveConnection,
    mut file: FileResource,
    source: &mut Source,
) -> Result<FileResource> {
    if file.modified_time.is_none() || file.name.is_empty() {
        // The upload's answer was not the full record; ask for it.
        file = connection.get_file(&file.id).await?;
    }
    if file.size() != Some(source.taken) {
        return Err(Error::corrupt(format!(
            "Drive stored {} bytes of the {} sent",
            file.size().unwrap_or(0),
            source.taken
        ))
        .with_reason(Reason::SizeMismatch));
    }
    let sent = source.digest.finalize_reset();
    if let Some(stored) = file.md5()
        && stored.digest[..] != sent[..]
    {
        return Err(Error::corrupt(
            "the MD5 Drive holds is not that of the content sent",
        ));
    }
    Ok(file)
}

/// A boundary no content can be mistaken for: 128 random bits.
fn boundary() -> Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| Error::internal("the system gave no random bytes for an upload"))?;
    Ok(format!("ferry-{}", data_encoding::HEXLOWER.encode(&bytes)))
}

fn upload_address(
    connection: &DriveConnection,
    target: &Target,
    upload_type: &str,
) -> Result<(Method, Url)> {
    let query = [("uploadType", upload_type), ("fields", FILE_FIELDS)];
    Ok(match &target.existing {
        Some(id) => (
            Method::PATCH,
            connection.upload_url(&format!("files/{id}"), &query)?,
        ),
        None => (Method::POST, connection.upload_url("files", &query)?),
    })
}

/// One `multipart/related` request: the metadata, then the bytes.
async fn single(
    connection: &DriveConnection,
    target: &Target,
    source: &mut Source,
    window: &Window,
    size: u64,
) -> Result<FileResource> {
    let boundary = boundary()?;
    let prefix = Bytes::from(format!(
        "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n\
         --{boundary}\r\nContent-Type: {}\r\n\r\n",
        target.metadata, target.media_type
    ));
    let suffix = Bytes::from(format!("\r\n--{boundary}--\r\n"));
    let length = prefix.len() as u64 + size + suffix.len() as u64;
    let (method, url) = upload_address(connection, target, "multipart")?;
    let token = connection.token().await?;
    let request = connection
        .http()
        .request(method, url)
        .header(AUTHORIZATION, format!("Bearer {}", token.expose()))
        .header(
            CONTENT_TYPE,
            format!("multipart/related; boundary={boundary}"),
        )
        .header(CONTENT_LENGTH, length);
    let parts = Parts {
        prefix,
        replay: window.slice(window.start, window.end()),
        fresh: size - window.len.min(size),
        ends_here: true,
        suffix,
    };
    match send_streamed(request, parts, source, None).await? {
        Sent::Lost(error) => Err(error),
        Sent::Answer(response) => match response.status().as_u16() {
            200 | 201 => read_json(response).await,
            401 => {
                // The body is spent, so this request cannot be sent again
                // here. With the refused token forgotten, a repeat of the
                // write gets a new one.
                connection.refused(&token).await;
                Err(Error::auth("Drive refused the access token").with_retryable(true))
            }
            _ => Err(failure(response).await),
        },
    }
}

/// An open resumable upload.
///
/// The address is the permission to upload: it is never logged, and
/// `Debug` does not show it. It stays good for a week (SPEC §8.5), which is
/// what lets iOS finish an upload while the app is suspended
/// (ARCHITECTURE §9.4).
#[derive(Clone, PartialEq, Eq)]
pub struct UploadSession {
    address: String,
}

impl UploadSession {
    /// The session's address, to hand to a system transfer.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// A session from an address kept earlier.
    #[must_use]
    pub fn from_address(address: impl Into<String>) -> Self {
        Self {
            address: address.into(),
        }
    }
}

impl std::fmt::Debug for UploadSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UploadSession([redacted])")
    }
}

/// What Drive says about a session.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UploadStatus {
    /// Drive holds the first `received` bytes and waits for the rest.
    Incomplete {
        /// How many bytes, from the start, Drive has.
        received: u64,
    },
    /// The upload is finished; this is the ID of the file.
    Complete {
        /// The file's ID.
        file_id: String,
    },
}

/// Opens a resumable session.
pub(crate) async fn begin_session(
    connection: &DriveConnection,
    target: &Target,
    total: Option<u64>,
) -> Result<UploadSession> {
    let (method, url) = upload_address(connection, target, "resumable")?;
    let mut call = Call::new(method, url).json(&target.metadata).header(
        HeaderName::from_static("x-upload-content-type"),
        target.media_type,
    );
    if let Some(total) = total {
        call = call.header(
            HeaderName::from_static("x-upload-content-length"),
            total.to_string(),
        );
    }
    let response = connection.send_ok(&call).await?;
    let address = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .filter(|address| !address.is_empty())
        .ok_or_else(|| fault::unexpected("a resumable upload was opened with no address"))?;
    Ok(UploadSession {
        address: address.to_owned(),
    })
}

/// One step of a resumable upload.
enum Step {
    Done(Box<FileResource>),
    /// Drive holds everything before this offset.
    Next(u64),
    /// A failure worth resuming from.
    Again(Error),
}

fn session_gone() -> Error {
    // Retryable: the write can start again with a new session.
    Error::unreachable("the upload session ended before the upload did")
}

/// Reads Drive's answer to a piece or to a status question.
async fn interpret(response: Response) -> Result<Step> {
    match response.status().as_u16() {
        200 | 201 => Ok(Step::Done(Box::new(read_json(response).await?))),
        308 => {
            // `Range: bytes=0-42` means 43 bytes are held; no header means
            // none are.
            let held = match response.headers().get(reqwest::header::RANGE) {
                None => 0,
                Some(range) => range
                    .to_str()
                    .ok()
                    .and_then(|range| range.strip_prefix("bytes=0-"))
                    .and_then(|last| last.trim().parse::<u64>().ok())
                    .map(|last| last + 1)
                    .ok_or_else(|| fault::unexpected("the Range of an unfinished upload"))?,
            };
            Ok(Step::Next(held))
        }
        // Drive: a 404 means the session has expired and the upload must
        // start again from the beginning.
        404 | 410 => Err(session_gone()),
        _ => {
            let error = failure(response).await;
            if error.is_retryable() {
                Ok(Step::Again(error))
            } else {
                Err(error)
            }
        }
    }
}

/// Asks Drive how much of a session it holds.
async fn ask(
    connection: &DriveConnection,
    session: &UploadSession,
    total: Option<u64>,
) -> Result<Step> {
    let url = Url::parse(&session.address)
        .map_err(|_| fault::unexpected("the address of a resumable upload"))?;
    let range = match total {
        Some(total) => format!("bytes */{total}"),
        None => "bytes */*".to_owned(),
    };
    let call = Call::new(Method::PUT, url)
        .header(CONTENT_RANGE, range)
        .header(CONTENT_LENGTH, "0");
    match connection.send(&call).await {
        Ok(response) => interpret(response).await,
        Err(error) if error.is_retryable() => Ok(Step::Again(error)),
        Err(error) => Err(error),
    }
}

/// What Drive holds of a session opened earlier, perhaps by a system
/// transfer that ran while the app was suspended (ARCHITECTURE §9.4).
pub(crate) async fn session_status(
    connection: &DriveConnection,
    session: &UploadSession,
    total: Option<u64>,
) -> Result<UploadStatus> {
    match ask(connection, session, total).await? {
        Step::Done(file) => Ok(UploadStatus::Complete { file_id: file.id }),
        Step::Next(received) => Ok(UploadStatus::Incomplete { received }),
        Step::Again(error) => Err(error),
    }
}

/// Gives up a session, so Drive need not hold its bytes for a week. Best
/// effort: Drive documents no answer for this, and an abandoned session
/// makes no file either way.
async fn abandon(connection: &DriveConnection, session: &UploadSession) {
    if let Ok(url) = Url::parse(&session.address) {
        let _ = connection.send(&Call::new(Method::DELETE, url)).await;
    }
}

/// A resumable upload, piece by piece.
async fn resumable(
    connection: &DriveConnection,
    settings: &UploadSettings,
    target: &Target,
    source: &mut Source,
    window: Window,
    total: Option<u64>,
) -> Result<FileResource> {
    let session = begin_session(connection, target, total).await?;
    let result = send_pieces(connection, settings, &session, source, window, total).await;
    if result.is_err() {
        // A session that will never be finished: tell Drive, so it need
        // not hold the bytes for a week. Not waited for, since the caller
        // is owed its error now and Drive may be the thing that is down.
        let connection = connection.clone();
        tokio::spawn(async move { abandon(&connection, &session).await });
    }
    result
}

async fn send_pieces(
    connection: &DriveConnection,
    settings: &UploadSettings,
    session: &UploadSession,
    source: &mut Source,
    mut window: Window,
    mut total: Option<u64>,
) -> Result<FileResource> {
    let piece = settings.piece();
    let address = Url::parse(&session.address)
        .map_err(|_| fault::unexpected("the address of a resumable upload"))?;
    let mut confirmed: u64 = 0;
    let mut failures: u32 = 0;
    let mut asking = false;
    loop {
        window.discard_to(confirmed);
        if window.start > confirmed {
            // Drive wants bytes that were let go when it confirmed them.
            return Err(session_gone());
        }
        let step = if asking {
            ask(connection, session, total).await?
        } else {
            if total.is_none() {
                // The size is unknown, so a piece can only be sent once it
                // is known whether it is the last: read it all first.
                while window.end() < confirmed + piece {
                    match source
                        .take(BITE.min(confirmed + piece - window.end()))
                        .await?
                    {
                        Some(bite) => window.push(bite),
                        None => break,
                    }
                }
                if source.at_end().await? {
                    total = Some(source.taken);
                }
            }
            let end = match total {
                Some(total) => total.min(confirmed + piece),
                None => confirmed + piece,
            };
            if end == confirmed {
                // Everything has been sent; only the verdict is missing.
                ask(connection, session, total).await?
            } else {
                let held = window.end().clamp(confirmed, end);
                let parts = Parts {
                    prefix: Bytes::new(),
                    replay: window.slice(confirmed, held),
                    fresh: end - held,
                    ends_here: total == Some(end),
                    suffix: Bytes::new(),
                };
                let range = match total {
                    Some(total) => format!("bytes {confirmed}-{}/{total}", end - 1),
                    None => format!("bytes {confirmed}-{}/*", end - 1),
                };
                let token = connection.token().await?;
                let request = connection
                    .http()
                    .put(address.clone())
                    .header(AUTHORIZATION, format!("Bearer {}", token.expose()))
                    .header(CONTENT_LENGTH, end - confirmed)
                    .header(CONTENT_RANGE, range);
                match send_streamed(request, parts, source, Some(&mut window)).await? {
                    Sent::Lost(error) => Step::Again(error),
                    Sent::Answer(response) if response.status().as_u16() == 401 => {
                        connection.refused(&token).await;
                        Step::Again(Error::auth("Drive refused the access token"))
                    }
                    Sent::Answer(response) => interpret(response).await?,
                }
            }
        };
        match step {
            Step::Done(file) => return Ok(*file),
            Step::Next(held) => {
                if held < confirmed || held > window.end().max(confirmed) {
                    return Err(session_gone());
                }
                if held > confirmed {
                    failures = 0;
                } else if !asking {
                    failures += 1;
                    if failures > settings.resume_attempts {
                        return Err(Error::unreachable(
                            "Drive accepted a piece of an upload and kept none of it",
                        ));
                    }
                }
                confirmed = held;
                asking = false;
            }
            Step::Again(error) => {
                failures += 1;
                if failures > settings.resume_attempts {
                    return Err(error);
                }
                let backoff = settings
                    .resume_delay
                    .saturating_mul(1_u32 << (failures - 1).min(6))
                    .min(Duration::from_secs(30));
                tokio::time::sleep(error.retry_after().unwrap_or_default().max(backoff)).await;
                // Never assume what arrived: ask.
                asking = true;
            }
        }
    }
}

/// The media type for a new file's bytes.
pub(crate) fn media_type(name: &str) -> &'static str {
    mime::guess(name).unwrap_or(mime::BINARY)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::body::bytes_stream;

    fn joined(bites: &[Bytes]) -> Vec<u8> {
        bites.iter().flat_map(|b| b.iter().copied()).collect()
    }

    #[test]
    fn the_window_keeps_only_what_is_unconfirmed() {
        let mut window = Window::default();
        window.push(Bytes::from_static(b"abcd"));
        window.push(Bytes::from_static(b"efgh"));
        window.push(Bytes::from_static(b"ij"));
        assert_eq!((window.start, window.end()), (0, 10));
        assert_eq!(joined(&window.slice(0, 10)), b"abcdefghij");
        assert_eq!(joined(&window.slice(3, 9)), b"defghi");
        assert_eq!(joined(&window.slice(4, 8)), b"efgh");
        assert!(window.slice(10, 20).is_empty());

        window.discard_to(4);
        assert_eq!((window.start, window.end()), (4, 10));
        window.discard_to(6);
        assert_eq!((window.start, window.end()), (6, 10));
        assert_eq!(joined(&window.slice(6, 10)), b"ghij");
        assert_eq!(joined(&window.slice(0, 7)), b"g");
        // Going back does nothing; going past the end empties it.
        window.discard_to(2);
        assert_eq!(window.start, 6);
        window.discard_to(25);
        assert_eq!(
            (window.start, window.end(), window.bites.len()),
            (25, 25, 0)
        );
        window.push(Bytes::from_static(b"z"));
        assert_eq!(joined(&window.slice(25, 26)), b"z");
    }

    #[tokio::test]
    async fn the_source_hands_out_bites_and_counts_them() {
        let body = Body::from_stream(bytes_stream([
            Bytes::from_static(b"hello "),
            Bytes::new(),
            Bytes::from_static(b"world"),
        ]));
        let mut source = Source::new(body);
        assert!(!source.at_end().await.unwrap());
        assert_eq!(source.take(4).await.unwrap().unwrap(), "hell");
        assert_eq!(source.take(100).await.unwrap().unwrap(), "o ");
        assert_eq!(source.take(100).await.unwrap().unwrap(), "world");
        assert!(source.at_end().await.unwrap());
        assert_eq!(source.take(1).await.unwrap(), None);
        assert_eq!(source.taken, 11);
        assert_eq!(
            data_encoding::HEXLOWER.encode(&source.digest.finalize_reset()),
            "5eb63bbbe01eeed093cb22bb8f5acdc3"
        );
    }

    #[test]
    fn pieces_are_multiples_of_drives_unit() {
        let mut settings = UploadSettings::default();
        assert_eq!(settings.piece(), 8 * 1024 * 1024);
        settings.piece_size = 1;
        assert_eq!(settings.piece(), PIECE_UNIT);
        settings.piece_size = PIECE_UNIT + 1;
        assert_eq!(settings.piece(), 2 * PIECE_UNIT);
        settings.piece_size = 0;
        assert_eq!(settings.piece(), PIECE_UNIT);
    }

    #[test]
    fn a_session_does_not_print_its_address() {
        let session = UploadSession::from_address("https://example.invalid/?upload_id=SECRET");
        assert!(!format!("{session:?}").contains("SECRET"));
        assert!(session.address().contains("SECRET"));
    }
}

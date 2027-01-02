//! The channel for files where the computer has a file server: SFTP version 3, with the extensions OpenSSH adds,
//! on the library's raw session, which lets many requests be under way and
//! shows what the server really answered.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bytes::{Buf, Bytes, BytesMut};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::{Config, RawSftpSession};
use russh_sftp::extensions::{self, Statvfs};
use russh_sftp::protocol::{
    FileAttributes, Name, OpenFlags, Packet, SftpHandle, Status, StatusCode,
};
use tokio::io::{AsyncRead, AsyncWrite};

pub(super) use super::cause::Cause;
use super::config::SshConfig;
use super::line::after_mark;
use super::quote;
use super::session::{Facts, FilesWay, Link, Tie, answered, lost};
use super::ways::to_begin;
use crate::body::ByteStream;
use crate::error::{Error, Reason, Result};
use crate::layer::still_moving;
use crate::path::RelPath;

/// The extension that copies inside the computer. The library has no name
/// for it.
const COPY_DATA: &str = "copy-data";

/// The smallest piece asked for or sent, which every server takes.
const SMALL_PIECE: usize = 32 * 1024;
/// The largest, whatever the server allows.
const LARGE_PIECE: usize = 255 * 1024;
/// The most of one file that is under way at a time.
const UNDER_WAY: usize = 4 * 1024 * 1024;
/// How much of a file is written between two requests to put it on the
/// disk, so that no single such request takes longer than a connection may
/// be silent.
const FLUSH_EVERY: u64 = 64 * 1024 * 1024;
/// How much the computer copies for one request, for the same reason.
const COPY_PIECE: u64 = 8 * 1024 * 1024;

/// Why a request did not do what was asked.
#[derive(Debug)]
pub(super) enum No {
    /// The server answered, and this is the answer.
    Said(StatusCode),
    /// A command of the computer answered, and gave this reason.
    Told(Cause),
    /// There is no answer, or none that can be understood. What was asked
    /// may have happened or not.
    Lost(Error),
}

pub(super) type Answer<T> = std::result::Result<T, No>;

/// The open channel.
pub(super) struct Sftp {
    raw: RawSftpSession,
    /// Where paths begin, as the computer names it, without a slash at the
    /// end (and so empty for `/`).
    base: String,
    facts: Facts,
    flushes: bool,
    read_piece: usize,
    write_piece: usize,
    dead: AtomicBool,
    tie: Tie,
}

/// Where `sftp-server` is, on the systems that have one: Debian and its
/// like; Alpine, Arch and openSUSE; Fedora and its like; the BSDs, macOS and
/// many NAS; OpenWrt; Gentoo; what people build or add themselves; NixOS.
const PROGRAMS: [&str; 15] = [
    "/usr/lib/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/libexec/sftp-server",
    "/usr/lib/sftp-server",
    "/usr/lib64/ssh/sftp-server",
    "/usr/libexec/ssh/sftp-server",
    "/usr/lib/misc/sftp-server",
    "/usr/lib64/misc/sftp-server",
    "/usr/local/libexec/sftp-server",
    "/usr/local/lib/openssh/sftp-server",
    "/usr/pkg/libexec/sftp-server",
    "/opt/libexec/sftp-server",
    "/opt/lib/openssh/sftp-server",
    "/run/current-system/sw/libexec/sftp-server",
];

/// What came of asking for the file server a computer offers.
pub(super) enum Offered {
    Files(Box<Sftp>),
    /// The computer says that it has none for this account.
    Refused,
    /// It says yes, and what it starts does not work.
    Broken,
}

impl Sftp {
    /// The file server as the computer offers it.
    pub(super) async fn offered(link: &Link, config: &SshConfig, tie: Tie) -> Result<Offered> {
        let patience = config.response_timeout;
        let mut channel = link.channel(patience).await?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|_| lost())?;
        if !answered(&mut channel, patience).await? {
            // It counts as long as it is open.
            let _ = channel.close().await;
            return Ok(Offered::Refused);
        }
        let files = Self::over(channel.into_stream(), FilesWay::Sftp, link, config, tie).await?;
        Ok(files.map_or(Offered::Broken, |files| Offered::Files(Box::new(files))))
    }

    /// The computer's file server started as a program, where it is
    /// installed and not offered. `None` when there is none.
    pub(super) async fn started(link: &Link, config: &SshConfig, tie: Tie) -> Result<Option<Self>> {
        let mark = format!("~{}~", super::unique());
        let command = quote::start_first(&PROGRAMS, &mark);
        let Some(channel) = after_mark(link, command, &mark, to_begin(config)).await? else {
            return Ok(None);
        };
        Self::over(
            channel.into_stream(),
            FilesWay::SftpProgram,
            link,
            config,
            tie,
        )
        .await
    }

    async fn over<S>(
        stream: S,
        way: FilesWay,
        link: &Link,
        config: &SshConfig,
        tie: Tie,
    ) -> Result<Option<Self>>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let patience = config.response_timeout;
        let mut raw = RawSftpSession::new_with_config(
            stream,
            Config {
                request_timeout_secs: patience.as_secs().max(1),
                max_packet_len: 1024 * 1024,
                ..Config::default()
            },
        );
        let version = match raw.init().await {
            Ok(version) => version,
            Err(SftpError::Timeout) => return Err(Error::timeout(patience)),
            // The server said yes and its file program is not there, or
            // printed something else: a login script that talks.
            Err(_) if !link.is_closed() => return Ok(None),
            Err(_) => return Err(lost()),
        };
        let offers = |name: &str| version.extensions.contains_key(name);
        let facts = Facts::new(
            offers(extensions::POSIX_RENAME),
            offers(COPY_DATA),
            offers(extensions::STATVFS),
        )
        .with_way(way);
        let (mut read_piece, mut write_piece) = (SMALL_PIECE, SMALL_PIECE);
        if offers(extensions::LIMITS)
            && let Ok(limits) = raw.limits().await
        {
            let most = |limit: u64| match usize::try_from(limit) {
                Ok(0) | Err(_) => LARGE_PIECE,
                Ok(limit) => limit.clamp(1, LARGE_PIECE),
            };
            read_piece = most(limits.max_read_len);
            write_piece = most(limits.max_write_len);
            raw.set_limits(russh_sftp::client::rawsession::Limits {
                packet_len: None,
                read_len: None,
                write_len: None,
                open_handles: (limits.max_open_handles > 0).then_some(limits.max_open_handles),
            });
        }
        let mut files = Self {
            raw,
            base: String::new(),
            facts,
            flushes: offers(extensions::FSYNC),
            read_piece,
            write_piece,
            dead: AtomicBool::new(false),
            tie,
        };
        files.base = files.find_base(&config.base()).await?;
        Ok(Some(files))
    }

    /// The full path of the place where paths begin.
    async fn find_base(&self, asked: &str) -> Result<String> {
        let found = match self.hear(self.raw.realpath(asked).await) {
            Ok(name) => name,
            Err(No::Lost(error)) => return Err(error),
            Err(No::Said(StatusCode::PermissionDenied)) => {
                return Err(Error::permission(
                    "the computer does not let this account into the folder where paths begin",
                ));
            }
            Err(No::Said(_) | No::Told(_)) => {
                return Err(Error::not_found(
                    "the folder where paths begin is not there",
                ));
            }
        };
        let path = found
            .files
            .into_iter()
            .next()
            .and_then(|file| file.filename.into_string().ok())
            .filter(|path| path.starts_with('/'))
            .ok_or_else(|| Error::unsupported("the computer did not say where its folders are"))?;
        Ok(path.trim_end_matches('/').to_owned())
    }

    pub(super) fn facts(&self) -> Facts {
        self.facts
    }

    pub(super) fn is_alive(&self) -> bool {
        !self.dead.load(Ordering::SeqCst)
    }

    pub(super) fn base(&self) -> &str {
        &self.base
    }

    /// Sorts what the library returned into an answer and no answer. After
    /// no answer this channel is not used again; after silence, neither is
    /// the connection.
    pub(super) fn hear<T>(&self, result: std::result::Result<T, SftpError>) -> Answer<T> {
        match result {
            Ok(value) => Ok(value),
            Err(SftpError::Status(Status { status_code, .. }))
                if !matches!(
                    status_code,
                    StatusCode::NoConnection | StatusCode::ConnectionLost
                ) =>
            {
                Err(No::Said(status_code))
            }
            Err(SftpError::Limited(_)) => Err(No::Lost(Error::unreachable(
                "too many files are open on the computer",
            ))),
            Err(error) => {
                self.dead.store(true, Ordering::SeqCst);
                Err(No::Lost(if matches!(error, SftpError::Timeout) {
                    self.tie.retire();
                    Error::unreachable("the computer stopped answering")
                        .with_reason(Reason::Timeout)
                } else {
                    Error::unreachable("the connection to the computer was lost")
                }))
            }
        }
    }

    // ---- single requests --------------------------------------------------------

    /// What is at a path, without following a link. `None` when nothing is.
    pub(super) async fn look(&self, wire: &str) -> Answer<Option<FileAttributes>> {
        match self.hear(self.raw.lstat(wire).await) {
            Ok(found) => Ok(Some(found.attrs)),
            Err(No::Said(StatusCode::NoSuchFile)) => Ok(None),
            Err(no) => Err(no),
        }
    }

    /// What is at a path, following links: for the place where a location
    /// begins, which a person named.
    pub(super) async fn look_through(&self, wire: &str) -> Answer<Option<FileAttributes>> {
        match self.hear(self.raw.stat(wire).await) {
            Ok(found) => Ok(Some(found.attrs)),
            Err(No::Said(StatusCode::NoSuchFile)) => Ok(None),
            Err(no) => Err(no),
        }
    }

    pub(super) async fn make_folder(&self, wire: &str) -> Answer<()> {
        self.hear(self.raw.mkdir(wire, FileAttributes::empty()).await)
            .map(drop)
    }

    pub(super) async fn remove_folder(&self, wire: &str) -> Answer<()> {
        self.hear(self.raw.rmdir(wire).await).map(drop)
    }

    pub(super) async fn remove_file(&self, wire: &str) -> Answer<()> {
        self.hear(self.raw.remove(wire).await).map(drop)
    }

    /// Renames, and is refused when the new name is taken.
    pub(super) async fn rename(&self, from: &str, to: &str) -> Answer<()> {
        self.hear(self.raw.rename(from, to).await).map(drop)
    }

    /// Renames in one step, over whatever is there. Only where
    /// [`Facts::replaces`].
    pub(super) async fn replace(&self, from: &str, to: &str) -> Answer<()> {
        self.hear(self.raw.posix_rename(from, to).await).map(drop)
    }

    pub(super) async fn set_times(&self, wire: &str, accessed: u32, modified: u32) -> Answer<()> {
        let attrs = FileAttributes {
            atime: Some(accessed),
            mtime: Some(modified),
            ..FileAttributes::empty()
        };
        self.hear(self.raw.setstat(wire, attrs).await).map(drop)
    }

    pub(super) async fn room(&self, wire: &str) -> Answer<Statvfs> {
        self.hear(self.raw.statvfs(wire).await)
    }

    /// Removes a temporary file, or notes it to be removed later.
    pub(super) async fn remove_leftover(&self, wire: String) {
        if let Err(No::Lost(_)) = self.remove_file(&wire).await {
            self.tie.leave_behind(wire);
        }
    }

    // ---- open files and folders -------------------------------------------------

    async fn open_file(
        self: &Arc<Self>,
        wire: &str,
        flags: OpenFlags,
        mode: Option<u32>,
    ) -> Answer<Open> {
        let attrs = FileAttributes {
            permissions: mode,
            ..FileAttributes::empty()
        };
        let handle = self.hear(self.raw.open(wire, flags, attrs).await)?.handle;
        Ok(Open::new(Arc::clone(self), handle))
    }

    /// The names in a folder, a batch at a time, in the server's order.
    /// Three requests are under way at once: a folder of ten thousand takes
    /// a hundred of them.
    pub(super) async fn read_folder(self: &Arc<Self>, wire: &str) -> Answer<Listing> {
        let handle = self.hear(self.raw.opendir(wire).await)?.handle;
        Ok(Listing {
            open: Open::new(Arc::clone(self), handle),
            asked: futures_util::stream::FuturesOrdered::new(),
            ended: false,
        })
    }

    /// Streams `from..to` of a file. The server sends less than asked when
    /// it likes; an end before `to` means the file became shorter.
    pub(super) async fn read(
        self: &Arc<Self>,
        wire: &str,
        from: u64,
        to: u64,
        path: RelPath,
    ) -> Answer<ByteStream> {
        let open = self.open_file(wire, OpenFlags::READ, None).await?;
        let reading = Reading {
            pace: Pace::new(self.read_piece),
            open: Arc::new(open),
            next: from,
            to,
            asked: futures_util::stream::FuturesOrdered::new(),
            under_way: 0,
            path,
        };
        Ok(Box::pin(futures_util::stream::try_unfold(
            reading,
            |mut reading| async move { Ok(reading.piece().await?.map(|piece| (piece, reading))) },
        )))
    }

    /// Writes a new file: everything in `body`, the time and the
    /// permissions, put on the disk where the server can, and closed. The
    /// file is refused when the name is taken.
    ///
    /// Returns what the server says it then has.
    pub(super) async fn write_new(
        self: &Arc<Self>,
        wire: &str,
        mut body: ByteStream,
        mode: Option<u32>,
        modified: Option<u32>,
    ) -> std::result::Result<FileAttributes, NotWritten> {
        let flags = OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE;
        let open = Arc::new(
            self.open_file(wire, flags, mode)
                .await
                .map_err(NotWritten::NotMade)?,
        );
        let mut writing = Writing {
            pace: Pace::new(self.write_piece),
            open: Arc::clone(&open),
            at: 0,
            unflushed: 0,
            asked: VecDeque::new(),
            under_way: 0,
        };
        let mut waiting = BytesMut::new();
        while let Some(chunk) = body.next().await {
            waiting.extend_from_slice(&chunk.map_err(NotWritten::Body)?);
            while waiting.len() >= writing.pace.piece() {
                let piece = waiting.split_to(writing.pace.piece()).freeze();
                writing.send(piece).await?;
            }
        }
        while !waiting.is_empty() {
            let piece = waiting
                .split_to(waiting.len().min(writing.pace.piece()))
                .freeze();
            writing.send(piece).await?;
        }
        let written = writing.at;
        // The rest goes out behind the last of the data without waiting for
        // it: the server does one thing after another.
        let attrs = FileAttributes {
            permissions: mode,
            atime: modified,
            mtime: modified,
            ..FileAttributes::empty()
        };
        let plain = mode.is_none() && modified.is_none();
        let handle = open.handle();
        let set = async {
            if plain {
                return Ok(());
            }
            self.raw.fsetstat(handle, attrs).await.map(drop)
        };
        let flush = async {
            if !self.flushes {
                return Ok(());
            }
            self.raw.fsync(handle).await.map(drop)
        };
        let (data, set, flushed, now) =
            futures_util::future::join4(writing.finish(), set, flush, self.raw.fstat(handle)).await;
        data?;
        let said = |no| NotWritten::Refused { no, written };
        self.hear(set).map_err(said)?;
        self.hear(flushed).map_err(said)?;
        let now = self.hear(now).map_err(said)?.attrs;
        // Some disks only say at the end that they did not take it all.
        open.close().await.map_err(said)?;
        if now.size.is_some_and(|size| size != written) {
            return Err(NotWritten::Refused {
                no: No::Said(StatusCode::Failure),
                written,
            });
        }
        Ok(now)
    }

    /// Copies a file inside the computer to a new name, with the source's
    /// time and permissions. Only where [`Facts::copies`].
    pub(super) async fn copy_new(
        self: &Arc<Self>,
        from: &str,
        to: &str,
        source: &FileAttributes,
    ) -> Answer<FileAttributes> {
        let read = self.open_file(from, OpenFlags::READ, None).await?;
        let mode = source.permissions.map(|mode| mode & 0o777);
        let flags = OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE;
        let write = self.open_file(to, flags, mode).await?;
        let size = source.size.unwrap_or(0);
        let mut at = 0;
        while at < size {
            let length = COPY_PIECE.min(size - at);
            let request = copy_request(read.handle(), write.handle(), at, length);
            let reply = self.hear(self.raw.extended(COPY_DATA, request).await)?;
            match reply {
                Packet::Status(status) if status.status_code == StatusCode::Ok => {}
                Packet::Status(status) => return Err(No::Said(status.status_code)),
                _ => return self.hear(Err(SftpError::UnexpectedPacket)),
            }
            at += length;
            if self.flushes && at % FLUSH_EVERY == 0 {
                self.hear(self.raw.fsync(write.handle()).await)?;
            }
            still_moving();
        }
        let attrs = FileAttributes {
            permissions: mode,
            atime: source.mtime,
            mtime: source.mtime,
            ..FileAttributes::empty()
        };
        self.hear(self.raw.fsetstat(write.handle(), attrs).await)?;
        if self.flushes {
            self.hear(self.raw.fsync(write.handle()).await)?;
        }
        let now = self.hear(self.raw.fstat(write.handle()).await)?.attrs;
        write.close().await?;
        if now.size != Some(size) {
            return Err(No::Said(StatusCode::Failure));
        }
        Ok(now)
    }
}

/// Why a new file was not written.
pub(super) enum NotWritten {
    /// It could not be made.
    NotMade(No),
    /// What was to be written failed by itself.
    Body(Error),
    /// The server stopped taking it after about this many bytes.
    Refused { no: No, written: u64 },
}

/// `copy-data`: the handle to read, where, how much, the handle to write,
/// where. Numbers are big-endian and a handle has its length before it.
fn copy_request(read: &SftpHandle, write: &SftpHandle, at: u64, length: u64) -> Vec<u8> {
    let mut request = Vec::with_capacity(64);
    let put = |request: &mut Vec<u8>, handle: &SftpHandle| {
        let bytes = handle.as_bytes();
        request.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(0).to_be_bytes());
        request.extend_from_slice(bytes);
    };
    put(&mut request, read);
    request.extend_from_slice(&at.to_be_bytes());
    request.extend_from_slice(&length.to_be_bytes());
    put(&mut request, write);
    request.extend_from_slice(&at.to_be_bytes());
    request
}

/// Something open on the server, closed when let go of.
struct Open {
    files: Arc<Sftp>,
    handle: SftpHandle,
    closed: AtomicBool,
}

impl Open {
    fn new(files: Arc<Sftp>, handle: SftpHandle) -> Self {
        Self {
            files,
            handle,
            closed: AtomicBool::new(false),
        }
    }

    fn handle(&self) -> &SftpHandle {
        &self.handle
    }

    async fn close(&self) -> Answer<()> {
        self.closed.store(true, Ordering::SeqCst);
        self.files
            .hear(self.files.raw.close(&self.handle).await)
            .map(drop)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if self.closed.load(Ordering::SeqCst) || !self.files.is_alive() {
            return;
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let (files, handle) = (Arc::clone(&self.files), self.handle.clone());
            runtime.spawn(async move {
                let _ = files.raw.close(&handle).await;
            });
        }
    }
}

/// How much to have under way, learned from how long answers take.
///
/// A fast line earns more with every answer. On a slow one a request would
/// wait behind everything sent before it until it counts as unanswered, so
/// there the amount shrinks.
struct Pace {
    largest: usize,
    allowed: usize,
}

impl Pace {
    fn new(largest: usize) -> Self {
        Self {
            largest,
            allowed: 4 * SMALL_PIECE,
        }
    }

    fn piece(&self) -> usize {
        (self.allowed / 8).max(SMALL_PIECE).min(self.largest).max(1)
    }

    fn answered(&mut self, length: usize, after: Duration) {
        if after > Duration::from_secs(3) {
            self.allowed = (self.allowed / 2).max(SMALL_PIECE);
        } else if after < Duration::from_secs(1) {
            self.allowed = self.allowed.saturating_add(length).min(UNDER_WAY);
        }
    }
}

/// A folder being listed.
pub(super) struct Listing {
    open: Open,
    asked: futures_util::stream::FuturesOrdered<
        BoxFuture<'static, std::result::Result<Name, SftpError>>,
    >,
    ended: bool,
}

impl Listing {
    /// The next names. `None` at the end.
    pub(super) async fn next(&mut self) -> Answer<Option<Vec<russh_sftp::protocol::File>>> {
        if self.ended {
            return Ok(None);
        }
        while self.asked.len() < 3 {
            let (files, handle) = (Arc::clone(&self.open.files), self.open.handle.clone());
            self.asked
                .push_back(Box::pin(async move { files.raw.readdir(&handle).await }));
        }
        let Some(answer) = self.asked.next().await else {
            return Ok(None);
        };
        match self.open.files.hear(answer) {
            Ok(name) => Ok(Some(name.files)),
            Err(No::Said(StatusCode::Eof)) => {
                self.ended = true;
                self.asked = futures_util::stream::FuturesOrdered::new();
                Ok(None)
            }
            Err(no) => {
                self.ended = true;
                Err(no)
            }
        }
    }
}

type Piece = (std::result::Result<Bytes, SftpError>, usize, Duration);

/// A file being read.
struct Reading {
    pace: Pace,
    open: Arc<Open>,
    next: u64,
    to: u64,
    asked: futures_util::stream::FuturesOrdered<BoxFuture<'static, Piece>>,
    under_way: usize,
    path: RelPath,
}

impl Reading {
    async fn piece(&mut self) -> Result<Option<Bytes>> {
        while self.next < self.to
            && (self.asked.is_empty() || self.under_way + self.pace.piece() <= self.pace.allowed)
        {
            let left = usize::try_from(self.to - self.next).unwrap_or(usize::MAX);
            let length = self.pace.piece().min(left);
            self.asked.push_back(Box::pin(whole_piece(
                Arc::clone(&self.open),
                self.next,
                length,
            )));
            self.next += length as u64;
            self.under_way += length;
        }
        let Some((answer, length, after)) = self.asked.next().await else {
            return Ok(None);
        };
        self.under_way = self.under_way.saturating_sub(length);
        self.pace.answered(length, after);
        match self.open.files.hear(answer) {
            Ok(bytes) if bytes.len() == length => Ok(Some(bytes)),
            Ok(_) | Err(No::Said(StatusCode::Eof)) => {
                Err(Error::conflict("the file became shorter while it was read")
                    .with_reason(Reason::VersionMismatch)
                    .with_path(&self.path))
            }
            Err(No::Said(StatusCode::PermissionDenied)) => Err(Error::permission(
                "the computer does not let this account read the file",
            )
            .with_path(&self.path)),
            Err(No::Said(_) | No::Told(_)) => Err(Error::permission(
                "the computer could not read the file, and does not say why",
            )
            .with_path(&self.path)),
            Err(No::Lost(error)) => Err(error.or_path(&self.path)),
        }
    }
}

/// Reads exactly `length` bytes, or as many as there are.
async fn whole_piece(open: Arc<Open>, from: u64, length: usize) -> Piece {
    let began = Instant::now();
    let mut first: Option<Bytes> = None;
    let mut rest = BytesMut::new();
    let result = loop {
        let have = first.as_ref().map_or(rest.len(), Bytes::len);
        let ask = u32::try_from(length - have).unwrap_or(u32::MAX);
        let answer = open
            .files
            .raw
            .read(open.handle(), from + have as u64, ask)
            .await;
        match answer {
            Ok(data) if data.data.is_empty() => break Ok(()),
            Ok(data) => {
                let mut data = Bytes::from(data.data);
                data.truncate(length - have);
                if first.is_none() && rest.is_empty() {
                    if data.len() == length {
                        return (Ok(data), length, began.elapsed());
                    }
                    first = Some(data);
                } else {
                    if let Some(first) = first.take() {
                        rest.extend_from_slice(&first);
                    }
                    rest.extend_from_slice(&data);
                    if rest.len() == length {
                        break Ok(());
                    }
                }
            }
            Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => {
                break Ok(());
            }
            Err(error) => break Err(error),
        }
    };
    let bytes = first.unwrap_or_else(|| rest.freeze());
    (result.map(|()| bytes), length, began.elapsed())
}

struct Sent {
    done: BoxFuture<'static, std::result::Result<(), SftpError>>,
    length: usize,
    at: Instant,
}

/// A file being written.
struct Writing {
    pace: Pace,
    open: Arc<Open>,
    at: u64,
    unflushed: u64,
    asked: VecDeque<Sent>,
    under_way: usize,
}

impl Writing {
    /// Sends a piece, and waits for earlier ones when enough is under way.
    async fn send(&mut self, piece: Bytes) -> std::result::Result<(), NotWritten> {
        while !self.asked.is_empty() && self.under_way + piece.len() > self.pace.allowed {
            self.confirm().await?;
        }
        let files = &self.open.files;
        let length = piece.remaining();
        let sent = files
            .raw
            .write_nowait(self.open.handle(), self.at, &piece)
            .map_err(|error| self.refused(error))?;
        self.queue(length, async move { sent.await.map(drop) });
        self.at += length as u64;
        self.unflushed += length as u64;
        if self.open.files.flushes && self.unflushed >= FLUSH_EVERY {
            self.unflushed = 0;
            let open = Arc::clone(&self.open);
            // Sent when it is waited for, which is after the data before it
            // is confirmed.
            self.queue(0, async move {
                open.files.raw.fsync(open.handle()).await.map(drop)
            });
        }
        Ok(())
    }

    fn queue(
        &mut self,
        length: usize,
        done: impl Future<Output = std::result::Result<(), SftpError>> + Send + 'static,
    ) {
        self.under_way += length;
        self.asked.push_back(Sent {
            done: Box::pin(done),
            length,
            at: Instant::now(),
        });
    }

    fn refused(&self, error: SftpError) -> NotWritten {
        NotWritten::Refused {
            no: match self.open.files.hear::<()>(Err(error)) {
                Err(no) => no,
                Ok(()) => No::Said(StatusCode::Failure),
            },
            written: self.at,
        }
    }

    async fn confirm(&mut self) -> std::result::Result<(), NotWritten> {
        if let Some(sent) = self.asked.pop_front() {
            sent.done.await.map_err(|error| self.refused(error))?;
            self.under_way = self.under_way.saturating_sub(sent.length);
            if sent.length > 0 {
                self.pace.answered(sent.length, sent.at.elapsed());
            }
        }
        Ok(())
    }

    async fn finish(&mut self) -> std::result::Result<(), NotWritten> {
        while !self.asked.is_empty() {
            self.confirm().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_line_earns_more_and_a_slow_one_less() {
        let mut pace = Pace::new(LARGE_PIECE);
        assert_eq!(pace.piece(), SMALL_PIECE);
        for _ in 0..200 {
            pace.answered(pace.piece(), Duration::from_millis(20));
        }
        assert_eq!(pace.allowed, UNDER_WAY);
        assert_eq!(pace.piece(), LARGE_PIECE);
        for _ in 0..20 {
            pace.answered(pace.piece(), Duration::from_secs(5));
        }
        assert_eq!(pace.allowed, SMALL_PIECE);
        assert_eq!(pace.piece(), SMALL_PIECE);
    }

    #[test]
    fn a_server_with_a_small_limit_gets_small_pieces() {
        let mut pace = Pace::new(1_000);
        pace.answered(1_000, Duration::ZERO);
        assert_eq!(pace.piece(), 1_000);
    }

    #[test]
    fn a_request_to_copy_is_laid_out_as_the_draft_says() {
        let request = copy_request(&SftpHandle::from(b"ab"), &SftpHandle::from(b"c"), 1, 2);
        assert_eq!(
            request,
            [
                0, 0, 0, 2, b'a', b'b', 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1,
                b'c', 0, 0, 0, 0, 0, 0, 0, 1,
            ]
        );
    }
}

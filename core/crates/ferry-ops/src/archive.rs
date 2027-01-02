//! Zip archives (SPEC §9.1): browse one as a folder, extract it, make one.
//!
//! The container is read and written by the `zip` crate (MIT), with DEFLATE
//! through `flate2`'s pure-Rust backend. That crate is synchronous and
//! wants a seekable reader, so both directions run on the blocking pool and
//! are bridged with bounded channels:
//!
//! * **Reading.** A zip's index is at its end and its entries are anywhere.
//!   [`StoreReader`] gives the crate a seekable view of a file in any store
//!   by fetching 256 KB blocks with ranged reads. Nothing is downloaded
//!   whole and nothing is extracted to look inside.
//! * **Writing.** The crate's streaming writer needs no seeking: sizes go
//!   after each entry. Its output is a stream that becomes the body of one
//!   write to the destination store, so a zip of any size is made in
//!   constant memory, and appears under its name only when complete.
//!
//! # What an archive may not do
//!
//! An entry's name is text chosen by whoever made the archive. Before it is
//! used as a path it must be a plain relative path: no `..`, no leading
//! slash, no drive letter, no NUL (the "zip slip" family). An entry that is
//! not is **refused and reported, never repaired**; so is a symbolic link,
//! and so is an encrypted entry (passwords are later work). An entry that
//! unpacks to more bytes than it declared is cut off as corrupt.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use ferry_db::{ClashPolicy, LocationId, Transfer, TransferKind};
use ferry_store::{
    Ability, Body, ByteRange, ByteStream, CancelToken, Entry, Error, ErrorKind, Reason, RelPath,
    Result, Store, StoreExt, Timestamp, WriteOptions,
};
use futures_util::{StreamExt, stream};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::browse::{SortSpec, sort_items};
use crate::error::{OpsError, OpsResult, rel};
use crate::names::{civil, from_civil, is_temporary, numbered_name, split_extension};
use crate::ops::{CHUNK, Ops};
use crate::queue::{ClashChoice, Job, JobControl, JobPhase, JobSink, Settled, Tree, uncarriable};
use crate::transfer::{Meter, is_late_clash, metered, write_safely};
use crate::types::{FileStamp, Item, ItemKind, ItemRef};

/// Why an entry cannot be extracted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// Its name is not a plain relative path.
    UnsafeName,
    /// It is a symbolic link.
    Link,
    /// It is encrypted.
    Encrypted,
}

impl Problem {
    fn error(self) -> Error {
        match self {
            Self::UnsafeName => Error::unsupported(
                "the entry's name would put it outside the folder being extracted into",
            )
            .with_reason(Reason::InvalidPath),
            Self::Link => Error::unsupported("links in archives are not extracted")
                .with_reason(Reason::IsALink),
            Self::Encrypted => Error::unsupported("the entry is encrypted"),
        }
    }
}

/// One entry of an archive's index.
#[derive(Clone, Debug)]
pub(crate) struct ZipEntry {
    index: usize,
    /// The name as text, for reports.
    shown: String,
    /// The name as a safe path, when it is one.
    path: Option<RelPath>,
    is_dir: bool,
    size: u64,
    modified: Option<i64>,
    problem: Option<Problem>,
}

/// An archive's index, read once.
#[derive(Debug, Default)]
pub(crate) struct ZipIndex {
    entries: Vec<ZipEntry>,
}

/// The indexes of the archives looked into most recently.
#[derive(Default)]
pub(crate) struct IndexCache {
    held: Mutex<VecDeque<HeldIndex>>,
}

/// An archive, the stamp it had when its index was read, and the index.
type HeldIndex = (LocationId, String, FileStamp, Arc<ZipIndex>);

const INDEXES_KEPT: usize = 4;

/// One folder inside an archive.
#[derive(Clone, Debug)]
pub struct ArchiveListing {
    /// The archive.
    pub archive: ItemRef,
    /// The folder inside it. Empty for its top level.
    pub path: String,
    /// The rows. **Their paths are paths inside the archive**, to hand to
    /// [`Ops::extract`] or [`Ops::open_archive_entry`]; nothing is at those
    /// paths in the location.
    pub items: Vec<Item>,
    /// Entries of the whole archive that cannot be shown or extracted
    /// because their names are unsafe.
    pub refused: u32,
}

// ------------------------------------------------------------ entry names

/// Turns an entry's raw name into text. The UTF-8 flag is not trusted
/// either way: many tools write UTF-8 without setting it. Bytes that are
/// valid UTF-8 are UTF-8; anything else is the format's original code page
/// 437, as decoded by the `zip` crate.
fn decode_name(raw: &[u8], as_cp437: Option<String>) -> String {
    match std::str::from_utf8(raw) {
        Ok(name) => name.to_owned(),
        Err(_) => as_cp437.unwrap_or_else(|| String::from_utf8_lossy(raw).into_owned()),
    }
}

/// An entry's name as a path that cannot leave the folder it is extracted
/// into, or `None`.
///
/// Backslashes are separators here: archives made on Windows use them, and
/// reading them as part of a name would let `..\..\x` through to a store
/// that treats them as separators.
pub(crate) fn safe_entry_path(name: &str) -> Option<RelPath> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') || name.contains('\0') {
        return None;
    }
    let mut segments = Vec::new();
    for segment in name.split('/') {
        match segment {
            // `./a`, `a//b` and a folder's trailing slash say nothing.
            "" | "." => {}
            ".." => return None,
            _ => segments.push(segment),
        }
    }
    // A drive letter: `C:` first, or `C:name`.
    let first = segments.first()?;
    if first.as_bytes().get(1) == Some(&b':') && first.as_bytes()[0].is_ascii_alphabetic() {
        return None;
    }
    RelPath::from_segments(segments).ok()
}

fn dos_time(modified: Option<Timestamp>) -> DateTime {
    modified
        .and_then(|at| {
            let (year, month, day, hour, minute, second) = civil(at.as_millis());
            DateTime::from_date_and_time(
                u16::try_from(year).ok()?,
                u8::try_from(month).ok()?,
                u8::try_from(day).ok()?,
                u8::try_from(hour).ok()?,
                u8::try_from(minute).ok()?,
                u8::try_from(second).ok()?,
            )
            .ok()
        })
        .unwrap_or_default()
}

fn unix_time(at: Option<DateTime>) -> Option<i64> {
    let at = at?;
    at.is_valid().then(|| {
        from_civil(
            i64::from(at.year()),
            u32::from(at.month()),
            u32::from(at.day()),
            u32::from(at.hour()),
            u32::from(at.minute()),
            u32::from(at.second()),
        )
    })
}

/// File types that are already compressed: stored as they are, because
/// deflating them again costs battery and saves nothing.
fn already_compressed(name: &str) -> bool {
    matches!(
        crate::names::extension(name).as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "heic"
            | "heif"
            | "webp"
            | "avif"
            | "mp4"
            | "mov"
            | "m4v"
            | "mkv"
            | "webm"
            | "mp3"
            | "m4a"
            | "aac"
            | "ogg"
            | "opus"
            | "flac"
            | "zip"
            | "gz"
            | "tgz"
            | "bz2"
            | "xz"
            | "zst"
            | "7z"
            | "rar"
            | "docx"
            | "xlsx"
            | "pptx"
            | "epub"
            | "jar"
            | "apk"
            | "ipa"
    )
}

fn zip_error(error: zip::result::ZipError) -> Error {
    use zip::result::ZipError;
    match error {
        ZipError::Io(error) => io_error(error),
        ZipError::InvalidArchive(why) => Error::corrupt(format!("not a valid zip: {why}")),
        ZipError::UnsupportedArchive(why) => {
            Error::unsupported(format!("this zip is not supported: {why}"))
        }
        ZipError::FileNotFound => Error::not_found("no such entry in the archive"),
        ZipError::InvalidPassword => Error::unsupported("the entry is encrypted"),
        other => Error::unsupported(format!("this zip is not supported: {other}")),
    }
}

/// An I/O error from the bridge carries the store's own error inside it,
/// so `Unreachable` stays `Unreachable` and `Cancelled` stays `Cancelled`.
fn io_error(error: io::Error) -> Error {
    if let Some(inner) = error.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
        return inner.clone();
    }
    match error.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidInput => {
            Error::corrupt(format!("the zip is damaged: {error}"))
        }
        _ => Error::from_io(error),
    }
}

// ----------------------------------------------------------------- reading

const BLOCK: u64 = 256 * 1024;
const BLOCKS_KEPT: usize = 8;

/// A seekable, blocking view of a file in a store, for the `zip` crate.
/// Runs on the blocking pool and fetches blocks with ranged reads.
struct StoreReader {
    runtime: Handle,
    store: Arc<dyn Store>,
    path: RelPath,
    size: u64,
    position: u64,
    blocks: VecDeque<(u64, Bytes)>,
    token: CancelToken,
}

impl StoreReader {
    fn block(&mut self, number: u64) -> io::Result<Bytes> {
        if let Some((_, bytes)) = self.blocks.iter().find(|(n, _)| *n == number) {
            return Ok(bytes.clone());
        }
        let offset = number * BLOCK;
        let length = BLOCK.min(self.size - offset);
        let (store, path, token) = (&self.store, &self.path, &self.token);
        let bytes = self
            .runtime
            .block_on(token.run(store.read_range(path, ByteRange::new(offset, length))))
            .map_err(io::Error::other)?;
        if bytes.len() as u64 != length {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the store returned a short range",
            ));
        }
        self.blocks.push_back((number, bytes.clone()));
        while self.blocks.len() > BLOCKS_KEPT {
            self.blocks.pop_front();
        }
        Ok(bytes)
    }
}

impl Read for StoreReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let number = self.position / BLOCK;
        let block = self.block(number)?;
        let start = usize::try_from(self.position - number * BLOCK).unwrap_or(usize::MAX);
        let n = buf.len().min(block.len().saturating_sub(start));
        buf[..n].copy_from_slice(&block[start..start + n]);
        self.position += n as u64;
        Ok(n)
    }
}

impl Seek for StoreReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.size.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        };
        self.position = target.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a seek before the start")
        })?;
        Ok(self.position)
    }
}

struct ReadRequest {
    index: usize,
    declared: u64,
    reply: mpsc::Sender<Result<Bytes>>,
}

/// An open archive: its index, and a worker that unpacks entries on
/// request, one at a time.
pub(crate) struct ZipReader {
    pub(crate) index: Arc<ZipIndex>,
    requests: mpsc::Sender<ReadRequest>,
}

impl ZipReader {
    pub(crate) async fn open(
        store: &Arc<dyn Store>,
        path: &RelPath,
        token: &CancelToken,
    ) -> Result<Self> {
        let entry = token.run(store.stat(path)).await?;
        if let Some(damaged) = uncarriable(&entry).filter(|_| entry.damaged) {
            return Err(damaged);
        }
        let Some(size) = entry.size.filter(|_| entry.is_file()) else {
            return Err(
                Error::unsupported("only a file can be opened as an archive").with_path(path),
            );
        };
        let reader = StoreReader {
            runtime: Handle::current(),
            store: Arc::clone(store),
            path: path.clone(),
            size,
            position: 0,
            blocks: VecDeque::new(),
            token: token.clone(),
        };
        let (opened, index) = oneshot::channel();
        let (requests, mut asked) = mpsc::channel::<ReadRequest>(1);
        tokio::task::spawn_blocking(move || {
            let mut archive = match ZipArchive::new(reader) {
                Ok(archive) => archive,
                Err(error) => {
                    let _ = opened.send(Err(zip_error(error)));
                    return;
                }
            };
            if opened.send(Ok(read_index(&archive))).is_err() {
                return;
            }
            while let Some(request) = asked.blocking_recv() {
                unpack(&mut archive, &request);
            }
        });
        let index = token
            .run(async {
                index
                    .await
                    .map_err(|_| Error::internal("the archive reader stopped"))?
            })
            .await
            .map_err(|error| error.or_path(path))?;
        Ok(Self {
            index: Arc::new(index),
            requests,
        })
    }

    /// The unpacked bytes of one entry.
    fn read(&self, entry: &ZipEntry) -> ByteStream {
        let (reply, pieces) = mpsc::channel(2);
        let request = ReadRequest {
            index: entry.index,
            declared: entry.size,
            reply,
        };
        let requests = self.requests.clone();
        let opened = async move {
            requests
                .send(request)
                .await
                .map_err(|_| Error::internal("the archive reader stopped"))?;
            Ok::<_, Error>(stream::unfold(pieces, |mut pieces| async move {
                pieces.recv().await.map(|piece| (piece, pieces))
            }))
        };
        Box::pin(futures_util::TryStreamExt::try_flatten(stream::once(
            opened,
        )))
    }
}

fn read_index<R: Read + Seek>(archive: &ZipArchive<R>) -> ZipIndex {
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let Ok(file) = archive.by_index_data(index) else {
            continue;
        };
        let shown = decode_name(
            file.name_raw(),
            file.name().ok().map(|name| name.into_owned()),
        );
        let path = safe_entry_path(&shown);
        let problem = if path.is_none() {
            Some(Problem::UnsafeName)
        } else if file.is_symlink() {
            Some(Problem::Link)
        } else if file.encrypted() {
            Some(Problem::Encrypted)
        } else {
            None
        };
        entries.push(ZipEntry {
            index,
            is_dir: file.is_dir() || shown.ends_with(['/', '\\']),
            size: file.size(),
            modified: unix_time(file.last_modified()),
            shown,
            path,
            problem,
        });
    }
    ZipIndex { entries }
}

/// Unpacks one entry into a channel, in 1 MB pieces. Runs on the blocking
/// pool; a full channel is what holds it back.
fn unpack<R: Read + Seek>(archive: &mut ZipArchive<R>, request: &ReadRequest) {
    let mut file = match archive.by_index(request.index) {
        Ok(file) => file,
        Err(error) => {
            let _ = request.reply.blocking_send(Err(zip_error(error)));
            return;
        }
    };
    let mut unpacked = 0u64;
    loop {
        let mut piece = vec![0u8; CHUNK];
        let mut filled = 0;
        let read = loop {
            match file.read(&mut piece[filled..]) {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    filled += n;
                    if filled == piece.len() {
                        break Ok(());
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => break Err(io_error(error)),
            }
        };
        if let Err(error) = read {
            let _ = request.reply.blocking_send(Err(error));
            return;
        }
        if filled == 0 {
            return;
        }
        unpacked += filled as u64;
        if unpacked > request.declared {
            // More than it said it held: a bomb, or damage. Either way stop.
            let error = Error::corrupt("the entry unpacks to more than its declared size")
                .with_reason(Reason::SizeMismatch);
            let _ = request.reply.blocking_send(Err(error));
            return;
        }
        piece.truncate(filled);
        if request.reply.blocking_send(Ok(Bytes::from(piece))).is_err() {
            // Nobody is reading any more.
            return;
        }
    }
}

// ----------------------------------------------------------------- writing

enum ZipCommand {
    File {
        name: String,
        modified: Option<Timestamp>,
        size: Option<u64>,
    },
    Folder {
        name: String,
        modified: Option<Timestamp>,
    },
    Data(Bytes),
    Finish,
}

/// Buffers the writer's output and sends it down a channel in pieces.
struct ChannelWriter {
    out: mpsc::Sender<Result<Bytes>>,
    buffer: Vec<u8>,
}

impl ChannelWriter {
    fn send(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let piece = Bytes::from(std::mem::take(&mut self.buffer));
        self.out
            .blocking_send(Ok(piece))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the upload stopped"))
    }
}

impl Write for ChannelWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() >= 256 * 1024 {
            self.send()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // Deliberately not sent on: the zip writer flushes often, and tiny
        // pieces would make a slow upload.
        Ok(())
    }
}

/// Starts a zip writer on the blocking pool. Commands go in; the bytes of
/// the archive come out as a stream. If the commands stop without
/// [`ZipCommand::Finish`], the stream ends in an error, so a half-made
/// archive can never be taken for a whole one.
fn start_zip_writer(force_zip64: bool) -> (mpsc::Sender<ZipCommand>, ByteStream) {
    let (commands, mut asked) = mpsc::channel::<ZipCommand>(4);
    let (out, pieces) = mpsc::channel::<Result<Bytes>>(4);
    let poison = out.clone();
    tokio::task::spawn_blocking(move || {
        let options = |name: &str, modified: Option<Timestamp>, size: Option<u64>| {
            let method = if already_compressed(name) {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            // Sizes of 4 GB and over need the zip64 form, and a streamed
            // entry must say so before its first byte.
            let large = force_zip64 || size.is_none_or(|size| size >= u64::from(u32::MAX));
            SimpleFileOptions::default()
                .compression_method(method)
                .last_modified_time(dos_time(modified))
                .unix_permissions(0o644)
                .large_file(large)
        };
        let made = (|| -> Result<()> {
            let mut writer = ZipWriter::new_stream(ChannelWriter {
                out,
                buffer: Vec::with_capacity(256 * 1024),
            });
            loop {
                match asked.blocking_recv() {
                    Some(ZipCommand::File {
                        name,
                        modified,
                        size,
                    }) => writer
                        .start_file(name.as_str(), options(&name, modified, size))
                        .map_err(zip_error)?,
                    Some(ZipCommand::Folder { name, modified }) => writer
                        .add_directory(
                            name.as_str(),
                            SimpleFileOptions::default()
                                .last_modified_time(dos_time(modified))
                                .unix_permissions(0o755),
                        )
                        .map_err(zip_error)?,
                    Some(ZipCommand::Data(bytes)) => writer.write_all(&bytes).map_err(io_error)?,
                    Some(ZipCommand::Finish) => {
                        let mut inner = writer.finish().map_err(zip_error)?.into_inner();
                        return inner.send().map_err(io_error);
                    }
                    None => return Err(Error::cancelled()),
                }
            }
        })();
        if let Err(error) = made {
            let _ = poison.blocking_send(Err(error));
        }
    });
    let output = stream::unfold(pieces, |mut pieces| async move {
        pieces.recv().await.map(|piece| (piece, pieces))
    });
    (commands, Box::pin(output))
}

// --------------------------------------------------------------------- api

/// Archives (ARCHITECTURE §9.2: Operations, compress and extract).
impl Ops {
    /// One folder inside a zip, without extracting anything (SPEC §9.1:
    /// a zip opens as a read-only folder). Works on any store that can
    /// read a range of a file; only the archive's index is fetched.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the file is not a zip; `NotFound` when the folder is
    /// not in it.
    pub async fn list_archive(
        &self,
        archive: &ItemRef,
        inner: &str,
        sort: SortSpec,
    ) -> OpsResult<ArchiveListing> {
        let dir = rel(inner)?;
        let index = self
            .archive_index(archive, &CancelToken::new())
            .await
            .map_err(|error| OpsError::from(error).in_location(archive.location))?;
        // An archive need not list its folders; any path with something
        // below it is one.
        let mut rows: BTreeMap<String, Item> = BTreeMap::new();
        let mut refused = 0u32;
        let mut exists = dir.is_root();
        for entry in &index.entries {
            let Some(path) = &entry.path else {
                refused += 1;
                continue;
            };
            if *path == dir && entry.is_dir {
                exists = true;
            }
            let Some(tail) = path.strip_prefix(&dir).filter(|tail| !tail.is_root()) else {
                continue;
            };
            exists = true;
            let Some(name) = tail.segments().next() else {
                continue;
            };
            let direct = tail.depth() == 1;
            let folder = !direct || entry.is_dir;
            let Ok(child) = dir.join(name) else { continue };
            let row = rows.entry(name.to_owned()).or_insert_with(|| Item {
                location: archive.location,
                path: child.as_str().to_owned(),
                name: name.to_owned(),
                kind: if folder {
                    ItemKind::Folder
                } else {
                    ItemKind::File
                },
                size: None,
                modified: None,
                version: None,
                store_id: None,
                hidden: name.starts_with('.'),
                read_only: true,
                extension: if folder {
                    String::new()
                } else {
                    crate::names::extension(name)
                },
                mark: None,
                source: None,
                damaged: false,
            });
            if direct {
                row.modified = entry.modified;
                if !entry.is_dir {
                    row.size = Some(entry.size);
                    if entry.problem == Some(Problem::Link) {
                        row.kind = ItemKind::Link;
                    }
                }
            }
        }
        if !exists {
            return Err(OpsError::from(Error::not_found_at(&dir)));
        }
        Ok(ArchiveListing {
            archive: archive.clone(),
            path: inner.to_owned(),
            items: sort_items(rows.into_values().collect(), sort),
            refused,
        })
    }

    /// Unpacks one file of an archive to app storage so a viewer can open
    /// it by path, and returns that path. The file is removed with the
    /// other working copies after seven days.
    ///
    /// # Errors
    ///
    /// `NotFound` when the entry is not in the archive; `Unsupported` when
    /// it is one that is refused (unsafe name, link, encrypted).
    pub async fn open_archive_entry(
        &self,
        archive: &ItemRef,
        entry: &str,
        token: &CancelToken,
    ) -> OpsResult<std::path::PathBuf> {
        let wanted = rel(entry)?;
        let store = self.store(archive.location).await?;
        let reader = ZipReader::open(&store, &rel(&archive.path)?, token).await?;
        let found = reader
            .index
            .entries
            .iter()
            .find(|e| e.path.as_ref() == Some(&wanted) && !e.is_dir)
            .ok_or_else(|| Error::not_found_at(&wanted))?;
        if let Some(problem) = found.problem {
            return Err(problem.error().with_path(&wanted).into());
        }
        let dir = self
            .inner
            .config
            .scratch_dir
            .join(format!("zip-{}", self.scratch_id()));
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(Error::from_io)?;
        let local = dir.join(wanted.name());
        let written = async {
            let mut pieces = token.guard_bytes(reader.read(found));
            let mut file = tokio::fs::File::create(&local)
                .await
                .map_err(Error::from_io)?;
            while let Some(piece) = pieces.next().await {
                tokio::io::AsyncWriteExt::write_all(&mut file, &piece?)
                    .await
                    .map_err(Error::from_io)?;
            }
            tokio::io::AsyncWriteExt::flush(&mut file)
                .await
                .map_err(Error::from_io)
        }
        .await;
        if let Err(error) = written {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return Err(error.into());
        }
        Ok(local)
    }

    /// Queues making a zip of `paths` (SPEC §9.1). With `dest` `None` the
    /// zip goes beside the selection: `<name>.zip` for one item,
    /// `Archive.zip` for several, numbered if that is taken.
    ///
    /// # Errors
    ///
    /// As [`Ops::copy`]; also when the destination cannot be looked at to
    /// choose a free name.
    pub async fn compress(
        &self,
        location: LocationId,
        paths: Vec<String>,
        dest: Option<ItemRef>,
    ) -> OpsResult<Job> {
        let Some(first) = paths.first() else {
            return Err(OpsError::new(ErrorKind::Unsupported, "nothing is selected"));
        };
        let dest = match dest {
            Some(dest) => dest,
            None => {
                let first = rel(first)?;
                let name = if paths.len() == 1 && !first.is_root() {
                    format!("{}.zip", first.name())
                } else {
                    "Archive.zip".to_owned()
                };
                let wanted = first.parent().unwrap_or_default().join(name)?;
                let store = self.store(location).await?;
                ItemRef::new(location, free_path(&*store, &wanted, false).await?.as_str())
            }
        };
        self.enqueue(
            TransferKind::Compress,
            location,
            paths,
            Some((dest.location, &dest.path)),
            ClashPolicy::Skip,
        )
    }

    /// Queues extracting a zip (SPEC §9.1). `entries` chooses what: paths
    /// inside the archive, each taken with everything below it; empty for
    /// all of it. With `dest` `None` the archive is extracted into a new
    /// folder beside it, named after it.
    ///
    /// Entries whose names are unsafe, links and encrypted entries are
    /// refused one by one and reported in the job's report; the rest are
    /// extracted.
    ///
    /// # Errors
    ///
    /// As [`Ops::copy`].
    pub async fn extract(
        &self,
        archive: &ItemRef,
        entries: Vec<String>,
        dest: Option<ItemRef>,
        clash: ClashPolicy,
    ) -> OpsResult<Job> {
        let zip = rel(&archive.path)?;
        for entry in &entries {
            rel(entry)?;
        }
        let dest = match dest {
            Some(dest) => dest,
            None => {
                let (stem, _) = split_extension(zip.name());
                let wanted = zip.parent().unwrap_or_default().join(stem)?;
                let store = self.store(archive.location).await?;
                let free = free_path(&*store, &wanted, true).await?;
                ItemRef::new(archive.location, free.as_str())
            }
        };
        let mut paths = vec![archive.path.clone()];
        paths.extend(entries);
        self.enqueue(
            TransferKind::Extract,
            archive.location,
            paths,
            Some((dest.location, &dest.path)),
            clash,
        )
    }

    // ------------------------------------------------------------ internals

    async fn archive_index(&self, archive: &ItemRef, token: &CancelToken) -> Result<Arc<ZipIndex>> {
        let path = rel(&archive.path)?;
        let store = self.store(archive.location).await?;
        let stamp = FileStamp::of(&token.run(store.stat(&path)).await?);
        {
            let held = self
                .inner
                .archives
                .held
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some((_, _, _, index)) =
                held.iter().find(|(location, held_path, held_stamp, _)| {
                    *location == archive.location
                        && *held_path == archive.path
                        && *held_stamp == stamp
                })
            {
                return Ok(Arc::clone(index));
            }
        }
        let index = ZipReader::open(&store, &path, token).await?.index;
        let mut held = self
            .inner
            .archives
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.retain(|(location, held_path, _, _)| {
            !(*location == archive.location && *held_path == archive.path)
        });
        held.push_back((
            archive.location,
            archive.path.clone(),
            stamp,
            Arc::clone(&index),
        ));
        while held.len() > INDEXES_KEPT {
            held.pop_front();
        }
        Ok(index)
    }

    pub(crate) async fn run_compress(
        &self,
        row: &Transfer,
        control: &Arc<JobControl>,
    ) -> Result<()> {
        let token = &control.token;
        let (Some(src_location), Some(dst_location), Some(dest_path)) = (
            row.source_location,
            row.dest_location,
            row.dest_path.as_deref(),
        ) else {
            return Err(Error::internal(
                "a compress needs a source and a destination",
            ));
        };
        let target = rel(dest_path)?;
        let src = token.run(self.store(src_location)).await?;
        let dst = token.run(self.store(dst_location)).await?;
        if !dst.abilities().has(Ability::Write) {
            return Err(Error::missing_ability("be written to").with_path(&target));
        }

        let mut trees = Vec::new();
        let mut names = HashSet::new();
        for path in &row.source_paths {
            let path = rel(path)?;
            control.set_current(&path);
            let root = match token.run(src.stat(&path)).await {
                Ok(root) => root,
                Err(error) => {
                    self.item_failed(control, &path, error)?;
                    continue;
                }
            };
            if root.path.is_root() {
                self.item_failed(
                    control,
                    &path,
                    Error::unsupported("a location's root has no name to archive under"),
                )?;
                continue;
            }
            if !names.insert(root.name().to_owned()) {
                let error = Error::conflict("two selected items have the same name")
                    .with_reason(Reason::AlreadyExists);
                self.item_failed(control, &path, error)?;
                continue;
            }
            let below = if root.is_folder() {
                let mut walk = token.guard_entries(token.run(src.walk(&root.path)).await?);
                let mut below = Vec::new();
                while let Some(entry) = walk.next().await {
                    let entry = entry?;
                    // Not the archive being written, and none of our own
                    // temporary files.
                    let is_target = src_location == dst_location && entry.path == target;
                    if !is_temporary(entry.name()) && !is_target {
                        below.push(entry);
                    }
                }
                below
            } else {
                Vec::new()
            };
            trees.push(Tree { root, below });
        }
        let files: u64 = trees.iter().map(|tree| tree.files().count() as u64).sum();
        let bytes: u64 = trees
            .iter()
            .flat_map(Tree::files)
            .map(|entry| entry.size.unwrap_or(0))
            .sum();
        control.set_totals(files, bytes);
        control.set_phase(JobPhase::Working);
        self.progress(control, true);

        // The name was free when the job was queued. If something is there
        // now it is this job's own earlier attempt only when the job has
        // run before; anything else is not ours to replace.
        let replacing = match token.run(dst.try_stat(&target)).await? {
            Some(existing) if row.started_at.is_some() && existing.is_file() => Some(existing),
            Some(_) => return Err(crate::immediate::taken(&target)),
            None => None,
        };

        let (commands, output) = start_zip_writer(self.inner.config.force_zip64);
        let scratch = self.scratch_id();
        let upload = write_safely(
            &dst,
            &target,
            Body::from_stream(output),
            WriteOptions::new(),
            replacing.as_ref(),
            token,
            &scratch,
        );
        let feed = async {
            // Owned here, so that leaving this block for any reason closes
            // the channel and ends the writer.
            let commands = commands;
            let send = |command: ZipCommand| async {
                commands
                    .send(command)
                    .await
                    .map_err(|_| Error::unreachable("the archive could not be written"))
            };
            for tree in &trees {
                let top = tree.root.path.parent().unwrap_or_default();
                for entry in std::iter::once(&tree.root).chain(&tree.below) {
                    token.check()?;
                    let Some(name) = entry.path.strip_prefix(&top) else {
                        continue;
                    };
                    let size = entry.size.unwrap_or(0);
                    if entry.is_folder() {
                        send(ZipCommand::Folder {
                            name: format!("{name}/"),
                            modified: entry.modified,
                        })
                        .await?;
                        continue;
                    }
                    control.set_current(&entry.path);
                    if let Some(error) = uncarriable(entry) {
                        control.file_finished(size);
                        self.item_failed(control, &entry.path, error)?;
                        continue;
                    }
                    // Open first: a file that cannot be read is left out
                    // and reported, and the archive stays whole.
                    let opened = token.run(src.read(&entry.path, None)).await;
                    let source = match opened {
                        Ok(source) => source,
                        Err(error) => {
                            control.file_finished(size);
                            self.item_failed(control, &entry.path, error)?;
                            continue;
                        }
                    };
                    send(ZipCommand::File {
                        name: name.as_str().to_owned(),
                        modified: entry.modified,
                        size: entry.size,
                    })
                    .await?;
                    let sink = Arc::new(JobSink {
                        ops: self.clone(),
                        control: Arc::clone(control),
                    });
                    let meter = Meter::new(Some(sink), false);
                    let mut pieces = metered(source, &meter, token);
                    while let Some(piece) = pieces.next().await {
                        // A read that breaks here has already put half an
                        // entry in the archive: the job stops.
                        let piece = piece.map_err(|error| error.or_path(&entry.path));
                        match piece {
                            Ok(piece) => send(ZipCommand::Data(piece)).await?,
                            Err(error) => {
                                meter.settle();
                                return Err(error);
                            }
                        }
                    }
                    meter.settle();
                    control.handled();
                    control.file_finished(size);
                    self.progress(control, false);
                }
            }
            send(ZipCommand::Finish).await
        };
        let (uploaded, fed) = tokio::join!(upload, feed);
        // The feed's error is the cause; the upload's is its echo.
        fed?;
        uploaded?;
        control.created(ItemRef::new(dst_location, target.as_str()));
        self.folder_changed(dst_location, target.parent().unwrap_or_default().as_str());
        Ok(())
    }

    pub(crate) async fn run_extract(
        &self,
        row: &Transfer,
        control: &Arc<JobControl>,
        resumed: bool,
    ) -> Result<()> {
        let token = &control.token;
        let (Some(src_location), Some(dst_location), Some(dest_path), Some(zip_path)) = (
            row.source_location,
            row.dest_location,
            row.dest_path.as_deref(),
            row.source_paths.first(),
        ) else {
            return Err(Error::internal(
                "an extract needs an archive and a destination",
            ));
        };
        let dest_dir = rel(dest_path)?;
        let zip_path = rel(zip_path)?;
        let chosen: Vec<RelPath> = row.source_paths[1..]
            .iter()
            .map(|path| rel(path))
            .collect::<Result<_>>()?;
        let src = token.run(self.store(src_location)).await?;
        let dst = token.run(self.store(dst_location)).await?;
        if !dst.abilities().has(Ability::Write) {
            return Err(Error::missing_ability("be written to").with_path(&dest_dir));
        }
        control.set_current(&zip_path);
        let reader = ZipReader::open(&src, &zip_path, token).await?;

        // What to extract, and where each entry lands. A chosen item lands
        // at the top of the destination, with what is below it under it.
        let mut work: Vec<(&ZipEntry, Option<RelPath>)> = Vec::new();
        for entry in &reader.index.entries {
            let Some(path) = &entry.path else {
                if chosen.is_empty() {
                    work.push((entry, None));
                }
                continue;
            };
            if chosen.is_empty() {
                work.push((entry, Some(dest_dir.join_path(path))));
                continue;
            }
            if let Some(root) = chosen.iter().find(|root| path.starts_with(root)) {
                let top = root.parent().unwrap_or_default();
                if let Some(tail) = path.strip_prefix(&top) {
                    work.push((entry, Some(dest_dir.join_path(&tail))));
                }
            }
        }
        let files = work.iter().filter(|(entry, _)| !entry.is_dir).count() as u64;
        let bytes: u64 = work
            .iter()
            .filter(|(entry, _)| !entry.is_dir)
            .map(|(entry, _)| entry.size)
            .sum();
        control.set_totals(files, bytes);
        control.set_phase(JobPhase::Working);
        self.progress(control, true);

        token.run(dst.create_dir(&dest_dir)).await?;
        control.created(ItemRef::new(dst_location, dest_dir.as_str()));
        let mut seen: HashSet<RelPath> = HashSet::new();
        let case_sensitive = dst.abilities().has(Ability::CaseSensitive);
        for (entry, target) in work {
            token.check()?;
            // What a failure of this entry is reported against.
            let reported = entry
                .path
                .clone()
                .or_else(|| RelPath::new("unsafe entry").ok())
                .unwrap_or_default();
            let refused = match (&target, entry.problem) {
                (_, Some(problem)) => Some(problem.error()),
                (None, None) => Some(Problem::UnsafeName.error()),
                (Some(_), None) => None,
            };
            let (Some(target), None) = (target, &refused) else {
                if !entry.is_dir {
                    control.file_finished(entry.size);
                }
                let error = refused.unwrap_or_else(|| Problem::UnsafeName.error());
                // Say which entry: its name as written may be no path at all.
                let named = Error::new(
                    error.kind(),
                    format!("{}: {}", error.message(), entry.shown),
                );
                let named = match error.reason() {
                    Some(reason) => named.with_reason(reason),
                    None => named,
                };
                self.item_failed(control, &reported, named)?;
                continue;
            };
            if entry.is_dir {
                if let Err(error) = token.run(dst.create_dir(&target)).await {
                    self.item_failed(control, &reported, error)?;
                }
                continue;
            }
            control.set_current(&reported);
            // Two entries for one name: the first is extracted, the others
            // are reported. An archive does not get to overwrite its own
            // files behind the user's back.
            if !seen.insert(target.key(case_sensitive)) {
                control.file_finished(entry.size);
                let error = Error::conflict("the archive holds this name more than once")
                    .with_reason(Reason::AlreadyExists);
                self.item_failed(control, &reported, error)?;
                continue;
            }
            let outcome = self
                .extract_entry(
                    control,
                    &reader,
                    entry,
                    &dst,
                    dst_location,
                    src_location,
                    target,
                    resumed,
                )
                .await;
            control.file_finished(entry.size);
            match outcome {
                Ok(true) => control.handled(),
                Ok(false) => control.skipped(),
                Err(error) => self.item_failed(control, &reported, error)?,
            }
            self.progress(control, false);
        }
        self.folder_changed(dst_location, dest_dir.parent().unwrap_or_default().as_str());
        self.forget_listing(dst_location, dest_dir.as_str());
        Ok(())
    }

    /// Extracts one file. `Ok(false)` when it was skipped.
    #[allow(clippy::too_many_arguments)]
    async fn extract_entry(
        &self,
        control: &Arc<JobControl>,
        reader: &ZipReader,
        entry: &ZipEntry,
        dst: &Arc<dyn Store>,
        dst_location: LocationId,
        src_location: LocationId,
        mut target: RelPath,
        resumed: bool,
    ) -> Result<bool> {
        let token = &control.token;
        let modified = entry.modified.map(Timestamp::from_millis);
        let incoming = Entry::file(target.clone(), entry.size).with_modified(modified);
        let mine = |found: &Entry| {
            resumed
                && found.is_file()
                && found.size == Some(entry.size)
                && (!dst.abilities().has(Ability::SetModified)
                    || match (modified, found.modified) {
                        (Some(a), Some(b)) => a.same_as(b),
                        _ => true,
                    })
        };
        let mut late = 0;
        loop {
            let mut replacing = None;
            if let Some(existing) = token.run(dst.try_stat(&target)).await? {
                if mine(&existing) {
                    return Ok(false);
                }
                let choice = self
                    .settle_clash(control, &incoming, src_location, &existing, dst_location)
                    .await?;
                match choice {
                    ClashChoice::Skip => return Ok(false),
                    ClashChoice::Replace if existing.is_folder() => {
                        return Err(Error::conflict("a folder is not replaced by a file")
                            .with_reason(Reason::IsAFolder));
                    }
                    ClashChoice::Replace => replacing = Some(existing),
                    ClashChoice::KeepBoth => {
                        match self.free_name(&**dst, &target, false, token, &mine).await? {
                            Settled::Renamed(path) => target = path,
                            Settled::AlreadyThere(_) => return Ok(false),
                        }
                    }
                }
            }
            let sink = Arc::new(JobSink {
                ops: self.clone(),
                control: Arc::clone(control),
            });
            let meter = Meter::new(Some(sink), false);
            let body =
                Body::from_stream(metered(reader.read(entry), &meter, token)).with_size(entry.size);
            let mut options = WriteOptions::new().expect_size(entry.size);
            if let Some(modified) = modified {
                options = options.modified(modified);
            }
            let written = write_safely(
                dst,
                &target,
                body,
                options,
                replacing.as_ref(),
                token,
                &self.scratch_id(),
            )
            .await;
            meter.settle();
            match written {
                Ok(_) => return Ok(true),
                Err(error) if is_late_clash(&error) && late < 3 => late += 1,
                Err(error) => return Err(error),
            }
        }
    }
}

/// A free path at or beside `wanted`: the name itself, or a numbered one.
async fn free_path(store: &dyn Store, wanted: &RelPath, is_folder: bool) -> Result<RelPath> {
    if store.try_stat(wanted).await?.is_none() {
        return Ok(wanted.clone());
    }
    let parent = wanted.parent().unwrap_or_default();
    for n in 2..10_000u32 {
        let candidate = parent.join(numbered_name(wanted.name(), is_folder, n))?;
        if store.try_stat(&candidate).await?.is_none() {
            return Ok(candidate);
        }
    }
    Err(Error::conflict("no free name was found").with_path(wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_entry_names_are_refused_not_repaired() {
        for bad in [
            "../evil.txt",
            "a/../../evil.txt",
            "a/../b.txt",
            "/etc/passwd",
            "..\\..\\evil.txt",
            "C:\\Windows\\evil.dll",
            "C:evil.txt",
            "nul\0byte",
            "",
            "/",
            "./",
        ] {
            assert_eq!(safe_entry_path(bad), None, "{bad:?} must be refused");
        }
    }

    #[test]
    fn ordinary_entry_names_are_kept() {
        let path = |name: &str| safe_entry_path(name).map(|p| p.as_str().to_owned());
        assert_eq!(path("a/b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(path("./a/b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(path("folder/").as_deref(), Some("folder"));
        assert_eq!(
            path("win\\style\\name.txt").as_deref(),
            Some("win/style/name.txt")
        );
        assert_eq!(path("a//b").as_deref(), Some("a/b"));
        assert_eq!(path("dots..in..names").as_deref(), Some("dots..in..names"));
        assert_eq!(path("..hidden").as_deref(), Some("..hidden"));
    }

    #[test]
    fn names_are_utf8_when_they_can_be_and_code_page_437_otherwise() {
        assert_eq!(
            decode_name("résumé.txt".as_bytes(), Some("wrong".into())),
            "résumé.txt"
        );
        // 0x82 is é in code page 437 and is not valid UTF-8 on its own.
        assert_eq!(decode_name(&[b'r', 0x82, b's'], Some("rés".into())), "rés");
    }

    #[test]
    fn zip_times_round_trip_to_two_seconds() {
        let at = Timestamp::from_millis(from_civil(2026, 12, 22, 14, 32, 6));
        assert_eq!(unix_time(Some(dos_time(Some(at)))), Some(at.as_millis()));
        // Before the format's epoch: the writer's default, not a failure.
        let old = Timestamp::from_millis(from_civil(1975, 1, 1, 0, 0, 0));
        assert!(dos_time(Some(old)).is_valid());
    }
}

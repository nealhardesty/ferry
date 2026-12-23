//! Thumbnails (SPEC §9.6; ARCHITECTURE §9.2, "Browse").
//!
//! `ferry-ops` schedules, caches and evicts. The pictures themselves are
//! made by the app, which has the system's thumbnail service: it hands the
//! core a [`ThumbnailMaker`] once, and asks for a thumbnail a row at a
//! time. A row that leaves the screen drops its call, and the request is
//! abandoned.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_db::LocationId;
use ferry_ops::{OpsError, OpsResult, ThumbData, ThumbRequest, ThumbSize};
use ferry_store::RelPath;

use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

/// What the app is asked to make a thumbnail of.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThumbnailRequest {
    /// The location.
    pub location_id: i64,
    /// The file.
    pub path: String,
    /// A file to make the thumbnail from, as an absolute path: the file
    /// itself when it is an ordinary file on this device; for a picture on
    /// a server, a temporary copy of it, or of the preview a camera stored
    /// inside it, that the core fetched within its bounds (at most 4 MB)
    /// and removes when this call returns. When `None` and `source_bytes`
    /// is `None` too, the core fetched nothing (a video, a document, a
    /// picture too large with no preview inside): answer `None`, or read
    /// it through [`Core::read_range`] or [`Core::play_address`].
    pub local_path: Option<String>,
    /// The longest side wanted, in pixels: 256 or 1024.
    pub pixels: u32,
    /// The file is inside a vault: answer with `bytes`, and write nothing
    /// to disk (SPEC §10.5).
    pub memory_only: bool,
    /// A picture to make the thumbnail from, in memory: for a file inside
    /// a vault that is not on this device, where `local_path` cannot be
    /// given because nothing decrypted is written to disk. It is the
    /// picture itself when that is small, or the preview a camera stored
    /// inside a larger one, already carrying the picture's orientation.
    /// Decode it, scale it, answer with `bytes`.
    #[uniffi(default = None)]
    pub source_bytes: Option<Vec<u8>>,
}

/// A thumbnail the app made. One of `bytes` and `file`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThumbnailImage {
    /// The encoded picture. Keep it small: it crosses the boundary.
    pub bytes: Option<Vec<u8>>,
    /// A file the app wrote, as an absolute path. The core moves it into
    /// its cache; do not use it afterwards.
    pub file: Option<String>,
    /// The picture's extension, without a dot: `jpg`, `heic`, `png`.
    pub extension: String,
}

/// Makes thumbnails. Implemented by the app.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait ThumbnailMaker: Send + Sync {
    /// One thumbnail, no larger than asked for. `None`: there is none to
    /// be had, and the row shows a type icon.
    async fn make(&self, request: ThumbnailRequest) -> Result<Option<ThumbnailImage>, FerryError>;
}

/// A thumbnail to show. One of `path` and `bytes`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThumbnailRef {
    /// The picture in the core's cache.
    pub path: Option<String>,
    /// The picture itself, for a file inside a vault.
    pub bytes: Option<Vec<u8>>,
}

struct Provider {
    shared: std::sync::Weak<Shared>,
    maker: Arc<dyn ThumbnailMaker>,
    /// Where the sources of remote thumbnails are written for a moment.
    scratch: PathBuf,
    next: std::sync::atomic::AtomicU64,
}

/// What the app is given to make a remote file's thumbnail from.
enum Fetched {
    /// Nothing: the app decides.
    Nothing,
    /// A temporary file, removed when this is dropped.
    File(crate::thumb_source::Scratch),
    /// Bytes in memory, for a file inside a vault.
    Memory(Vec<u8>),
}

impl Provider {
    /// Fetches, within bounds, what a thumbnail of a file that is not on
    /// this device is made from (`thumb_source.rs`). A failure to fetch is
    /// the request's failure: `Unreachable` and `Locked` are not
    /// remembered, so the row asks again.
    async fn fetch(
        &self,
        shared: &Shared,
        request: &ThumbRequest,
        memory_only: bool,
    ) -> OpsResult<Fetched> {
        if !crate::thumb_source::is_picture(&request.path) {
            return Ok(Fetched::Nothing);
        }
        let Ok(path) = RelPath::new(&request.path) else {
            return Ok(Fetched::Nothing);
        };
        let store = shared
            .store(request.location.0)
            .await
            .map_err(|error| OpsError::from(crate::ops::store_error(&error)))?;
        let small = request.size == ThumbSize::Small;
        let Some(source) =
            crate::thumb_source::fetch(&*store, &path, request.file_size, small).await?
        else {
            return Ok(Fetched::Nothing);
        };
        if memory_only {
            return Ok(Fetched::Memory(source.bytes));
        }
        let name = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match crate::thumb_source::Scratch::write(&self.scratch, name, &source).await {
            Ok(file) => Ok(Fetched::File(file)),
            // No room for a temporary file: the row shows a type icon.
            Err(_) => Ok(Fetched::Nothing),
        }
    }
}

#[ferry_store::async_trait]
impl ferry_ops::ThumbnailProvider for Provider {
    async fn thumbnail(&self, request: &ThumbRequest) -> OpsResult<Option<ThumbData>> {
        let Some(shared) = self.shared.upgrade() else {
            return Ok(None);
        };
        let found = shared
            .db
            .location(request.location)
            .map_err(OpsError::from)?;
        let memory_only = found.kind == ferry_db::LocationKind::Vault;
        let local_path = (found.kind == ferry_db::LocationKind::Device)
            .then(|| RelPath::new(&request.path).ok())
            .flatten()
            .map(|path| {
                let mut local = PathBuf::from(&found.root_path);
                local.extend(path.segments());
                local.to_string_lossy().into_owned()
            });
        // A file that is not on this device: fetch a bounded piece of it
        // for the app to draw from. Held until the app has answered.
        let fetched = if local_path.is_none()
            && matches!(
                found.kind,
                ferry_db::LocationKind::Remote | ferry_db::LocationKind::Vault
            ) {
            self.fetch(&shared, request, memory_only).await?
        } else {
            Fetched::Nothing
        };
        let (local_path, source_bytes) = match &fetched {
            Fetched::Nothing => (local_path, None),
            Fetched::File(file) => (Some(file.path().to_string_lossy().into_owned()), None),
            Fetched::Memory(bytes) => (None, Some(bytes.clone())),
        };
        let made = self
            .maker
            .make(ThumbnailRequest {
                location_id: request.location.0,
                path: request.path.clone(),
                local_path,
                pixels: request.size.pixels(),
                memory_only,
                source_bytes,
            })
            .await
            .map_err(|error| {
                let detail = error.detail();
                OpsError::from(ferry_store::Error::new(
                    crate::ops::store_kind(error.kind()),
                    detail.message.unwrap_or(detail.code),
                ))
            })?;
        let scratch = match &fetched {
            Fetched::File(file) => Some(file.path().to_owned()),
            _ => None,
        };
        let data = match made.map(|image| (image.bytes, image.file, image.extension)) {
            Some((Some(bytes), _, extension)) => Some(ThumbData::Bytes { bytes, extension }),
            // An app that hands the temporary source back as its
            // thumbnail has made none: the file is about to be removed.
            Some((None, Some(file), _)) if scratch.as_deref() == Some(Path::new(&file)) => None,
            Some((None, Some(file), _)) => Some(ThumbData::File(PathBuf::from(file))),
            Some((None, None, _)) | None => None,
        };
        drop(fetched);
        Ok(data)
    }
}

#[uniffi::export]
impl Core {
    /// Hands the core what makes thumbnails. Until this is called, every
    /// thumbnail is `None`.
    pub fn set_thumbnail_maker(&self, maker: Arc<dyn ThumbnailMaker>) {
        let scratch = Path::new(&self.shared.config.caches_dir).join("thumb-src");
        // Whatever a process that was killed left there.
        crate::thumb_source::clear_scratch(&scratch);
        self.shared.ops.set_thumbnail_provider(Arc::new(Provider {
            shared: Arc::downgrade(&self.shared),
            maker,
            scratch,
            next: std::sync::atomic::AtomicU64::new(0),
        }));
    }

    /// The thumbnail of a file: from the cache, or made now. Pass the
    /// row's `size`, `modified_ms` and `version`, so that a changed file
    /// gets a new picture. `priority`: higher first; rows on screen
    /// should outrank rows near it. Dropping the call abandons it.
    ///
    /// # Errors
    ///
    /// The app's own, from its maker; `Locked` inside a locked vault.
    #[allow(clippy::too_many_arguments)] // One row's identity, as plain values.
    pub async fn thumbnail(
        &self,
        location_id: i64,
        path: String,
        large: bool,
        size: Option<u64>,
        modified_ms: Option<i64>,
        version: Option<String>,
        priority: i32,
    ) -> Result<Option<ThumbnailRef>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            if shared.app_locked.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(FerryError::new(ErrorKind::Locked, "core.app-locked"));
            }
            let item = ferry_ops::Item {
                size,
                modified: modified_ms,
                version,
                ..ferry_ops::Item::from_entry(
                    LocationId(location_id),
                    &ferry_store::Entry::file(RelPath::new(&path)?, 0),
                )
            };
            let request = ThumbRequest::for_item(
                &item,
                if large {
                    ThumbSize::Large
                } else {
                    ThumbSize::Small
                },
                priority,
            );
            Ok(shared
                .ops
                .thumbnail(request)
                .await?
                .map(|found| ThumbnailRef {
                    path: found.path.map(|path| path.to_string_lossy().into_owned()),
                    bytes: found.bytes.map(|bytes| bytes.as_ref().clone()),
                }))
        })
        .await
    }

    /// How much disk the thumbnail cache uses, in bytes.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub fn thumbnail_cache_bytes(&self) -> Result<u64, FerryError> {
        Ok(self.shared.ops.thumbnail_cache_bytes()?)
    }

    /// Empties the thumbnail cache, on disk and in memory.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub fn clear_thumbnails(&self) -> Result<(), FerryError> {
        Ok(self.shared.ops.clear_thumbnails()?)
    }
}

#[cfg(test)]
mod tests;

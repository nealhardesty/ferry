//! Thumbnails (SPEC §9.6; ARCHITECTURE §9.2, "Browse").
//!
//! `ferry-ops` schedules, caches and evicts. The pictures themselves are
//! made by the app, which has the system's thumbnail service: it hands the
//! core a [`ThumbnailMaker`] once, and asks for a thumbnail a row at a
//! time. A row that leaves the screen drops its call, and the request is
//! abandoned.

use std::path::PathBuf;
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
    /// The file itself, when it is an ordinary file on this device. When
    /// `None`, read it through the core: [`Core::read_range`], or
    /// [`Core::play_address`] for the system's media classes.
    pub local_path: Option<String>,
    /// The longest side wanted, in pixels: 256 or 1024.
    pub pixels: u32,
    /// The file is inside a vault: answer with `bytes`, and write nothing
    /// to disk (SPEC §10.5).
    pub memory_only: bool,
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
        let made = self
            .maker
            .make(ThumbnailRequest {
                location_id: request.location.0,
                path: request.path.clone(),
                local_path,
                pixels: request.size.pixels(),
                memory_only,
            })
            .await
            .map_err(|error| {
                let detail = error.detail();
                OpsError::from(ferry_store::Error::new(
                    crate::ops::store_kind(error.kind()),
                    detail.message.unwrap_or(detail.code),
                ))
            })?;
        Ok(made.and_then(|image| match (image.bytes, image.file) {
            (Some(bytes), _) => Some(ThumbData::Bytes {
                bytes,
                extension: image.extension,
            }),
            (None, Some(file)) => Some(ThumbData::File(PathBuf::from(file))),
            (None, None) => None,
        }))
    }
}

#[uniffi::export]
impl Core {
    /// Hands the core what makes thumbnails. Until this is called, every
    /// thumbnail is `None`.
    pub fn set_thumbnail_maker(&self, maker: Arc<dyn ThumbnailMaker>) {
        self.shared.ops.set_thumbnail_provider(Arc::new(Provider {
            shared: Arc::downgrade(&self.shared),
            maker,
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

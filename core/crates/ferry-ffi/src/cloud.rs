//! iCloud Drive (SPEC §8.2; ARCHITECTURE §7.2, §9.3).
//!
//! A folder in iCloud Drive is a device folder that a service of the
//! system keeps: the core reads and writes it as files, and four things
//! have to come from the platform. The app supplies them as one object, a
//! [`CloudDrive`], with [`Core::set_cloud_drive`]; from then on every
//! device location whose folder the service says it keeps
//! ([`CloudDrive::covers`]) is opened as a
//! [`CloudStore`](ferry_store::backend::device::CloudStore).
//!
//! 1. **Coordination.** Every read, write, delete and move of a file there
//!    happens between [`CloudDrive::begin_access`] and
//!    [`CloudDrive::end_access`].
//! 2. **Files that are not downloaded.** They are listed as themselves,
//!    with their true size, and never as missing or empty: a sync never
//!    takes one for a deletion (SPEC §7, P1). A row says where its
//!    content is ([`BrowseItem::cloud`](crate::BrowseItem)), the app asks
//!    for it with [`Core::cloud_download`], and gives the space back with
//!    [`Core::cloud_evict`]. Reading one downloads it first.
//! 3. **Changes from outside.** The app watches the folder and calls
//!    [`Core::cloud_changed`]; the core drops what it had listed and says
//!    `FolderChanged`.
//! 4. **Conflicting versions.** The ones the service holds back come out
//!    as Ferry conflict copies beside the file, at the next listing
//!    ([`CloudDrive::keep_version`]).
//!
//! The rules are `ferry-store`'s and are tested there and in the engine
//! against a stand-in service. What iCloud itself does is marked `V-24`
//! in SPEC §8.2 until it has been tried on a device.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use ferry_db::{LocationId, LocationKind};
use ferry_store::Store;
use ferry_store::backend::device::{self, CloudStore, DeviceStore};
use ferry_store::layer::{self, LayerConfig};
use serde::{Deserialize, Serialize};

use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

/// How long a request to a cloud folder may go without progress. Opening
/// a file that is not downloaded waits for the whole download before its
/// first byte, so this is far longer than a server's.
const CLOUD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// What a coordinated access is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum CloudAccess {
    /// The content will be read: grant it once the content is on the
    /// device, downloading it first if it is not.
    Read,
    /// The item will be made, replaced or changed.
    Write,
    /// The item will be deleted.
    Delete,
    /// The item will be moved to `other_path`.
    Move,
}

/// Where a file's content is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum CloudContent {
    /// On this device.
    Downloaded,
    /// In iCloud only. Opening it downloads it.
    NotDownloaded,
    /// On its way down.
    Downloading,
}

/// A version of a file that iCloud is holding back as a conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct CloudVersion {
    /// Names the version to [`CloudDrive::keep_version`]. The app's own.
    pub id: String,
    /// When it was written, in Unix milliseconds.
    pub modified_ms: Option<i64>,
    /// The device that wrote it, as the system names it.
    pub device: Option<String>,
}

/// What the system knows of one item in an iCloud folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct CloudItem {
    /// Its real name: `Report.pdf`, never `.Report.pdf.icloud`.
    pub name: String,
    /// It is a folder.
    pub is_folder: bool,
    /// The size of its content, wherever that is.
    pub size: Option<u64>,
    /// When its content was modified, in Unix milliseconds.
    pub modified_ms: Option<i64>,
    /// Where its content is.
    pub content: CloudContent,
    /// iCloud has this version: nothing is waiting to go up.
    pub uploaded: bool,
    /// It is on its way up.
    pub uploading: bool,
    /// How far a download or an upload has got, 0 to 100.
    pub percent: Option<u8>,
    /// Versions held back as conflicts. The core brings each out as a
    /// file and calls [`CloudDrive::keep_version`].
    #[uniffi(default = [])]
    #[serde(default)]
    pub conflicts: Vec<CloudVersion>,
    /// Why iCloud cannot move it, in the system's words. Shown under
    /// Details; never parsed.
    #[uniffi(default = None)]
    #[serde(default)]
    pub error: Option<String>,
}

/// Where a row's content is, for a row of an iCloud folder
/// ([`BrowseItem::cloud`](crate::BrowseItem)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct CloudState {
    /// Where the content is.
    pub content: CloudContent,
    /// iCloud has this version.
    pub uploaded: bool,
    /// It is on its way up.
    pub uploading: bool,
    /// How far a download or an upload has got, 0 to 100.
    pub percent: Option<u8>,
    /// Why iCloud cannot move it, in the system's words.
    pub error: Option<String>,
}

impl From<&CloudItem> for CloudState {
    fn from(item: &CloudItem) -> Self {
        Self {
            content: item.content,
            uploaded: item.uploaded,
            uploading: item.uploading,
            percent: item.percent,
            error: item.error.clone(),
        }
    }
}

/// What the app does for folders in iCloud Drive (ARCHITECTURE §9.3): the
/// system's file coordinator, its metadata query and its file versions,
/// behind seven calls. Every path is absolute, as the location's folder
/// was given.
///
/// On iOS: `begin_access` is a coordinated read or write whose accessor
/// block is held open until `end_access`; `items` is the metadata query's
/// results for the folder (or the URLs' resource values:
/// `ubiquitousItemDownloadingStatus`, `ubiquitousItemIsUploaded`,
/// `ubiquitousItemHasUnresolvedConflicts`); `start_download` and `evict`
/// are the file manager's; `keep_version` copies an `NSFileVersion` out
/// and marks it resolved.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait CloudDrive: Send + Sync {
    /// Whether a folder is one this service keeps: inside an iCloud
    /// container. Asked when a location is opened; answer from memory.
    fn covers(&self, path: String) -> bool;

    /// Everything in a folder, by real name, downloaded or not. A file
    /// that is not downloaded is reported with the size and time of its
    /// content, not of whatever stands in for it on disk. An item iCloud
    /// has not finished learning about may be left out: the core then
    /// fails the listing and tries again; it never guesses.
    ///
    /// # Errors
    ///
    /// `Unreachable` when iCloud cannot say now; `Permission`.
    async fn items(&self, folder: String) -> Result<Vec<CloudItem>, FerryError>;

    /// One item by its real path, or `None` when iCloud knows of nothing
    /// there.
    ///
    /// # Errors
    ///
    /// As [`items`](Self::items).
    async fn item(&self, path: String) -> Result<Option<CloudItem>, FerryError>;

    /// Opens coordinated access to `path`, and for a move to `other_path`
    /// as well, and returns a number that names it. The access stays open
    /// until [`end_access`](Self::end_access) is called with that number.
    /// For [`CloudAccess::Read`] it returns when the content is on the
    /// device.
    ///
    /// # Errors
    ///
    /// `Unreachable` when a download cannot be done now; `Permission`;
    /// `Cancelled`.
    async fn begin_access(
        &self,
        access: CloudAccess,
        path: String,
        other_path: Option<String>,
    ) -> Result<u64, FerryError>;

    /// Closes an access. Called exactly once for each that was opened,
    /// from any thread, and never fails: an unknown number is ignored.
    fn end_access(&self, token: u64);

    /// Asks for an item's content to be brought down, without waiting.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unreachable`.
    async fn start_download(&self, path: String) -> Result<(), FerryError>;

    /// Removes the device's copy of an item's content, leaving it in
    /// iCloud.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when it has not been uploaded.
    async fn evict(&self, path: String) -> Result<(), FerryError>;

    /// Writes the held-back version `version_id` of `path` out as the new
    /// file `save_as`, in the same folder, with the version's modified
    /// time, and marks the version resolved so that it is not reported
    /// again. `save_as` does not exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the version has gone; `Unreachable` when its
    /// content cannot be had now.
    async fn keep_version(
        &self,
        path: String,
        version_id: String,
        save_as: String,
    ) -> Result<(), FerryError>;
}

/// The service, once the app has handed it over.
#[derive(Default)]
pub(crate) struct Cloud {
    service: RwLock<Option<Arc<dyn CloudDrive>>>,
}

impl std::fmt::Debug for Cloud {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cloud")
            .field("service", &self.service().is_some())
            .finish()
    }
}

impl Cloud {
    pub(crate) fn service(&self) -> Option<Arc<dyn CloudDrive>> {
        self.service
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn store_error(error: &FerryError) -> ferry_store::Error {
    crate::ops::store_error(error)
}

/// Closes the access when the operation, or its stream, is done.
struct Access {
    service: Arc<dyn CloudDrive>,
    token: u64,
}

impl Drop for Access {
    fn drop(&mut self) {
        self.service.end_access(self.token);
    }
}

/// The app's service, as `ferry-store` asks for it.
struct Platform(Arc<dyn CloudDrive>);

impl std::fmt::Debug for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CloudDrive")
    }
}

fn item_of(item: CloudItem) -> device::CloudItem {
    device::CloudItem {
        name: item.name,
        is_folder: item.is_folder,
        size: item.size,
        modified: item.modified_ms.map(ferry_store::Timestamp::from_millis),
        content: match item.content {
            CloudContent::Downloaded => device::CloudContent::Here,
            CloudContent::NotDownloaded => device::CloudContent::NotDownloaded,
            CloudContent::Downloading => device::CloudContent::Downloading,
        },
        uploaded: item.uploaded,
        uploading: item.uploading,
        percent: item.percent,
        conflicts: item
            .conflicts
            .into_iter()
            .map(|version| device::CloudVersion {
                id: version.id,
                modified: version.modified_ms.map(ferry_store::Timestamp::from_millis),
                device: version.device,
            })
            .collect(),
        error: item.error,
    }
}

#[async_trait::async_trait]
impl device::CloudFiles for Platform {
    async fn items(&self, folder: &Path) -> ferry_store::Result<Vec<device::CloudItem>> {
        let items = self
            .0
            .items(text(folder))
            .await
            .map_err(|error| store_error(&error))?;
        Ok(items.into_iter().map(item_of).collect())
    }

    async fn item(&self, path: &Path) -> ferry_store::Result<Option<device::CloudItem>> {
        let item = self
            .0
            .item(text(path))
            .await
            .map_err(|error| store_error(&error))?;
        Ok(item.map(item_of))
    }

    async fn begin(
        &self,
        intent: device::CloudIntent,
        path: &Path,
        other: Option<&Path>,
    ) -> ferry_store::Result<Box<dyn Send + Sync>> {
        let access = match intent {
            device::CloudIntent::Read => CloudAccess::Read,
            device::CloudIntent::Delete => CloudAccess::Delete,
            device::CloudIntent::Move => CloudAccess::Move,
            // `CloudIntent` may grow; what is not known is a write, the
            // access that excludes the most.
            _ => CloudAccess::Write,
        };
        let token = self
            .0
            .begin_access(access, text(path), other.map(text))
            .await
            .map_err(|error| store_error(&error))?;
        Ok(Box::new(Access {
            service: Arc::clone(&self.0),
            token,
        }))
    }

    async fn start_download(&self, path: &Path) -> ferry_store::Result<()> {
        self.0
            .start_download(text(path))
            .await
            .map_err(|error| store_error(&error))
    }

    async fn evict(&self, path: &Path) -> ferry_store::Result<()> {
        self.0
            .evict(text(path))
            .await
            .map_err(|error| store_error(&error))
    }

    async fn keep_version(
        &self,
        path: &Path,
        version: &str,
        save_as: &Path,
    ) -> ferry_store::Result<()> {
        self.0
            .keep_version(text(path), version.to_owned(), text(save_as))
            .await
            .map_err(|error| store_error(&error))
    }
}

impl Shared {
    /// The service, when the folder at `root` is one it keeps.
    fn cloud_over(&self, root: &str) -> Option<Arc<dyn CloudDrive>> {
        self.cloud
            .service()
            .filter(|service| service.covers(root.to_owned()))
    }

    /// Whether a location is a device folder that iCloud keeps.
    pub(crate) fn is_cloud_location(&self, location_id: i64) -> bool {
        self.cloud_root(location_id).is_some()
    }

    /// The service and the folder of a location iCloud keeps.
    pub(crate) fn cloud_root(&self, location_id: i64) -> Option<(Arc<dyn CloudDrive>, PathBuf)> {
        let location = self.db.location(LocationId(location_id)).ok()?;
        if location.kind != LocationKind::Device {
            return None;
        }
        let service = self.cloud_over(&location.root_path)?;
        Some((service, PathBuf::from(&location.root_path)))
    }

    /// The store of a device folder: a [`CloudStore`] when iCloud keeps
    /// the folder, the plain device store otherwise.
    pub(crate) fn device_store(&self, root: &str, device: DeviceStore) -> Arc<dyn Store> {
        let Some(service) = self.cloud_over(root) else {
            return layer::stack(Arc::new(device), &LayerConfig::default());
        };
        // A held-back version is named as the engine names a conflict
        // copy (SPEC §6.7), by the device that wrote it.
        let offset = Arc::clone(&self.syncs.utc_offset);
        let namer: device::ConflictNamer = Arc::new(move |name, device, modified, ordinal| {
            ferry_engine::names::conflict_name(
                name,
                device.unwrap_or("iCloud"),
                modified.map_or_else(crate::convert::now_ms, ferry_store::Timestamp::as_millis),
                offset.load(std::sync::atomic::Ordering::Relaxed),
                ordinal + 1,
            )
        });
        let store = CloudStore::new(device, Arc::new(Platform(service))).with_namer(namer);
        let config = LayerConfig {
            timeout: CLOUD_TIMEOUT,
            ..LayerConfig::default()
        };
        layer::stack(Arc::new(store), &config)
    }

    /// Where the content of each row of a folder is, by name: empty for a
    /// folder iCloud does not keep, and when iCloud cannot say.
    pub(crate) async fn cloud_states(
        &self,
        location_id: i64,
        folder: &str,
    ) -> std::collections::HashMap<String, CloudState> {
        let Some((service, root)) = self.cloud_root(location_id) else {
            return std::collections::HashMap::new();
        };
        let at = if folder.is_empty() {
            root
        } else {
            root.join(folder)
        };
        service
            .items(text(&at))
            .await
            .unwrap_or_default()
            .iter()
            .map(|item| (item.name.clone(), CloudState::from(item)))
            .collect()
    }

    fn not_cloud(location_id: i64) -> FerryError {
        FerryError::new(ErrorKind::Unsupported, "cloud.not-a-cloud-folder").with_message(format!(
            "location {location_id} is not a folder iCloud keeps"
        ))
    }

    fn cloud_path(
        &self,
        location_id: i64,
        path: &str,
    ) -> Result<(Arc<dyn CloudDrive>, PathBuf), FerryError> {
        self.ensure_running()?;
        self.db.location(LocationId(location_id))?;
        let (service, root) = self
            .cloud_root(location_id)
            .ok_or_else(|| Self::not_cloud(location_id))?;
        let path = crate::convert::rel_path(path)?;
        Ok((service, root.join(path.as_str())))
    }
}

#[uniffi::export]
impl Core {
    /// Hands the core what the system does for folders in iCloud Drive.
    /// Call it once, after [`Core::start`] and before the first folder is
    /// shown. Until it is called a folder in iCloud Drive is read as a
    /// plain device folder, which is **not safe to sync**: a file that is
    /// not downloaded would look deleted (SPEC §8.2). Every device
    /// location is opened afresh, so calling it late is safe.
    pub fn set_cloud_drive(&self, service: Arc<dyn CloudDrive>) {
        *self
            .shared
            .cloud
            .service
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(service);
        self.shared.registry.rebuild_all();
        self.shared.listings.clear();
    }

    /// Whether a location is a folder iCloud keeps: a device location
    /// that the service handed to [`Core::set_cloud_drive`] covers. Its
    /// rows carry [`BrowseItem::cloud`](crate::BrowseItem), and the calls
    /// below work on it.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub fn is_cloud_location(&self, location_id: i64) -> Result<bool, FerryError> {
        self.shared.ensure_running()?;
        self.shared.db.location(LocationId(location_id))?;
        Ok(self.shared.is_cloud_location(location_id))
    }

    /// Where one item's content is, asked of iCloud now. `None` when
    /// iCloud knows of nothing by that name.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `cloud.not-a-cloud-folder`; `NotFound` for the
    /// location; what the service returns.
    pub async fn cloud_status(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<Option<CloudItem>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (service, at) = shared.cloud_path(location_id, &path)?;
            service.item(text(&at)).await
        })
        .await
    }

    /// Asks iCloud to bring a file's content down, and returns without
    /// waiting. Progress shows in [`BrowseItem::cloud`](crate::BrowseItem)
    /// as the app reports changes ([`Core::cloud_changed`]). Opening or
    /// copying a file does this by itself; this is for "Download Now".
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `cloud.not-a-cloud-folder`; `NotFound`;
    /// `Unreachable`.
    pub async fn cloud_download(&self, location_id: i64, path: String) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (service, at) = shared.cloud_path(location_id, &path)?;
            service.start_download(text(&at)).await?;
            shared.folder_written(location_id, crate::ops::parent_of(&path), false);
            Ok(())
        })
        .await
    }

    /// Removes the device's copy of a file's content and keeps the file
    /// in iCloud ("Remove Download"). Refused while iCloud does not have
    /// the file as it is now: that would be the only copy.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `cloud.not-uploaded`, when it is still to go up;
    /// `NotFound` when iCloud knows of nothing there; `Unsupported`, code
    /// `cloud.not-a-cloud-folder`.
    pub async fn cloud_evict(&self, location_id: i64, path: String) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (service, at) = shared.cloud_path(location_id, &path)?;
            // Asked here as well as of the system: the rule is Ferry's.
            let Some(item) = service.item(text(&at)).await? else {
                return Err(FerryError::new(ErrorKind::NotFound, "store.not_found")
                    .with_path(path.as_str()));
            };
            if !item.uploaded || item.uploading {
                return Err(FerryError::new(ErrorKind::Conflict, "cloud.not-uploaded")
                    .with_retryable(true)
                    .with_path(path.as_str())
                    .with_message(
                        "iCloud does not have this version of the file yet, so the copy on \
                         this device is the only one",
                    ));
            }
            service.evict(text(&at)).await?;
            shared.folder_written(location_id, crate::ops::parent_of(&path), false);
            Ok(())
        })
        .await
    }

    /// iCloud changed these items by itself: another device wrote them,
    /// a download finished, the system took content off the device. The
    /// app's watcher calls this with the absolute paths it was told of.
    /// For each, the folder it is in is forgotten by every location that
    /// shows it, and each is told `FolderChanged`. Returns how many
    /// folders that was. Cheap, and safe to call with paths that are in
    /// no location.
    pub fn cloud_changed(&self, paths: Vec<String>) -> u32 {
        let Ok(locations) = self.shared.db.locations() else {
            return 0;
        };
        let mut told: std::collections::BTreeSet<(i64, String)> = std::collections::BTreeSet::new();
        for location in locations
            .iter()
            .filter(|location| location.kind == LocationKind::Device)
        {
            let root = Path::new(&location.root_path);
            for path in &paths {
                let Ok(inside) = Path::new(path).strip_prefix(root) else {
                    continue;
                };
                // The folder the item is in; for the root itself, the root.
                let folder = inside
                    .parent()
                    .map(|parent| parent.to_string_lossy().into_owned())
                    .unwrap_or_default();
                told.insert((location.id.0, folder));
            }
        }
        for (location, folder) in &told {
            self.shared.folder_written(*location, folder, false);
        }
        u32::try_from(told.len()).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests;

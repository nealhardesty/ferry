//! Google Drive, through Drive's own API (ARCHITECTURE §7.5, SPEC §8.5).
//!
//! Not OpenDAL: sync needs file IDs, the change feed, Drive's trash and an
//! answer for duplicate names, and a path-based layer hides all four.
//!
//! # Using it
//!
//! ```no_run
//! # async fn demo() -> ferry_store::Result<()> {
//! use ferry_store::backend::drive::oauth::{MemoryTokenStore, OAuthConfig};
//! use ferry_store::backend::drive::{DriveConfig, DriveConnection, DriveStore};
//! use ferry_store::{Store, layer};
//! use std::sync::Arc;
//!
//! // The client ID is the user's own (SPEC D-10); the refresh token lives
//! // in the platform's secret store, behind `TokenStore`.
//! let tokens = Arc::new(MemoryTokenStore::with_token("a refresh token"));
//! let connection = DriveConnection::builder(OAuthConfig::new("client ID"), tokens).build()?;
//! let drive = DriveStore::new(connection, DriveConfig::default());
//! // Two requests at a time per account (ARCHITECTURE §6.4).
//! let store = layer::stack(Arc::new(drive), &layer::LayerConfig::drive());
//! # let _ = store;
//! # Ok(())
//! # }
//! ```
//!
//! # How Drive differs from a file system, and what Ferry does about it
//!
//! | Drive | Ferry |
//! |---|---|
//! | Files are known by ID; a path is only a chain of names | Every request is by ID. Paths are resolved folder by folder and the folders remembered for a while ([`DriveConfig::folder_cache`]). [`Entry::store_id`](crate::Entry) is the file ID, so a rename is seen as one (SPEC §6.4) |
//! | Two items in one folder may share a name | A path means one of them, chosen the same way every time: a folder before a file, the oldest folder, the newest file (SPEC §6.5). Listings show that one; [`DriveStore::list_items`] shows all, marking the rest |
//! | Docs, Sheets and Slides have no bytes | Listed as [`EntryKind::Other`](crate::EntryKind) with no size; reading one is `Unsupported`. [`DriveItem::web_link`] opens it in the browser |
//! | Shortcuts point elsewhere | Listed as [`EntryKind::Link`](crate::EntryKind); never followed |
//! | A name may contain `/` | Such an item cannot be a path. It is left out of listings and reported by [`DriveStore::list_items`]; Ferry never rewrites a name |
//! | Deleting can be permanent | [`Store::delete`] only ever moves to Drive's trash (SPEC §8.5) |
//! | There is no "write only if unchanged" | [`Ability::WriteIfVersion`] and [`Ability::WriteIfAbsent`] are not declared. The engine re-reads before replacing instead (SPEC §6.6 step 5) |
//!
//! # What is and is not proven
//!
//! The backend passes the conformance suite against an in-process fake of
//! Drive's API (`tests/drive.rs`), and its requests are checked against
//! documented shapes of Drive's answers. That proves the client against this
//! project's reading of Google's documentation. `make test-drive` runs the
//! same suite against Google itself, by hand, with a signed-in test
//! account (ARCHITECTURE §13).

mod api;
mod fault;
mod http;
mod mime;
pub mod oauth;
mod time;
mod tree;
mod upload;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{StreamExt, stream};
use reqwest::Method;
use reqwest::header::RANGE;
use serde_json::json;

use self::api::{ChangeList, FILE_FIELDS, FileList, FileResource, StartPageToken, quote};
use self::http::Call;
use self::tree::{PathLocks, Tree};
use crate::ability::{Abilities, Ability, NameRules};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, StoreId, Timestamp};
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::path::RelPath;
use crate::store::{
    Change, ChangeCursor, ChangePage, Direct, DirectRequest, Precondition, ProbeReport, Store,
    Thumbnail, Usage, WriteOptions,
};

pub use self::api::DriveKind;
pub use self::http::{DriveAccount, DriveConnection, DriveConnectionBuilder, default_client};
pub use self::upload::{UploadSession, UploadSettings, UploadStatus};

/// Where in the account a location starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DriveRoot {
    /// The top of My Drive.
    #[default]
    MyDrive,
    /// One folder, by its ID. A location on a subfolder is made with
    /// [`DriveStore::subfolder`], which finds the ID.
    Folder(String),
}

/// How one Drive location behaves.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DriveConfig {
    /// Where the location starts.
    pub root: DriveRoot,
    /// How long a folder's ID is trusted without asking again. Longer
    /// means fewer requests; shorter means a folder renamed in Drive by
    /// someone else is noticed sooner. Zero asks every time. Files are
    /// never answered from memory.
    pub folder_cache: Duration,
    /// How uploads are cut up.
    pub upload: UploadSettings,
    /// How many entries to ask for per page: 1 to 1000.
    pub page_size: u32,
    /// How many folders one request lists at once during a walk.
    pub walk_batch: usize,
}

impl Default for DriveConfig {
    fn default() -> Self {
        Self {
            root: DriveRoot::MyDrive,
            folder_cache: Duration::from_secs(300),
            upload: UploadSettings::default(),
            page_size: 1_000,
            walk_batch: 50,
        }
    }
}

impl DriveConfig {
    /// A location that starts at the folder `id`.
    #[must_use]
    pub fn at_folder(mut self, id: impl Into<String>) -> Self {
        self.root = DriveRoot::Folder(id.into());
        self
    }

    /// Sets how long folders are remembered.
    #[must_use]
    pub fn with_folder_cache(mut self, ttl: Duration) -> Self {
        self.folder_cache = ttl;
        self
    }

    /// Sets how uploads are cut up.
    #[must_use]
    pub fn with_upload(mut self, upload: UploadSettings) -> Self {
        self.upload = upload;
        self
    }

    /// Sets the page size, kept within what Drive allows.
    #[must_use]
    pub fn with_page_size(mut self, page_size: u32) -> Self {
        self.page_size = page_size.clamp(1, 1_000);
        self
    }

    /// Sets how many folders a walk lists per request.
    #[must_use]
    pub fn with_walk_batch(mut self, folders: usize) -> Self {
        self.walk_batch = folders.clamp(1, 100);
        self
    }
}

/// One item in a Drive folder, with what Browse needs and a plain
/// [`Entry`] cannot say (SPEC §8.5).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DriveItem {
    /// The item's ID.
    pub id: String,
    /// Its name, exactly as Drive has it.
    pub name: String,
    /// What it is.
    pub kind: DriveKind,
    /// Its media type, as Drive has it.
    pub mime_type: String,
    /// The entry a listing would show for it. `None` when its name cannot
    /// be part of a path (it contains `/`, or is `.` or `..`).
    pub entry: Option<Entry>,
    /// Another item of the same name in the same folder is the one the
    /// path means; sync skips this one and reports it (SPEC §6.5).
    pub shadowed: bool,
    /// The address that opens the item in the browser: how a Google
    /// document is opened, since it has no bytes to copy.
    pub web_link: Option<String>,
    /// For a shortcut, the ID of what it points to.
    pub shortcut_target: Option<String>,
    /// Whether the signed-in account may move it to the trash. Only an
    /// owner may (SPEC §8.5).
    pub can_trash: bool,
}

struct Inner {
    connection: DriveConnection,
    config: DriveConfig,
    tree: Mutex<Tree>,
    /// Held while a missing folder is being created, so that two writes
    /// into one new folder do not each create it.
    making_folders: tokio::sync::Mutex<()>,
    writing: PathLocks,
}

/// A location in Google Drive: a connection and a root folder.
///
/// Cheap to clone. See the [module documentation](self).
#[derive(Clone)]
pub struct DriveStore {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for DriveStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveStore")
            .field("root", &self.inner.config.root)
            .finish_non_exhaustive()
    }
}

/// What a path's last name turned out to be.
enum Found {
    /// The item the path means.
    Item(Box<FileResource>),
    Nothing,
}

fn not_a_folder() -> Error {
    Error::conflict("a file is where a folder is needed").with_reason(Reason::NotAFolder)
}

fn is_a_folder() -> Error {
    Error::conflict("a folder is there").with_reason(Reason::IsAFolder)
}

fn already_exists() -> Error {
    Error::conflict("something is already there").with_reason(Reason::AlreadyExists)
}

fn is_a_link() -> Error {
    Error::unsupported("a Drive shortcut is listed and never followed").with_reason(Reason::IsALink)
}

impl DriveStore {
    /// A location on `connection`.
    #[must_use]
    pub fn new(connection: DriveConnection, config: DriveConfig) -> Self {
        let tree = Tree::new(config.folder_cache);
        Self {
            inner: Arc::new(Inner {
                connection,
                config,
                tree: Mutex::new(tree),
                making_folders: tokio::sync::Mutex::new(()),
                writing: PathLocks::default(),
            }),
        }
    }

    /// The connection this location is on.
    #[must_use]
    pub fn connection(&self) -> &DriveConnection {
        &self.inner.connection
    }

    /// A location rooted at a folder below this one, with the same
    /// settings. The folder is created if it is missing.
    ///
    /// # Errors
    ///
    /// `Conflict`/`NotAFolder` when a file is in the way.
    pub async fn subfolder(&self, path: &RelPath) -> Result<Self> {
        let id = self
            .ensure_folder(path)
            .await
            .map_err(|e| e.or_path(path))?;
        Ok(Self::new(
            self.inner.connection.clone(),
            self.inner.config.clone().at_folder(id),
        ))
    }

    /// The ID of the folder this location starts at.
    ///
    /// # Errors
    ///
    /// As any request, when My Drive's ID has to be asked for.
    pub async fn root_id(&self) -> Result<String> {
        match &self.inner.config.root {
            DriveRoot::Folder(id) => Ok(id.clone()),
            DriveRoot::MyDrive => Ok(self.inner.connection.my_drive_id().await?.to_owned()),
        }
    }

    fn tree(&self) -> std::sync::MutexGuard<'_, Tree> {
        self.inner
            .tree
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn page_size(&self) -> String {
        self.inner.config.page_size.clamp(1, 1_000).to_string()
    }

    /// Every item a search matches, page after page.
    async fn search(&self, query: &str) -> Result<Vec<FileResource>> {
        let fields = api::list_fields();
        let page_size = self.page_size();
        let mut found = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut parameters = vec![
                ("q", query),
                ("fields", fields.as_str()),
                ("pageSize", page_size.as_str()),
                ("spaces", "drive"),
                ("corpora", "user"),
            ];
            if let Some(token) = &page_token {
                parameters.push(("pageToken", token.as_str()));
            }
            let url = self.inner.connection.api_url("files", &parameters)?;
            let page: FileList = self
                .inner
                .connection
                .fetch(&Call::new(Method::GET, url))
                .await?;
            found.extend(page.files);
            // A page may be short, or empty, and still not be the last:
            // only a missing token ends the list.
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok(found),
            }
        }
    }

    /// The items in the folder `parent`, not counting what is in the trash.
    async fn children(&self, parent: &str) -> Result<Vec<FileResource>> {
        self.search(&format!("{} in parents and trashed = false", quote(parent)))
            .await
    }

    /// Whether anything is in the folder `parent`. One small page is
    /// usually the whole answer, but Drive may send an empty page that is
    /// not the last, so "empty" is only believed at the end of the list.
    async fn has_children(&self, parent: &str) -> Result<bool> {
        let query = format!("{} in parents and trashed = false", quote(parent));
        let mut page_token: Option<String> = None;
        loop {
            let mut parameters = vec![
                ("q", query.as_str()),
                ("fields", "nextPageToken,files(id)"),
                ("pageSize", "1"),
                ("spaces", "drive"),
                ("corpora", "user"),
            ];
            if let Some(token) = &page_token {
                parameters.push(("pageToken", token.as_str()));
            }
            let url = self.inner.connection.api_url("files", &parameters)?;
            let page: FileList = self
                .inner
                .connection
                .fetch(&Call::new(Method::GET, url))
                .await?;
            if !page.files.is_empty() {
                return Ok(true);
            }
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok(false),
            }
        }
    }

    /// The items called exactly `name` in the folder `parent`, the one the
    /// path means first.
    async fn children_named(&self, parent: &str, name: &str) -> Result<Vec<FileResource>> {
        let query = format!(
            "{} in parents and name = {} and trashed = false",
            quote(parent),
            quote(name)
        );
        let mut found = self.search(&query).await?;
        // Drive's `=` on names is looser than equality (it is reported to
        // ignore case), and a path means an exact name.
        found.retain(|item| item.name == name && item.parents.iter().any(|p| p == parent));
        found.sort_by(api::precedence);
        Ok(found)
    }

    /// The ID of the folder at `path`. A missing folder is `NotFound`, and
    /// so is a path that runs through a file: nothing is below a file.
    async fn folder_id(&self, path: &RelPath) -> Result<String> {
        if path.is_root() {
            return self.root_id().await;
        }
        if let Some(id) = self.tree().folder(path) {
            return Ok(id);
        }
        // Start from the nearest remembered folder above.
        let mut known = path.parent();
        let mut start = None;
        while let Some(above) = known {
            if above.is_root() {
                break;
            }
            if let Some(id) = self.tree().folder(&above) {
                start = Some((above, id));
                break;
            }
            known = above.parent();
        }
        let (mut at, mut id) = match start {
            Some(found) => found,
            None => (RelPath::root(), self.root_id().await?),
        };
        let below = path
            .strip_prefix(&at)
            .ok_or_else(|| Error::internal("a path is not below its own ancestor"))?;
        for name in below.segments() {
            let next = self
                .children_named(&id, name)
                .await?
                .into_iter()
                .next()
                .filter(FileResource::is_folder)
                .ok_or_else(|| Error::not_found("no such folder"))?;
            at = at.join_path(&RelPath::from_segments([name])?);
            id = next.id;
            self.tree().note_folder(&at, &id);
        }
        Ok(id)
    }

    /// Every item at `path`, the one the path means first. Empty when
    /// nothing is there, or when the path runs through something missing.
    async fn candidates(&self, path: &RelPath) -> Result<Vec<FileResource>> {
        let Some(parent) = path.parent() else {
            let id = self.root_id().await?;
            return Ok(vec![self.inner.connection.get_file(&id).await?]);
        };
        let parent_id = match self.folder_id(&parent).await {
            Ok(id) => id,
            Err(error) if error.is_not_found() => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let found = self.children_named(&parent_id, path.name()).await?;
        if let Some(first) = found.first() {
            let mut tree = self.tree();
            if first.is_folder() {
                tree.note_folder(path, &first.id);
            } else {
                tree.note_path(&first.id, path);
            }
        }
        Ok(found)
    }

    /// The item `path` means.
    async fn find(&self, path: &RelPath) -> Result<Found> {
        Ok(match self.candidates(path).await?.into_iter().next() {
            Some(item) => Found::Item(Box::new(item)),
            None => Found::Nothing,
        })
    }

    /// The item `path` means, or `NotFound`.
    async fn require(&self, path: &RelPath) -> Result<FileResource> {
        match self.find(path).await? {
            Found::Item(item) => Ok(*item),
            Found::Nothing => Err(Error::not_found_at(path)),
        }
    }

    /// The ID of the folder at `path`, creating it and any missing parents.
    /// A file in the way is `Conflict`/`NotAFolder`.
    async fn ensure_folder(&self, path: &RelPath) -> Result<String> {
        if path.is_root() {
            return self.root_id().await;
        }
        if let Some(id) = self.tree().folder(path) {
            return Ok(id);
        }
        // One at a time: Drive would happily keep two folders of one name.
        let _making = self.inner.making_folders.lock().await;
        let mut at = RelPath::root();
        let mut id = self.root_id().await?;
        for name in path.segments() {
            at = at.join_path(&RelPath::from_segments([name])?);
            if let Some(known) = self.tree().folder(&at) {
                id = known;
                continue;
            }
            let existing = self.children_named(&id, name).await?.into_iter().next();
            id = match existing {
                Some(item) if item.is_folder() => item.id,
                Some(item) if item.kind() == DriveKind::File => return Err(not_a_folder()),
                // A shortcut or a Google document of that name is not in
                // the way: sync skips those, and a folder takes precedence.
                _ => self.create_folder(&id, name).await?.id,
            };
            self.tree().note_folder(&at, &id);
        }
        Ok(id)
    }

    async fn create_folder(&self, parent: &str, name: &str) -> Result<FileResource> {
        let url = self
            .inner
            .connection
            .api_url("files", &[("fields", FILE_FIELDS)])?;
        let call = Call::new(Method::POST, url).json(&json!({
            "name": name,
            "mimeType": mime::FOLDER,
            "parents": [parent],
        }));
        self.inner.connection.fetch(&call).await
    }

    /// Changes an item's metadata (`files.update`).
    async fn patch(
        &self,
        id: &str,
        query: &[(&str, &str)],
        metadata: &serde_json::Value,
    ) -> Result<FileResource> {
        let mut parameters = vec![("fields", FILE_FIELDS)];
        parameters.extend_from_slice(query);
        let url = self
            .inner
            .connection
            .api_url(&format!("files/{id}"), &parameters)?;
        self.inner
            .connection
            .fetch(&Call::new(Method::PATCH, url).json(metadata))
            .await
    }

    /// Turns the items of one folder into what a listing shows: one entry
    /// per name, the one the path means, and every folder remembered.
    fn entries_of(&self, dir: &RelPath, mut items: Vec<FileResource>) -> Vec<(Entry, String)> {
        items.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| api::precedence(a, b)));
        let mut entries: Vec<(Entry, String)> = Vec::with_capacity(items.len());
        let mut tree = self.tree();
        let mut last: Option<String> = None;
        for item in items {
            if last.as_deref() == Some(item.name.as_str()) || !api::is_path_segment(&item.name) {
                continue;
            }
            let Ok(path) = dir.join(&item.name) else {
                continue;
            };
            if item.is_folder() {
                tree.note_folder(&path, &item.id);
            } else {
                tree.note_path(&item.id, &path);
            }
            last = Some(item.name.clone());
            entries.push((item.to_entry(path), item.id));
        }
        entries
    }

    /// Everything in one folder, as Drive has it: duplicates, Google
    /// documents with the address that opens them, and items whose names
    /// cannot be paths (SPEC §8.5: *Browse shows all*). The item each name
    /// means comes first among its duplicates and is not marked
    /// [`shadowed`](DriveItem::shadowed).
    ///
    /// # Errors
    ///
    /// As [`Store::list`].
    pub async fn list_items(&self, dir: &RelPath) -> Result<Vec<DriveItem>> {
        let id = self.listable(dir).await?;
        let mut items = self.children(&id).await.map_err(|e| e.or_path(dir))?;
        items.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| api::precedence(a, b)));
        let mut out = Vec::with_capacity(items.len());
        let mut last: Option<String> = None;
        for item in items {
            let shadowed = last.as_deref() == Some(item.name.as_str());
            last = Some(item.name.clone());
            let entry = api::is_path_segment(&item.name)
                .then(|| dir.join(&item.name).ok())
                .flatten()
                .map(|path| item.to_entry(path));
            out.push(DriveItem {
                kind: item.kind(),
                entry,
                shadowed,
                can_trash: item
                    .capabilities
                    .as_ref()
                    .and_then(|can| can.can_trash)
                    .or(item.owned_by_me)
                    .unwrap_or(true),
                shortcut_target: item.shortcut_details.and_then(|details| details.target_id),
                web_link: item.web_view_link,
                id: item.id,
                name: item.name,
                mime_type: item.mime_type,
            });
        }
        Ok(out)
    }

    /// The ID of a folder that is about to be listed: `NotFound` when it
    /// is missing, `Conflict`/`NotAFolder` when it is a file.
    async fn listable(&self, dir: &RelPath) -> Result<String> {
        match self.folder_id(dir).await {
            Ok(id) => Ok(id),
            Err(error) if error.is_not_found() => {
                // Missing, or not a folder? Only the second look can say.
                match self.find(dir).await.map_err(|e| e.or_path(dir))? {
                    Found::Item(item) if !item.is_folder() => Err(not_a_folder().with_path(dir)),
                    _ => Err(Error::not_found_at(dir)),
                }
            }
            Err(error) => Err(error.or_path(dir)),
        }
    }

    /// Moves a file, or a folder **with everything in it**, to Drive's
    /// trash in one request. Drive keeps the tree together there, so the
    /// user can put it all back with one action.
    ///
    /// [`Store::delete`] refuses a folder that is not empty, because the
    /// engine journals a recursive delete item by item
    /// (ARCHITECTURE §6.1). This is for the manual path, where the user
    /// asked for the folder to go and Drive's own trash is the undo.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Permission` when the account does not own the item
    /// (SPEC §8.5: only the owner can trash a file); `Unsupported` for the
    /// root.
    pub async fn trash(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Err(
                Error::unsupported("the root of a location cannot be deleted").with_path(path),
            );
        }
        let item = self.require(path).await.map_err(|e| e.or_path(path))?;
        self.patch(&item.id, &[], &json!({ "trashed": true }))
            .await
            .map_err(|e| e.or_path(path))?;
        self.tree().forget(path);
        Ok(())
    }

    /// Who is signed in, and the account's space.
    ///
    /// # Errors
    ///
    /// As [`DriveConnection::account`].
    pub async fn account(&self) -> Result<DriveAccount> {
        self.inner.connection.account().await
    }

    /// Opens a resumable upload for the file at `path` and returns its
    /// session, without sending any bytes.
    ///
    /// This is what an iOS system transfer is handed (ARCHITECTURE §9.4):
    /// the session's address accepts the bytes with no token, for a week.
    /// When the system reports the transfer done, `upload_status`
    /// (Self::upload_status) says whether Drive has the file.
    ///
    /// # Errors
    ///
    /// As [`Store::write`], for what can be known before any bytes move.
    pub async fn open_upload(
        &self,
        path: &RelPath,
        size: u64,
        modified: Option<Timestamp>,
    ) -> Result<UploadSession> {
        let _held = self.inner.writing.hold(path).await;
        let target = self.upload_target(path, modified).await?;
        upload::begin_session(&self.inner.connection, &target, Some(size))
            .await
            .map_err(|e| e.or_path(path))
    }

    /// What Drive holds of a session opened by
    /// [`open_upload`](Self::open_upload).
    ///
    /// # Errors
    ///
    /// `Unreachable` when the session has expired or Drive cannot be
    /// reached.
    pub async fn upload_status(
        &self,
        session: &UploadSession,
        size: Option<u64>,
    ) -> Result<UploadStatus> {
        upload::session_status(&self.inner.connection, session, size).await
    }

    /// Works out what a write to `path` creates or replaces.
    async fn upload_target(
        &self,
        path: &RelPath,
        modified: Option<Timestamp>,
    ) -> Result<upload::Target> {
        let Some(parent) = path.parent() else {
            return Err(is_a_folder().with_path(path));
        };
        let parent_id = self
            .ensure_folder(&parent)
            .await
            .map_err(|e| e.or_path(path))?;
        let existing = self
            .children_named(&parent_id, path.name())
            .await
            .map_err(|e| e.or_path(path))?
            .into_iter()
            .next();
        let mut metadata = serde_json::Map::new();
        if let Some(time) = modified {
            metadata.insert("modifiedTime".to_owned(), json!(time::format_rfc3339(time)));
        }
        let existing = match existing {
            Some(item) if item.is_folder() => return Err(is_a_folder().with_path(path)),
            // A shortcut or Google document of the same name is not what
            // the path means once a file is there; the new file goes
            // beside it (SPEC §6.5: Ferry never renames to make room).
            Some(item) if item.kind() == DriveKind::File => Some(item.id),
            _ => None,
        };
        if existing.is_none() {
            metadata.insert("name".to_owned(), json!(path.name()));
            metadata.insert("parents".to_owned(), json!([parent_id]));
            if let Some(media) = mime::guess(path.name()) {
                metadata.insert("mimeType".to_owned(), json!(media));
            }
        }
        Ok(upload::Target {
            existing,
            metadata: serde_json::Value::Object(metadata),
            media_type: upload::media_type(path.name()),
        })
    }

    /// The path, inside this location, of an item the change feed named,
    /// or `None` when it is somewhere else in the account.
    async fn path_from_parents(
        &self,
        item: &FileResource,
        outside: &mut HashSet<String>,
    ) -> Result<Option<RelPath>> {
        if !api::is_path_segment(&item.name) {
            return Ok(None);
        }
        let root = self.root_id().await?;
        let Some(parent) = item.parents.first() else {
            return Ok(None);
        };
        // Climb until a folder whose path is known, or out of the top.
        let mut names: Vec<String> = vec![item.name.clone()];
        let mut climbed: Vec<String> = Vec::new();
        let mut at = parent.clone();
        let base = loop {
            if at == root {
                break RelPath::root();
            }
            if outside.contains(&at) {
                outside.extend(climbed);
                return Ok(None);
            }
            if let Some(path) = self.tree().path_of(&at) {
                break path;
            }
            if climbed.len() >= 256 {
                return Ok(None);
            }
            let folder = match self.inner.connection.get_file(&at).await {
                Ok(folder) => folder,
                Err(error) if error.is_not_found() => {
                    outside.insert(at);
                    outside.extend(climbed);
                    return Ok(None);
                }
                Err(error) => return Err(error),
            };
            climbed.push(at.clone());
            let Some(above) = folder.parents.first().cloned() else {
                outside.extend(climbed);
                return Ok(None);
            };
            if folder.trashed || !api::is_path_segment(&folder.name) {
                outside.extend(climbed);
                return Ok(None);
            }
            names.push(folder.name);
            at = above;
        };
        names.reverse();
        let mut path = base;
        let last = names.len() - 1;
        for (index, name) in names.iter().enumerate() {
            path = path.join(name)?;
            if index < last {
                // `climbed` runs from the item's parent upwards.
                if let Some(id) = climbed.get(last - 1 - index) {
                    self.tree().note_folder(&path, id);
                }
            }
        }
        Ok(Some(path))
    }

    async fn start_cursor(&self) -> Result<ChangeCursor> {
        let url = self
            .inner
            .connection
            .api_url("changes/startPageToken", &[])?;
        let start: StartPageToken = self
            .inner
            .connection
            .fetch(&Call::new(Method::GET, url))
            .await?;
        Ok(ChangeCursor::new(start.start_page_token))
    }
}

/// Cuts a stream down to a byte range, for a server that ignored `Range`.
fn cut(stream: ByteStream, range: ByteRange) -> ByteStream {
    let mut skip = range.offset;
    let mut left = range.length;
    Box::pin(stream.filter_map(move |chunk| {
        let out = match chunk {
            Err(error) => Some(Err(error)),
            Ok(mut bytes) => {
                let drop_front = skip.min(bytes.len() as u64);
                skip -= drop_front;
                let _ = bytes.split_to(usize::try_from(drop_front).unwrap_or(usize::MAX));
                if let Some(left) = left.as_mut() {
                    let keep = (*left).min(bytes.len() as u64);
                    *left -= keep;
                    bytes.truncate(usize::try_from(keep).unwrap_or(usize::MAX));
                }
                (!bytes.is_empty()).then_some(Ok(bytes))
            }
        };
        async move { out }
    }))
}

/// The state of a walk: folders still to list, entries ready to hand out.
struct Walk {
    store: DriveStore,
    /// Folder ID and path, breadth first, so a folder is always handed out
    /// before anything inside it.
    pending: VecDeque<(String, RelPath)>,
    ready: VecDeque<Entry>,
}

impl Walk {
    /// Lists the next batch of folders in one request.
    async fn advance(&mut self) -> Result<()> {
        let batch_size = self.store.inner.config.walk_batch.max(1);
        let take = batch_size.min(self.pending.len());
        let batch: Vec<(String, RelPath)> = self.pending.drain(..take).collect();
        let query = format!(
            "({}) and trashed = false",
            batch
                .iter()
                .map(|(id, _)| format!("{} in parents", quote(id)))
                .collect::<Vec<_>>()
                .join(" or ")
        );
        let mut by_parent: HashMap<String, Vec<FileResource>> = HashMap::new();
        let found = self.store.search(&query).await?;
        if found.is_empty() && batch.len() > 1 {
            // Searching many parents at once has been seen to return
            // nothing where one at a time returns the files. Not finding a
            // tree is the one mistake a sync cannot afford, so an empty
            // answer for several folders is asked again, folder by folder.
            for (id, _) in &batch {
                by_parent.insert(id.clone(), self.store.children(id).await?);
            }
        } else {
            for item in found {
                if let Some(parent) = item.parents.first().cloned() {
                    by_parent.entry(parent).or_default().push(item);
                }
            }
        }
        for (id, path) in batch {
            let items = by_parent.remove(&id).unwrap_or_default();
            for (entry, child_id) in self.store.entries_of(&path, items) {
                if entry.is_folder() {
                    self.pending.push_back((child_id, entry.path.clone()));
                }
                self.ready.push_back(entry);
            }
        }
        Ok(())
    }
}

#[async_trait]
impl Store for DriveStore {
    fn abilities(&self) -> Abilities {
        // ARCHITECTURE §6.3, the Google Drive column.
        Abilities::none()
            .with(Ability::Write)
            .with(Ability::ModifiedTimes)
            .with(Ability::SetModified)
            .with(Ability::VersionTags)
            .with(Ability::ContentHash)
            .with(Ability::StableIds)
            .with(Ability::Rename)
            .with(Ability::AtomicRename)
            .with(Ability::Copy)
            .with(Ability::ChangeFeed)
            .with(Ability::EmptyFolders)
            .with(Ability::CaseSensitive)
            .with(Ability::NormalizationSensitive)
            .with(Ability::AtomicWrites)
            .with(Ability::RangeReads)
            .with(Ability::Usage)
            // Drive keeps modified times to the millisecond and takes
            // almost any name; what it cannot hold, a path cannot say.
            .with_modified_precision_ms(1)
            .with_names(NameRules::unrestricted())
            // Drive draws pictures of what it holds (SPEC §9.6).
            .with_thumbnails(true)
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let id = self.listable(dir).await?;
        let store = self.clone();
        let dir = dir.clone();
        // Nothing is fetched until the stream is polled. The whole folder
        // is then read before the first entry is handed out: with duplicate
        // names allowed, which item a name means is only known once every
        // page is in.
        Ok(Box::pin(
            stream::once(async move {
                match store.children(&id).await {
                    Ok(items) => stream::iter(
                        store
                            .entries_of(&dir, items)
                            .into_iter()
                            .map(|(entry, _)| Ok(entry))
                            .collect::<Vec<_>>(),
                    ),
                    Err(error) => stream::iter(vec![Err(error.or_path(&dir))]),
                }
            })
            .flatten(),
        ))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        let id = self.listable(dir).await?;
        let walk = Walk {
            store: self.clone(),
            pending: VecDeque::from([(id, dir.clone())]),
            ready: VecDeque::new(),
        };
        let dir = dir.clone();
        Ok(Box::pin(stream::unfold(Some(walk), move |state| {
            let dir = dir.clone();
            async move {
                let mut walk = state?;
                loop {
                    if let Some(entry) = walk.ready.pop_front() {
                        return Some((Ok(entry), Some(walk)));
                    }
                    if walk.pending.is_empty() {
                        return None;
                    }
                    if let Err(error) = walk.advance().await {
                        return Some((Err(error.or_path(&dir)), None));
                    }
                }
            }
        })))
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let item = async { self.require(path).await }
            .await
            .map_err(|e| e.or_path(path))?;
        Ok(item.to_entry(path.clone()))
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let item = self.require(path).await.map_err(|e| e.or_path(path))?;
        match item.kind() {
            DriveKind::Folder => return Err(is_a_folder().with_path(path)),
            DriveKind::Shortcut => return Err(is_a_link().with_path(path)),
            DriveKind::GoogleDocument => {
                return Err(
                    Error::unsupported("a Google document has no file content to read")
                        .with_path(path),
                );
            }
            DriveKind::File => {}
        }
        if range.is_some_and(|range| range.length == Some(0)) {
            return Ok(Box::pin(stream::empty()));
        }
        let url = self
            .inner
            .connection
            .api_url(&format!("files/{}", item.id), &[("alt", "media")])?;
        let mut call = Call::new(Method::GET, url);
        if let Some(range) = range {
            let header = match range.length {
                Some(length) => format!(
                    "bytes={}-{}",
                    range.offset,
                    range.offset.saturating_add(length - 1)
                ),
                None => format!("bytes={}-", range.offset),
            };
            call = call.header(RANGE, header);
        }
        let response = self
            .inner
            .connection
            .send(&call)
            .await
            .map_err(|e| e.or_path(path))?;
        let status = response.status().as_u16();
        // A range that starts at or past the end yields no bytes; it is
        // not an error (the contract of `ByteRange`).
        if status == 416 {
            return Ok(Box::pin(stream::empty()));
        }
        if !(200..300).contains(&status) {
            return Err(http::failure(response).await.or_path(path));
        }
        let at = path.clone();
        let bytes: ByteStream = Box::pin(
            response
                .bytes_stream()
                .map(move |chunk| chunk.map_err(|error| fault::transport(error).with_path(&at))),
        );
        Ok(match range {
            // Asked for a part and given the whole: cut it here.
            Some(range) if status == 200 => cut(bytes, range),
            _ => bytes,
        })
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        match options.precondition {
            Precondition::None => {}
            // Drive has no conditional write, and with duplicate names
            // allowed even "only if absent" cannot be promised.
            Precondition::Absent => {
                return Err(
                    Error::missing_ability("write only when nothing is there").with_path(path)
                );
            }
            _ => {
                return Err(
                    Error::missing_ability("write only over a known version").with_path(path)
                );
            }
        }
        let _held = self.inner.writing.hold(path).await;
        let target = self.upload_target(path, options.modified).await?;
        let declared = options.expected_size.or(body.size());
        let file = upload::upload(
            &self.inner.connection,
            &self.inner.config.upload,
            &target,
            body,
            declared,
        )
        .await
        .map_err(|e| e.or_path(path))?;
        self.tree().note_path(&file.id, path);
        Ok(file.to_entry(path.clone()))
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.ensure_folder(path)
            .await
            .map(|_| ())
            .map_err(|e| e.or_path(path))
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Err(
                Error::unsupported("the root of a location cannot be deleted").with_path(path),
            );
        }
        let item = self.require(path).await.map_err(|e| e.or_path(path))?;
        if item.is_folder() {
            // Anything at all inside, visible in a listing or not, keeps
            // the folder: Ferry never trashes what it has not been shown.
            let occupied = self
                .has_children(&item.id)
                .await
                .map_err(|e| e.or_path(path))?;
            if occupied {
                return Err(Error::conflict("the folder is not empty")
                    .with_reason(Reason::FolderNotEmpty)
                    .with_path(path));
            }
        }
        // SPEC §8.5: to Drive's trash, never permanently. `files.delete`
        // is not called anywhere in this backend.
        self.patch(&item.id, &[], &json!({ "trashed": true }))
            .await
            .map_err(|e| e.or_path(path))?;
        self.tree().forget(path);
        Ok(())
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if from.is_root() || to.is_root() {
            return Err(
                Error::unsupported("the root of a location cannot be renamed").with_path(from),
            );
        }
        if to != from && to.starts_with(from) {
            return Err(Error::unsupported("a folder cannot be moved into itself").with_path(from));
        }
        let item = self.require(from).await.map_err(|e| e.or_path(from))?;
        if from == to {
            return Ok(item.to_entry(to.clone()));
        }
        let _held = self.inner.writing.hold(to).await;
        if let Found::Item(other) = self.find(to).await.map_err(|e| e.or_path(to))?
            && other.id != item.id
        {
            return Err(already_exists().with_path(to));
        }
        let to_parent = to.parent().unwrap_or_default();
        let new_parent = self
            .ensure_folder(&to_parent)
            .await
            .map_err(|e| e.or_path(to))?;
        let old_parent = item.parents.first().cloned().unwrap_or_default();
        let mut query = Vec::new();
        if new_parent != old_parent {
            query.push(("addParents", new_parent.as_str()));
            if !old_parent.is_empty() {
                query.push(("removeParents", old_parent.as_str()));
            }
        }
        let metadata = if item.name == to.name() {
            json!({})
        } else {
            json!({ "name": to.name() })
        };
        // One request: the name and the folder change together.
        let moved = self
            .patch(&item.id, &query, &metadata)
            .await
            .map_err(|e| e.or_path(from))?;
        let mut tree = self.tree();
        tree.forget(from);
        if moved.is_folder() {
            tree.note_folder(to, &moved.id);
        } else {
            tree.note_path(&moved.id, to);
        }
        Ok(moved.to_entry(to.clone()))
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let item = self.require(from).await.map_err(|e| e.or_path(from))?;
        match item.kind() {
            DriveKind::Folder => return Err(is_a_folder().with_path(from)),
            DriveKind::Shortcut => return Err(is_a_link().with_path(from)),
            DriveKind::File | DriveKind::GoogleDocument => {}
        }
        if to.is_root() {
            return Err(already_exists().with_path(to));
        }
        let _held = self.inner.writing.hold(to).await;
        if let Found::Item(_) = self.find(to).await.map_err(|e| e.or_path(to))? {
            return Err(already_exists().with_path(to));
        }
        let parent = self
            .ensure_folder(&to.parent().unwrap_or_default())
            .await
            .map_err(|e| e.or_path(to))?;
        let mut metadata = json!({ "name": to.name(), "parents": [parent] });
        // The copy keeps the source's modified time (the contract of
        // `Store::copy`); left alone, Drive would stamp it with now.
        if let (Some(time), Some(map)) = (item.modified(), metadata.as_object_mut()) {
            map.insert("modifiedTime".to_owned(), json!(time::format_rfc3339(time)));
        }
        let url = self.inner.connection.api_url(
            &format!("files/{}/copy", item.id),
            &[("fields", FILE_FIELDS)],
        )?;
        let copied: FileResource = self
            .inner
            .connection
            .fetch(&Call::new(Method::POST, url).json(&metadata))
            .await
            .map_err(|e| e.or_path(from))?;
        self.tree().note_path(&copied.id, to);
        Ok(copied.to_entry(to.clone()))
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        let item = self.require(path).await.map_err(|e| e.or_path(path))?;
        let changed = self
            .patch(
                &item.id,
                &[],
                &json!({ "modifiedTime": time::format_rfc3339(time) }),
            )
            .await
            .map_err(|e| e.or_path(path))?;
        Ok(changed.to_entry(path.clone()))
    }

    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        let Some(cursor) = cursor else {
            return Ok(ChangePage::new(Vec::new(), self.start_cursor().await?));
        };
        let fields = api::change_fields();
        let page_size = self.page_size();
        let url = self.inner.connection.api_url(
            "changes",
            &[
                ("pageToken", cursor.as_str()),
                ("pageSize", page_size.as_str()),
                ("fields", fields.as_str()),
                ("includeRemoved", "true"),
                ("restrictToMyDrive", "true"),
                ("spaces", "drive"),
            ],
        )?;
        let response = self
            .inner
            .connection
            .send(&Call::new(Method::GET, url))
            .await?;
        let status = response.status().as_u16();
        if matches!(status, 400 | 404 | 410) {
            // Google says a page token never expires. If one is refused
            // all the same, the only safe answer is "scan in full".
            return Ok(ChangePage::reset(self.start_cursor().await?));
        }
        if !(200..300).contains(&status) {
            return Err(http::failure(response).await);
        }
        let page: ChangeList = http::read_json(response).await?;

        // Which paths the page touched, in order, and the ID that touched
        // each. What is at a path now is then looked up afresh: with
        // duplicate names, a change to one item can leave the path meaning
        // another.
        let mut touched: Vec<(RelPath, String)> = Vec::new();
        let mut seen: HashSet<RelPath> = HashSet::new();
        let mut outside: HashSet<String> = HashSet::new();
        let mut gone: Vec<String> = Vec::new();
        for change in page.changes {
            if change
                .change_type
                .as_deref()
                .is_some_and(|kind| kind != "file")
            {
                continue;
            }
            let Some(id) = change
                .file_id
                .or_else(|| change.file.as_ref().map(|f| f.id.clone()))
            else {
                continue;
            };
            let was = self.tree().path_of(&id);
            let now = match &change.file {
                Some(file) if !change.removed => self.path_from_parents(file, &mut outside).await?,
                // Deleted for good, or no longer visible to this account:
                // Drive gives the ID and nothing else. Where it was is
                // known only if this store saw it; see the handoff notes.
                _ => None,
            };
            if let Some(was) = was.clone() {
                if now.as_ref() != Some(&was) {
                    self.tree().forget(&was);
                }
                if seen.insert(was.clone()) {
                    touched.push((was, id.clone()));
                }
            }
            match now {
                Some(now) => {
                    if seen.insert(now.clone()) {
                        touched.push((now, id));
                    }
                }
                // Gone, and this store never saw where it was (it has
                // not listed that folder since it was opened). Whoever
                // keeps a listing knows the path by the ID; without this
                // the deletion would be missed (SPEC §6.23).
                None if was.is_none() => gone.push(id),
                None => {}
            }
        }
        let mut changes = Vec::with_capacity(touched.len() + gone.len());
        changes.extend(gone.into_iter().map(|id| Change::Gone {
            store_id: StoreId::new(&id),
        }));
        for (path, id) in touched {
            changes.push(match self.find(&path).await? {
                Found::Item(item) => Change::Upserted(item.to_entry(path)),
                Found::Nothing => Change::Removed {
                    path,
                    store_id: Some(StoreId::new(&id)),
                },
            });
        }
        let (next, more) = match (page.next_page_token, page.new_start_page_token) {
            (Some(next), _) if !next.is_empty() => (next, true),
            (_, Some(start)) if !start.is_empty() => (start, false),
            _ => (cursor.as_str().to_owned(), false),
        };
        Ok(ChangePage::new(changes, ChangeCursor::new(next)).with_more(more))
    }

    async fn usage(&self) -> Result<Usage> {
        Ok(self.inner.connection.account().await?.usage)
    }

    async fn probe(&self) -> Result<ProbeReport> {
        crate::probe::run(self).await
    }

    /// Drive's own picture of a file (SPEC §9.6): `thumbnailLink`, asked
    /// for when wanted, fetched once and bounded. Google documents have
    /// one too, which is the only picture of them there is. A folder and a
    /// shortcut have none.
    /// ARCHITECTURE §9.4. An upload is a resumable session: its address
    /// is the permission, needs no token and is good for a week; the
    /// file it makes is a new one, so it replaces nothing. A download
    /// carries an access token, which Google lets live about an hour: a
    /// transfer the system delays longer fails and is handed over again.
    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        match what {
            Direct::Upload { size, modified } => {
                let session = self.open_upload(path, size, modified).await?;
                // The whole file in one request. The length is the
                // uploader's to state; the range says this is all of it.
                let range = match size.checked_sub(1) {
                    Some(last) => format!("bytes 0-{last}/{size}"),
                    None => "bytes */0".to_owned(),
                };
                Ok(DirectRequest::new(
                    "PUT",
                    session.address(),
                    vec![("Content-Range".to_owned(), range)],
                    Duration::from_secs(7 * 24 * 60 * 60),
                ))
            }
            Direct::Download => {
                let item = self.require(path).await.map_err(|e| e.or_path(path))?;
                if !matches!(item.kind(), DriveKind::File) {
                    return Err(
                        Error::missing_ability("hand over anything but a plain file")
                            .with_path(path),
                    );
                }
                let url = self
                    .inner
                    .connection
                    .api_url(&format!("files/{}", item.id), &[("alt", "media")])?;
                let token = self.inner.connection.token().await?;
                Ok(DirectRequest::new(
                    "GET",
                    url.to_string(),
                    vec![(
                        "Authorization".to_owned(),
                        format!("Bearer {}", token.expose()),
                    )],
                    // Stated short of the hour: the token may already be
                    // part-way through its life.
                    Duration::from_secs(45 * 60),
                ))
            }
            #[allow(
                unreachable_patterns,
                reason = "the enum is non-exhaustive for callers"
            )]
            _ => Err(Error::missing_ability("hand this transfer to the system")),
        }
    }

    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        let item = self.require(path).await.map_err(|e| e.or_path(path))?;
        if !matches!(item.kind(), DriveKind::File | DriveKind::GoogleDocument) {
            return Ok(None);
        }
        let connection = &self.inner.connection;
        let found = connection
            .thumbnail_fields(&item.id)
            .await
            .map_err(|e| e.or_path(path))?;
        let Some(link) = found
            .thumbnail_link
            .filter(|link| !link.is_empty() && found.has_thumbnail != Some(false))
        else {
            return Ok(None);
        };
        connection
            .fetch_thumbnail(&api::sized_thumbnail_link(&link, pixels))
            .await
            .map_err(|e| e.or_path(path))
    }
}

/// Names for the duplicates of one folder, for a report: each name that
/// more than one item carries, with how many carry it.
#[must_use]
pub fn duplicate_names(items: &[DriveItem]) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for item in items {
        *counts.entry(item.name.clone()).or_default() += 1;
    }
    let shadowed: BTreeSet<&str> = items
        .iter()
        .filter(|item| item.shadowed)
        .map(|item| item.name.as_str())
        .collect();
    counts.retain(|name, _| shadowed.contains(name.as_str()));
    counts
}

/// Whether an error means the connection must be signed in again
/// (ARCHITECTURE §5.1: `Auth` stops the run and marks the connection).
#[must_use]
pub fn needs_sign_in(error: &Error) -> bool {
    error.kind() == ErrorKind::Auth && !error.is_retryable()
}

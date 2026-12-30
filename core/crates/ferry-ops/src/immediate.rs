//! The operations that happen at once (SPEC §9.1): rename, new folder, new
//! file, and the checksum Get Info shows on request (SPEC §17.1).

use bytes::Bytes;
use ferry_db::LocationId;
use ferry_store::{
    Ability, Body, CancelToken, Entry, Error, ErrorKind, HashAlgorithm, Reason, Result, StoreExt,
    WriteOptions,
};

use crate::error::{DbResultExt, OpsError, OpsResult, rel};
use crate::ops::{Ops, SMALL_READ_LIMIT};
use crate::transfer::{sha256_of, write_safely};
use crate::types::{Item, child};

/// Rename, new folder, new file, checksum.
impl Ops {
    /// Renames one item in place (ARCHITECTURE §9.2: Operations, rename).
    /// Changing only the letter case of a name works everywhere. A
    /// favourite on the item, or on anything below it, follows it.
    ///
    /// # Errors
    ///
    /// `Conflict` with the code `conflict.already_exists` when the name is
    /// taken: nothing is ever replaced by a rename. `Unsupported` for a
    /// name the store cannot hold (SPEC §6.5), with the rule in the code.
    pub async fn rename(
        &self,
        location: LocationId,
        path: &str,
        new_name: &str,
    ) -> OpsResult<Item> {
        Ok(self.rename_inner(location, path, new_name).await?)
    }

    async fn rename_inner(&self, location: LocationId, path: &str, new_name: &str) -> Result<Item> {
        let from = rel(path)?;
        if from.is_root() {
            return Err(Error::unsupported(
                "a location's root has no name to change",
            ));
        }
        let parent = from.parent().unwrap_or_default();
        let to = child(&parent, new_name)?;
        let store = self.store(location).await?;
        if to == from {
            return Ok(Item::from_entry(location, &store.stat(&from).await?));
        }
        let entry = store.rename(&from, &to).await?;
        let db = &self.inner.db;
        db.move_favourites(location, from.as_str(), to.as_str())
            .store_err()?;
        let _ = db.move_reading((location, from.as_str()), (location, to.as_str()));
        let _ = db.remove_recent(location, from.as_str());
        self.forget_thumbnails(location, from.as_str());
        self.forget_listing(location, from.as_str());
        self.folder_changed(location, parent.as_str());
        Ok(Item::from_entry(location, &entry))
    }

    /// Makes a folder (ARCHITECTURE §9.2: Operations, new folder).
    ///
    /// On a store that has no empty folders (S3) the folder exists only
    /// once something is in it; the item returned is then what Browse
    /// should show until that happens.
    ///
    /// # Errors
    ///
    /// `Conflict` with `conflict.already_exists` when the name is taken.
    pub async fn new_folder(&self, location: LocationId, dir: &str, name: &str) -> OpsResult<Item> {
        Ok(self.new_folder_inner(location, dir, name).await?)
    }

    async fn new_folder_inner(&self, location: LocationId, dir: &str, name: &str) -> Result<Item> {
        let parent = rel(dir)?;
        let path = child(&parent, name)?;
        let store = self.store(location).await?;
        if store.try_stat(&path).await?.is_some() {
            return Err(taken(&path));
        }
        store.create_dir(&path).await?;
        let entry = match store.try_stat(&path).await? {
            Some(entry) => entry,
            None => Entry::folder(path),
        };
        self.folder_changed(location, parent.as_str());
        Ok(Item::from_entry(location, &entry))
    }

    /// Makes a file with the given contents (ARCHITECTURE §9.2: Operations,
    /// new file). The app supplies the starting text of a text, Markdown or
    /// HTML file (SPEC §17.1); it is small, so it crosses the binding as
    /// bytes (ARCHITECTURE §9.1).
    ///
    /// # Errors
    ///
    /// `Conflict` with `conflict.already_exists` when the name is taken;
    /// `Unsupported` with `unsupported.too_large` for more than 1 MB.
    pub async fn new_file(
        &self,
        location: LocationId,
        dir: &str,
        name: &str,
        contents: Vec<u8>,
    ) -> OpsResult<Item> {
        if contents.len() as u64 > SMALL_READ_LIMIT {
            return Err(too_large(contents.len() as u64));
        }
        Ok(self.new_file_inner(location, dir, name, contents).await?)
    }

    async fn new_file_inner(
        &self,
        location: LocationId,
        dir: &str,
        name: &str,
        contents: Vec<u8>,
    ) -> Result<Item> {
        let parent = rel(dir)?;
        let path = child(&parent, name)?;
        let store = self.store(location).await?;
        if store.try_stat(&path).await?.is_some() {
            return Err(taken(&path));
        }
        let size = contents.len() as u64;
        let _placing = self.placing();
        let entry = write_safely(
            &store,
            &path,
            Body::from_bytes(Bytes::from(contents)),
            WriteOptions::new().expect_size(size),
            None,
            &CancelToken::new(),
            &self.scratch_id(),
        )
        .await?;
        self.folder_changed(location, parent.as_str());
        Ok(Item::from_entry(location, &entry))
    }

    /// The SHA-256 of a file, in hexadecimal: the checksum Get Info shows
    /// on request (SPEC §17.1). The store's own hash is used when it has
    /// one of that kind; otherwise the file is read.
    ///
    /// # Errors
    ///
    /// The store's error; `Cancelled` when the token is raised.
    pub async fn checksum(
        &self,
        location: LocationId,
        path: &str,
        token: &CancelToken,
    ) -> OpsResult<String> {
        let path = rel(path)?;
        let store = self.store(location).await?;
        let entry = token.run(store.stat(&path)).await?;
        let digest = match &entry.hash {
            Some(hash) if hash.algorithm == HashAlgorithm::Sha256 => hash.digest.to_vec(),
            _ => sha256_of(&*store, &path, token, None).await?,
        };
        Ok(hex(&digest))
    }

    /// Whether a location can be written to at all, so the app can hide
    /// what cannot work (a read-only share).
    ///
    /// # Errors
    ///
    /// When the store cannot be opened.
    pub async fn is_writable(&self, location: LocationId) -> OpsResult<bool> {
        Ok(self.store(location).await?.abilities().has(Ability::Write))
    }
}

pub(crate) fn taken(path: &ferry_store::RelPath) -> Error {
    Error::conflict("the name is taken")
        .with_reason(Reason::AlreadyExists)
        .with_path(path)
}

pub(crate) fn too_large(size: u64) -> OpsError {
    OpsError::new(
        ErrorKind::Unsupported,
        format!(
            "{size} bytes is more than the {SMALL_READ_LIMIT} that cross as bytes; open it as a file"
        ),
    )
    .with_detail("too_large")
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

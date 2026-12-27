//! S3 and the services that speak it (SPEC §8.4, ARCHITECTURE §7.4).
//!
//! Built on Apache OpenDAL's S3 service, which supplies request signing,
//! the listing and error formats, multipart upload and pre-signed
//! addresses. This module is what turns that into a [`Store`]: it gives an
//! object store the shape of a tree, and it holds S3 to the same contract
//! every other backend meets.
//!
//! # What Ferry adds on top of OpenDAL
//!
//! * **A tree.** S3 has keys, not folders. Here a folder exists exactly
//!   while some key lies below it ([`Ability::EmptyFolders`] is off), and
//!   the checks a file system makes for free are made by asking: a write
//!   below a file, a write onto a folder and a listing of a file are all
//!   refused, as the contract says.
//! * **Rename**, which S3 lacks: copy, then delete (ARCHITECTURE §7.4).
//!   Declared, and declared not atomic.
//! * **Errors that mean something** ([`error`](self)): a wrong key is
//!   `Auth`, a refused path is `Permission`, a closed port is
//!   `Unreachable`, a full bucket is `Quota`.
//! * **The source file's time in user metadata**, under the key rclone
//!   uses ([`mtime`]), through [`S3Store::write_with_source_time`].
//! * **Pre-signed addresses** for system transfers on iOS
//!   (ARCHITECTURE §9.4): [`S3Store::presign_get`] and
//!   [`S3Store::presign_put`], so that no secret leaves the core.
//! * **A probe that learns whether writes can be conditional**, which
//!   varies by service ([`S3Store::probe`]).
//!
//! # What an entry carries
//!
//! `size`, `modified` (the service's `LastModified`, in whole seconds) and
//! `version` (the ETag, without its quotes). **The ETag is an opaque tag
//! and never a hash** (SPEC §8.4): multipart uploads produce ETags that
//! are not hashes, so [`Ability::ContentHash`] is off.
//!
//! # Cost
//!
//! The contract is paid for in requests. A `stat` is one `HEAD`, and a
//! second request (a one-key listing) when nothing is at the key. A
//! `write` is the upload, one listing to make sure the path is not a
//! folder, one `HEAD` afterwards for the entry, and one `HEAD` per parent
//! folder the store has not checked in the last minute.

mod config;
mod error;
pub mod mtime;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::{StreamExt, future, stream};
use opendal_core::{
    ErrorKind as Dal, Executor, HttpTransporter, Metadata, OperationContext, Operator, Writer,
    options,
};
use opendal_executor_tokio::TokioExecutor;
use opendal_http_transport_reqwest::ReqwestTransport;
use opendal_service_s3::S3;

use crate::ability::{Abilities, Ability, NameRules};
use crate::backend::net::{self, Redirects};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp, Version};
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::path::RelPath;
use crate::probe;
use crate::store::{
    ChangeCursor, ChangePage, Direct, DirectRequest, Precondition, ProbeCheck, ProbeOutcome,
    ProbeReport, Store, StoreExt, Usage, WriteOptions,
};

pub use config::{Addressing, S3Config};

/// The longest key S3 holds, in bytes.
const MAX_KEY_BYTES: usize = 1024;

/// The largest object one `PUT` can carry (ARCHITECTURE §9.4): larger files
/// cannot be handed to a system transfer and wait for a foreground run.
pub const MAX_SINGLE_PUT_BYTES: u64 = 5 * 1024 * 1024 * 1024;

/// The longest a pre-signed address can live: a week, the limit of the
/// signature format.
pub const MAX_PRESIGN: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long the address of a system transfer stays good
/// ([`Store::direct_request`], ARCHITECTURE §9.4): twelve hours. Long
/// enough for the system to get round to a transfer overnight, short
/// enough that an address that leaked is soon worth nothing.
pub const DIRECT_REQUEST_LIFE: Duration = Duration::from_secs(12 * 60 * 60);

/// How long the store remembers that a key is not an object, so that a run
/// writing many files into one folder asks about that folder once.
const NOT_AN_OBJECT_FOR: Duration = Duration::from_secs(60);

/// How many "not an object" answers are remembered before the memory is
/// emptied.
const NOT_AN_OBJECT_ENTRIES: usize = 4096;

/// How many copies or deletes run at once inside one folder rename.
const RENAME_CONCURRENCY: usize = 4;

/// A request another program can make without the secret key: the address
/// carries a signature that expires (ARCHITECTURE §9.4).
///
/// The address *is* the permission. It never goes in a log.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Presigned {
    /// `GET` or `PUT`.
    pub method: String,
    /// The signed address.
    pub url: String,
    /// Headers the request must carry for the signature to hold. Empty for
    /// a download.
    pub headers: Vec<(String, String)>,
}

impl fmt::Debug for Presigned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let without_query = self.url.split('?').next().unwrap_or_default();
        f.debug_struct("Presigned")
            .field("method", &self.method)
            .field("url", &format_args!("{without_query}?<signature hidden>"))
            .field("headers", &self.headers.len())
            .finish()
    }
}

/// One S3 location: a bucket, and a prefix inside it.
///
/// Cloning is cheap and shares the connection.
#[derive(Clone)]
pub struct S3Store {
    core: Arc<Core>,
    abilities: Abilities,
}

struct Core {
    op: Operator,
    label: String,
    part_size: usize,
    upload_concurrency: usize,
    /// Keys known, until the instant given, not to be objects.
    not_objects: Mutex<HashMap<String, Instant>>,
}

impl fmt::Debug for S3Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Store")
            .field("location", &self.core.label)
            .finish()
    }
}

/// The folder key for a path: `a/b/`, or the empty string for the root.
fn dir_key(path: &RelPath) -> String {
    if path.is_root() {
        String::new()
    } else {
        format!("{path}/")
    }
}

/// An ETag as a version tag: the text between the quotes. Stripping them
/// makes the tag the same whether it came from a header or a listing,
/// which some services quote differently.
fn version_of(etag: &str) -> Version {
    let etag = etag.trim();
    let bare = etag
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(etag);
    Version::new(bare)
}

/// A version tag as an `If-Match` value: quoted again, unless it is a weak
/// tag or already quoted.
fn etag_of(version: &Version) -> String {
    let tag = version.as_str();
    if tag.starts_with('"') || tag.starts_with("W/") {
        tag.to_owned()
    } else {
        format!("\"{tag}\"")
    }
}

/// The entry for an object.
fn file_entry(path: RelPath, meta: &Metadata) -> Entry {
    // HEAD gives whole seconds and a listing gives milliseconds on some
    // services, so both are cut to the second: a listing and a stat must
    // tell the same story.
    let modified = meta
        .last_modified()
        .map(|time| Timestamp::from_secs(time.into_inner().as_second()));
    Entry::file(path, meta.content_length())
        .with_modified(modified)
        .with_version(meta.etag().map(version_of))
}

fn refused_ability(what: &str, path: &RelPath) -> Error {
    Error::missing_ability(what).with_path(path)
}

/// What kind of write a failure came from, to read a failed condition.
#[derive(Clone, Copy)]
enum Condition {
    None,
    Absent,
    Version,
}

impl S3Store {
    /// Connects to a bucket. Nothing is sent until the first call.
    ///
    /// # Errors
    ///
    /// `Unsupported` when the settings cannot be used: no bucket, an
    /// endpoint that is not an address, a certificate that is not one.
    pub fn new(config: S3Config) -> Result<Self> {
        if config.bucket.trim().is_empty() {
            return Err(Error::unsupported("an S3 location needs a bucket"));
        }
        let endpoint = config.resolved_endpoint();
        if !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
            return Err(Error::unsupported(
                "an S3 endpoint starts with https:// or http://",
            ));
        }
        let prefix = config.clean_prefix();
        let mut builder = S3::default()
            .bucket(config.bucket.trim())
            .endpoint(&endpoint)
            .region(&config.region)
            .access_key_id(&config.access_key)
            .secret_access_key(&config.secret_key)
            .root(&format!("/{prefix}"))
            // Nothing is read from this machine: no ~/.aws, no environment,
            // no instance metadata. The app hands over the credentials
            // (SPEC §8.9), and a phone must not wait on an address that only
            // exists inside AWS.
            .disable_config_load()
            .disable_ec2_metadata();
        if let Some(token) = &config.session_token {
            builder = builder.session_token(token);
        }
        if config.addressing == Addressing::VirtualHost {
            builder = builder.enable_virtual_host_style();
        }
        let client = net::http_client(&config.tls, Redirects::Follow)?;
        let context = OperationContext::from_parts(
            HttpTransporter::new(ReqwestTransport::new(client)),
            Executor::with(TokioExecutor::default()),
        );
        let op = Operator::new(builder)
            .map_err(|error| {
                Error::unsupported(format!(
                    "the S3 settings cannot be used: {}",
                    error.message()
                ))
            })?
            .with_context(context);

        // A key is the prefix, a slash and the path, and may be 1024 bytes.
        let used = if prefix.is_empty() {
            0
        } else {
            prefix.len() + 1
        };
        let room = u32::try_from(MAX_KEY_BYTES.saturating_sub(used)).unwrap_or(0);
        let mut names = NameRules::object_key().with_max_path_bytes(room.max(1));
        // A listing is XML, which cannot carry most control characters.
        names.forbid_control_characters = true;

        let mut abilities = Abilities::none()
            .with(Ability::Write)
            .with(Ability::ModifiedTimes)
            .with(Ability::VersionTags)
            .with(Ability::Rename)
            .with(Ability::Copy)
            .with(Ability::CaseSensitive)
            .with(Ability::NormalizationSensitive)
            .with(Ability::AtomicWrites)
            .with(Ability::RangeReads)
            .with_modified_precision_ms(1_000)
            .with_names(names);
        abilities.set(Ability::WriteIfAbsent, config.conditional_writes);
        abilities.set(Ability::WriteIfVersion, config.conditional_writes);

        let label = if prefix.is_empty() {
            format!("s3://{} at {endpoint}", config.bucket.trim())
        } else {
            format!("s3://{}/{prefix} at {endpoint}", config.bucket.trim())
        };
        Ok(Self {
            core: Arc::new(Core {
                op,
                label,
                part_size: config.part_size.max(S3Config::MIN_PART_SIZE),
                upload_concurrency: config.upload_concurrency.max(1),
                not_objects: Mutex::new(HashMap::new()),
            }),
            abilities,
        })
    }

    /// This location, declaring what a probe found (ARCHITECTURE §6.3).
    ///
    /// Only what varies by service is taken from the report: whether the
    /// location can be written to, whether writes can be conditional, and
    /// the name rules. The rest is how this backend works and does not
    /// change.
    #[must_use]
    pub fn with_probed(&self, report: &ProbeReport) -> Self {
        let mut abilities = self.abilities;
        for ability in [
            Ability::Write,
            Ability::WriteIfAbsent,
            Ability::WriteIfVersion,
            Ability::CaseSensitive,
            Ability::NormalizationSensitive,
        ] {
            abilities.set(ability, report.abilities.has(ability));
        }
        abilities.names = abilities.names.intersect(&report.abilities.names);
        Self {
            core: Arc::clone(&self.core),
            abilities: abilities.coherent(),
        }
    }

    /// This location, declaring that writes can (or cannot) be conditional.
    #[must_use]
    pub fn with_conditional_writes(&self, on: bool) -> Self {
        let mut abilities = self.abilities;
        abilities.set(Ability::WriteIfAbsent, on);
        abilities.set(Ability::WriteIfVersion, on);
        Self {
            core: Arc::clone(&self.core),
            abilities,
        }
    }

    // ---- errors ----------------------------------------------------------

    /// Maps a failure, asking the service once more when a refusal did not
    /// say whether it was about the credentials or the path.
    async fn fail(&self, error: opendal_core::Error, path: &RelPath) -> Error {
        let verdict = error::map(error);
        if !verdict.unsure {
            return verdict.error.or_path(path);
        }
        // A HEAD was refused, and a HEAD reply has no body to say why. A
        // one-key listing does.
        match self.first_below("").await {
            Err(again) => {
                let second = error::map(again);
                if second.error.kind() == ErrorKind::Auth {
                    return second.error;
                }
                verdict.error.or_path(path)
            }
            Ok(_) => verdict.error.or_path(path),
        }
    }

    // ---- questions --------------------------------------------------------

    /// The first key at or below a folder key, if there is one.
    async fn first_below(&self, key: &str) -> opendal_core::Result<Option<String>> {
        let opts = options::ListOptions {
            limit: Some(1),
            recursive: true,
            ..Default::default()
        };
        let mut lister = self.core.op.lister_options(key, opts).await?;
        match lister.next().await {
            Some(Ok(entry)) => Ok(Some(entry.path().to_owned())),
            Some(Err(error)) => Err(error),
            None => Ok(None),
        }
    }

    /// Whether a folder exists: whether any key lies below it.
    async fn folder_exists(&self, path: &RelPath) -> Result<bool> {
        match self.first_below(&dir_key(path)).await {
            Ok(found) => Ok(found.is_some()),
            Err(error) => Err(self.fail(error, path).await),
        }
    }

    /// The object at exactly this key, if there is one.
    async fn head(&self, path: &RelPath) -> Result<Option<Entry>> {
        match self.core.op.stat(path.as_str()).await {
            Ok(meta) if meta.is_dir() => Ok(None),
            Ok(meta) => Ok(Some(file_entry(path.clone(), &meta))),
            Err(error) if error.kind() == Dal::NotFound => Ok(None),
            Err(error) => Err(self.fail(error, path).await),
        }
    }

    /// The object's metadata, for the parts an [`Entry`] does not carry.
    async fn head_meta(&self, path: &RelPath) -> Result<Metadata> {
        match self.core.op.stat(path.as_str()).await {
            Ok(meta) => Ok(meta),
            Err(error) if error.kind() == Dal::NotFound => Err(Error::not_found_at(path)),
            Err(error) => Err(self.fail(error, path).await),
        }
    }

    /// Fails with `Conflict`/`NotAFolder` when a parent of `path` is an
    /// object. A file system refuses to create below a file; S3 would not,
    /// so the store asks.
    async fn parents_are_not_files(&self, path: &RelPath) -> Result<()> {
        let mut unknown = Vec::new();
        {
            let now = Instant::now();
            let known = self
                .core
                .not_objects
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut parent = path.parent();
            while let Some(folder) = parent {
                if folder.is_root() {
                    break;
                }
                if known.get(folder.as_str()).is_none_or(|until| *until <= now) {
                    unknown.push(folder.clone());
                }
                parent = folder.parent();
            }
        }
        if unknown.is_empty() {
            return Ok(());
        }
        let answers = future::join_all(unknown.iter().map(|folder| self.head(folder))).await;
        let mut clear = Vec::new();
        for (folder, answer) in unknown.iter().zip(answers) {
            if answer?.is_some() {
                return Err(Error::conflict("a file is where a folder is needed")
                    .with_reason(Reason::NotAFolder)
                    .with_path(folder));
            }
            clear.push(folder.as_str().to_owned());
        }
        let until = Instant::now() + NOT_AN_OBJECT_FOR;
        let mut known = self
            .core
            .not_objects
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if known.len() + clear.len() > NOT_AN_OBJECT_ENTRIES {
            known.clear();
        }
        for key in clear {
            known.insert(key, until);
        }
        Ok(())
    }

    /// Forgets that a key was not an object: it is about to become one.
    fn now_an_object(&self, path: &RelPath) {
        self.core
            .not_objects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(path.as_str());
    }

    /// The error for a path that holds no object: `IsAFolder` when keys lie
    /// below it, `NotFound` otherwise.
    async fn folder_or_missing(&self, path: &RelPath) -> Error {
        match self.folder_exists(path).await {
            Ok(true) => Error::conflict("a folder is there, not a file")
                .with_reason(Reason::IsAFolder)
                .with_path(path),
            Ok(false) => Error::not_found_at(path),
            Err(error) => error,
        }
    }

    // ---- writing -------------------------------------------------------------

    /// [`Store::write`], also recording the source file's modified time in
    /// the object's user metadata, under rclone's key ([`mtime`]).
    ///
    /// S3 cannot set an object's own time, so this is not
    /// [`Ability::SetModified`] and [`WriteOptions::modified`] is still
    /// refused: the time is recorded for other tools to read, and Ferry
    /// does not rely on it (SPEC §8.4). Read it back with
    /// [`recorded_modified`](Self::recorded_modified).
    ///
    /// # Errors
    ///
    /// As [`Store::write`].
    pub async fn write_with_source_time(
        &self,
        path: &RelPath,
        body: Body,
        options: WriteOptions,
        source_modified: Option<Timestamp>,
    ) -> Result<Entry> {
        if path.is_root() {
            return Err(Error::conflict("the root is a folder")
                .with_reason(Reason::IsAFolder)
                .with_path(path));
        }
        if options.modified.is_some() {
            return Err(refused_ability("set a modified time", path));
        }
        let condition = match &options.precondition {
            Precondition::None => Condition::None,
            Precondition::Absent if self.abilities.has(Ability::WriteIfAbsent) => Condition::Absent,
            Precondition::Version(_) if self.abilities.has(Ability::WriteIfVersion) => {
                Condition::Version
            }
            Precondition::Absent => {
                return Err(refused_ability("write only when nothing is there", path));
            }
            Precondition::Version(_) => {
                return Err(refused_ability("write only over a known version", path));
            }
        };

        // What a file system would refuse, S3 would silently accept.
        let (parents, folder) =
            tokio::join!(self.parents_are_not_files(path), self.folder_exists(path));
        parents?;
        if folder? {
            return Err(Error::conflict("a folder is there, not a file")
                .with_reason(Reason::IsAFolder)
                .with_path(path));
        }

        let mut opts = options::WriteOptions {
            chunk: Some(self.core.part_size),
            concurrent: self.core.upload_concurrency,
            ..Default::default()
        };
        if let Some(time) = source_modified {
            opts.user_metadata = Some(HashMap::from([(
                mtime::MTIME_KEY.to_owned(),
                mtime::format(time),
            )]));
        }
        match &options.precondition {
            Precondition::Absent => opts.if_not_exists = true,
            Precondition::Version(version) => opts.if_match = Some(etag_of(version)),
            Precondition::None => {}
        }

        let writer = match self.core.op.writer_options(path.as_str(), opts).await {
            Ok(writer) => writer,
            Err(error) => return Err(self.write_failure(error, path, condition).await),
        };
        let mut upload = Upload::new(writer);
        let mut chunks = body.into_stream();
        let mut written: u64 = 0;
        while let Some(chunk) = chunks.next().await {
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(error) => {
                    upload.abort().await;
                    return Err(error.or_path(path));
                }
            };
            written = written.saturating_add(chunk.len() as u64);
            if options
                .expected_size
                .is_some_and(|expected| written > expected)
            {
                upload.abort().await;
                return Err(size_mismatch(options.expected_size, written, true, path));
            }
            if chunk.is_empty() {
                continue;
            }
            if let Err(error) = upload.write(chunk).await {
                upload.abort().await;
                return Err(self.write_failure(error, path, condition).await);
            }
        }
        if options
            .expected_size
            .is_some_and(|expected| written != expected)
        {
            upload.abort().await;
            return Err(size_mismatch(options.expected_size, written, false, path));
        }
        // Nothing is visible until this returns: a single PUT, or the call
        // that completes a multipart upload.
        if let Err(error) = upload.close().await {
            upload.abort().await;
            return Err(self.write_failure(error, path, condition).await);
        }
        upload.finished();
        self.now_an_object(path);
        match self.head(path).await? {
            Some(entry) => Ok(entry),
            None => Err(Error::unreachable(
                "the object was written but the service does not show it yet",
            )
            .with_path(path)),
        }
    }

    /// Maps a failed write, reading a failed condition as the conflict it
    /// is.
    async fn write_failure(
        &self,
        error: opendal_core::Error,
        path: &RelPath,
        condition: Condition,
    ) -> Error {
        let failed_condition = matches!(error.kind(), Dal::ConditionNotMatch | Dal::AlreadyExists);
        let missing = error.kind() == Dal::NotFound;
        let mapped = self.fail(error, path).await;
        let precondition_failed =
            failed_condition || (mapped.kind() == ErrorKind::Conflict && !mapped.is_retryable());
        match condition {
            Condition::Absent if precondition_failed => Error::conflict("a file is already there")
                .with_reason(Reason::AlreadyExists)
                .with_path(path),
            // Replacing a version of a file that is not there at all.
            Condition::Version if precondition_failed || missing => {
                Error::conflict("the file is not the version expected")
                    .with_reason(Reason::VersionMismatch)
                    .with_path(path)
            }
            _ => mapped,
        }
    }

    /// The modified time recorded in an object's user metadata by Ferry or
    /// by rclone, if there is one ([`mtime`]).
    ///
    /// # Errors
    ///
    /// `NotFound` when no object is at the path.
    pub async fn recorded_modified(&self, path: &RelPath) -> Result<Option<Timestamp>> {
        let meta = self.head_meta(path).await?;
        Ok(meta
            .user_metadata()
            .and_then(|user| user.get(mtime::MTIME_KEY))
            .and_then(mtime::parse))
    }

    // ---- pre-signed addresses -----------------------------------------------

    /// An address that downloads one object for `expires`, with no secret
    /// in it beyond the signature (ARCHITECTURE §9.4). Nothing is sent to
    /// the service: the address is computed here.
    ///
    /// # Errors
    ///
    /// `Unsupported` for the root or for a lifetime over a week.
    pub async fn presign_get(&self, path: &RelPath, expires: Duration) -> Result<Presigned> {
        self.presignable(path, expires)?;
        match self.core.op.presign_read(path.as_str(), expires).await {
            Ok(request) => Ok(presigned(&request)),
            Err(error) => Err(self.fail(error, path).await),
        }
    }

    /// An address that uploads one object in a single `PUT` for `expires`.
    /// With `source_modified`, the returned headers carry the source
    /// file's time ([`mtime`]) and the uploader must send them.
    ///
    /// The upload replaces whatever is at the path and checks nothing, so
    /// the caller verifies the result afterwards (ARCHITECTURE §9.4). An
    /// object over [`MAX_SINGLE_PUT_BYTES`] cannot be sent this way.
    ///
    /// # Errors
    ///
    /// `Unsupported` for the root, a lifetime over a week, or a `size` the
    /// service will not take in one request.
    pub async fn presign_put(
        &self,
        path: &RelPath,
        expires: Duration,
        size: Option<u64>,
        source_modified: Option<Timestamp>,
    ) -> Result<Presigned> {
        self.presign_put_with(path, expires, size, source_modified, false)
            .await
    }

    /// [`presign_put`](Self::presign_put), and with `only_if_absent` the
    /// request carries `If-None-Match: *`: a service that honours
    /// conditional writes then refuses it (412) when the path already
    /// holds an object, and replaces nothing.
    async fn presign_put_with(
        &self,
        path: &RelPath,
        expires: Duration,
        size: Option<u64>,
        source_modified: Option<Timestamp>,
        only_if_absent: bool,
    ) -> Result<Presigned> {
        self.presignable(path, expires)?;
        if size.is_some_and(|size| size > MAX_SINGLE_PUT_BYTES) {
            return Err(Error::unsupported(
                "an object over 5 GiB cannot be uploaded in one request",
            )
            .with_path(path));
        }
        let mut opts = options::WriteOptions {
            if_not_exists: only_if_absent,
            ..options::WriteOptions::default()
        };
        if let Some(time) = source_modified {
            opts.user_metadata = Some(HashMap::from([(
                mtime::MTIME_KEY.to_owned(),
                mtime::format(time),
            )]));
        }
        match self
            .core
            .op
            .presign_write_options(path.as_str(), expires, opts)
            .await
        {
            Ok(request) => Ok(presigned(&request)),
            Err(error) => Err(self.fail(error, path).await),
        }
    }

    fn presignable(&self, path: &RelPath, expires: Duration) -> Result<()> {
        if path.is_root() {
            return Err(Error::unsupported("only a file has an address").with_path(path));
        }
        if expires > MAX_PRESIGN || expires.is_zero() {
            return Err(Error::unsupported(
                "a pre-signed address lives between one second and one week",
            )
            .with_path(path));
        }
        Ok(())
    }

    // ---- listing ---------------------------------------------------------------

    /// The error for a listing that found nothing: the folder is missing,
    /// or it is a file.
    async fn nothing_listed(&self, dir: &RelPath) -> Error {
        match self.head(dir).await {
            Ok(Some(_)) => Error::conflict("a file is there, not a folder")
                .with_reason(Reason::NotAFolder)
                .with_path(dir),
            Ok(None) => Error::not_found_at(dir),
            Err(error) => error,
        }
    }

    async fn listing(&self, dir: &RelPath, recursive: bool) -> Result<EntryStream> {
        let opts = options::ListOptions {
            recursive,
            ..Default::default()
        };
        let mut lister = match self.core.op.lister_options(&dir_key(dir), opts).await {
            Ok(lister) => lister,
            Err(error) => return Err(self.fail(error, dir).await),
        };
        // The first page is fetched now, so that a missing folder is an
        // error from this call and not a surprise in the stream.
        let first = match lister.next().await {
            Some(Ok(entry)) => Some(entry),
            Some(Err(error)) => return Err(self.fail(error, dir).await),
            None => None,
        };
        if first.is_none() && !dir.is_root() {
            return Err(self.nothing_listed(dir).await);
        }
        let state = Listing {
            store: self.clone(),
            lister,
            first,
            dir: dir.clone(),
            ready: VecDeque::new(),
            folders: HashSet::new(),
            done: false,
        };
        Ok(Box::pin(stream::unfold(state, Listing::next)))
    }

    // ---- rename ------------------------------------------------------------------

    async fn copy_object(&self, from: &str, to: &str, at: &RelPath) -> Result<()> {
        match self.core.op.copy(from, to).await {
            Ok(_) => Ok(()),
            Err(error) => Err(self.fail(error, at).await),
        }
    }

    async fn delete_object(&self, key: &str, at: &RelPath) -> Result<()> {
        match self.core.op.delete(key).await {
            Ok(()) => Ok(()),
            Err(error) => Err(self.fail(error, at).await),
        }
    }

    /// Every key below a folder, markers included, relative to the
    /// location root.
    async fn keys_below(&self, dir: &RelPath) -> Result<Vec<String>> {
        let opts = options::ListOptions {
            recursive: true,
            ..Default::default()
        };
        let mut lister = match self.core.op.lister_options(&dir_key(dir), opts).await {
            Ok(lister) => lister,
            Err(error) => return Err(self.fail(error, dir).await),
        };
        let mut keys = Vec::new();
        while let Some(entry) = lister.next().await {
            match entry {
                Ok(entry) => keys.push(entry.path().to_owned()),
                Err(error) => return Err(self.fail(error, dir).await),
            }
        }
        Ok(keys)
    }

    /// Moves a folder: every object below it is copied, and only when all
    /// the copies exist are the originals deleted. A failure while copying
    /// leaves the source whole and removes what was copied; a failure
    /// while deleting leaves some objects at both names, never at neither.
    async fn rename_folder(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        let keys = self.keys_below(from).await?;
        let from_dir = dir_key(from);
        let to_dir = dir_key(to);
        let pairs: Vec<(String, String)> = keys
            .into_iter()
            .filter_map(|key| {
                let tail = key.strip_prefix(&from_dir)?.to_owned();
                Some((key, format!("{to_dir}{tail}")))
            })
            .collect();

        // Owned futures: each carries its own handle on the store, so the
        // stream borrows nothing.
        let mut copies = stream::iter(pairs.clone().into_iter().map(|(old, new)| {
            let (store, at) = (self.clone(), from.clone());
            async move { store.copy_object(&old, &new, &at).await }
        }))
        .buffer_unordered(RENAME_CONCURRENCY);
        // Every copy is waited for, even after one has failed: a request
        // abandoned here may still complete on the service, and would
        // leave an object at the destination that nothing knows about.
        let mut failure = None;
        while let Some(result) = copies.next().await {
            if let Err(error) = result {
                failure.get_or_insert(error);
            }
        }
        drop(copies);
        if let Some(error) = failure {
            // Undo: the source is whole, so the destination is removed
            // entirely. Deleting a key that was never copied is harmless.
            for (_, new) in &pairs {
                let _ = self.core.op.delete(new).await;
            }
            return Err(error);
        }
        for (_, new) in &pairs {
            if let Ok(path) = RelPath::new(new.trim_end_matches('/')) {
                self.now_an_object(&path);
            }
        }

        let mut deletes = stream::iter(pairs.into_iter().map(|(old, _)| {
            let (store, at) = (self.clone(), from.clone());
            async move { store.delete_object(&old, &at).await }
        }))
        .buffer_unordered(RENAME_CONCURRENCY);
        while let Some(result) = deletes.next().await {
            result?;
        }
        Ok(())
    }
}

fn size_mismatch(expected: Option<u64>, written: u64, more: bool, path: &RelPath) -> Error {
    let expected = expected.unwrap_or_default();
    let got = if more {
        format!("at least {written}")
    } else {
        written.to_string()
    };
    Error::corrupt(format!("{expected} bytes were promised and {got} arrived"))
        .with_reason(Reason::SizeMismatch)
        .with_path(path)
}

fn presigned(request: &opendal_core::raw::PresignedRequest) -> Presigned {
    Presigned {
        method: request.method().as_str().to_owned(),
        url: request.uri().to_string(),
        headers: request
            .header()
            .iter()
            .filter_map(|(name, value)| {
                Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
            })
            .collect(),
    }
}

/// An upload in progress, which cleans up after itself.
///
/// A write that fails, or whose future is dropped, must leave nothing
/// behind ([`Ability::AtomicWrites`]). Nothing is *visible* in either case,
/// because an object appears only when the upload completes; but the parts
/// of an unfinished multipart upload stay on the service, and are charged
/// for, until someone aborts it. So an upload that is neither finished nor
/// aborted when it is dropped aborts itself in the background.
struct Upload {
    writer: Option<Writer>,
}

impl Upload {
    fn new(writer: Writer) -> Self {
        Self {
            writer: Some(writer),
        }
    }

    async fn write(&mut self, chunk: Bytes) -> opendal_core::Result<()> {
        match &mut self.writer {
            Some(writer) => writer.write(chunk).await,
            None => Err(Self::ended()),
        }
    }

    async fn close(&mut self) -> opendal_core::Result<()> {
        match &mut self.writer {
            Some(writer) => writer.close().await.map(|_| ()),
            None => Err(Self::ended()),
        }
    }

    fn ended() -> opendal_core::Error {
        opendal_core::Error::new(Dal::Unexpected, "the upload has already ended")
    }

    fn finished(&mut self) {
        self.writer = None;
    }

    async fn abort(&mut self) {
        if let Some(mut writer) = self.writer.take() {
            let _ = writer.abort().await;
        }
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if let Some(mut writer) = self.writer.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = writer.abort().await;
            });
        }
    }
}

/// A listing being turned into entries, page by page.
struct Listing {
    store: S3Store,
    lister: opendal_core::Lister,
    first: Option<opendal_core::Entry>,
    dir: RelPath,
    ready: VecDeque<Entry>,
    /// Folders already yielded: a flat listing names a folder once per key
    /// below it, and a marker object names it again.
    folders: HashSet<RelPath>,
    done: bool,
}

impl Listing {
    async fn next(mut self) -> Option<(Result<Entry>, Self)> {
        loop {
            if let Some(entry) = self.ready.pop_front() {
                return Some((Ok(entry), self));
            }
            if self.done {
                return None;
            }
            let item = match self.first.take() {
                Some(entry) => Some(Ok(entry)),
                None => self.lister.next().await,
            };
            match item {
                None => self.done = true,
                Some(Err(error)) => {
                    self.done = true;
                    let error = self.store.fail(error, &self.dir).await;
                    return Some((Err(error), self));
                }
                Some(Ok(entry)) => self.take(&entry),
            }
        }
    }

    /// Queues the entries one listed key stands for: the folders above it
    /// that have not been seen, then the key itself.
    fn take(&mut self, listed: &opendal_core::Entry) {
        let key = listed.path();
        let is_folder = key.ends_with('/') || listed.metadata().is_dir();
        // A key Ferry cannot name (an empty segment, a `..`) is not shown:
        // nothing could be done with it through this interface.
        let Ok(path) = RelPath::new(key.trim_end_matches('/')) else {
            return;
        };
        if path == self.dir || !path.starts_with(&self.dir) {
            return;
        }
        // Folders between the listed folder and this key, outermost first.
        let mut above = Vec::new();
        let mut parent = path.parent();
        while let Some(folder) = parent {
            if folder == self.dir || folder.is_root() {
                break;
            }
            parent = folder.parent();
            above.push(folder);
        }
        for folder in above.into_iter().rev() {
            if self.folders.insert(folder.clone()) {
                self.ready.push_back(Entry::folder(folder));
            }
        }
        if is_folder {
            if self.folders.insert(path.clone()) {
                self.ready.push_back(Entry::folder(path));
            }
        } else {
            self.ready.push_back(file_entry(path, listed.metadata()));
        }
    }
}

#[async_trait]
impl Store for S3Store {
    fn abilities(&self) -> Abilities {
        self.abilities
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.listing(dir, false).await
    }

    /// One flat listing of everything below the folder, with the folders
    /// worked out from the keys (ARCHITECTURE §6.1).
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.listing(dir, true).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        if path.is_root() {
            // The root always exists, but asking must still find out
            // whether the bucket can be reached with these credentials.
            return match self.first_below("").await {
                Ok(_) => Ok(Entry::folder(RelPath::root())),
                Err(error) => Err(self.fail(error, path).await),
            };
        }
        if let Some(entry) = self.head(path).await? {
            return Ok(entry);
        }
        if self.folder_exists(path).await? {
            Ok(Entry::folder(path.clone()))
        } else {
            Err(Error::not_found_at(path))
        }
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        if path.is_root() {
            return Err(Error::conflict("the root is a folder")
                .with_reason(Reason::IsAFolder)
                .with_path(path));
        }
        let span: opendal_core::BytesRange = match range {
            None => (..).into(),
            Some(ByteRange {
                offset,
                length: None,
            }) => (offset..).into(),
            Some(ByteRange {
                offset,
                length: Some(length),
            }) => {
                // A range with an end is cut to the object's size first: S3
                // answers a range that runs past the end with what there
                // is, and OpenDAL reports the shortfall as a failure. One
                // HEAD; a read to the end of the file does not pay it.
                let Some(entry) = self.head(path).await? else {
                    return Err(self.folder_or_missing(path).await);
                };
                let size = entry.size.unwrap_or(u64::MAX);
                let end = offset.saturating_add(length).min(size);
                if offset >= end {
                    return Ok(Box::pin(stream::empty()));
                }
                (offset..end).into()
            }
        };
        let reader = match self.core.op.reader(path.as_str()).await {
            Ok(reader) => reader,
            Err(error) => return Err(self.fail(error, path).await),
        };
        let mut chunks = match reader.into_stream(span).await {
            Ok(chunks) => chunks,
            Err(error) => return self.read_failure(error, path).await,
        };
        // The request goes out when the stream is first polled. Polling it
        // here makes a missing file an error from this call.
        let first = match chunks.next().await {
            None => return Ok(Box::pin(stream::empty())),
            Some(Ok(buffer)) => buffer.to_bytes(),
            Some(Err(error)) => return self.read_failure(error, path).await,
        };
        let store = self.clone();
        let at = path.clone();
        let rest = stream::unfold((chunks, store, at, false), |state| async move {
            let (mut chunks, store, at, ended) = state;
            if ended {
                return None;
            }
            match chunks.next().await {
                None => None,
                Some(Ok(buffer)) => Some((Ok(buffer.to_bytes()), (chunks, store, at, false))),
                Some(Err(error)) => {
                    let error = store.fail(error, &at).await;
                    Some((Err(error), (chunks, store, at, true)))
                }
            }
        });
        let head = stream::once(future::ready(Ok::<Bytes, Error>(first)));
        Ok(Box::pin(head.chain(rest)))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.write_with_source_time(path, body, options, None).await
    }

    /// Checks that nothing in the way is a file, and creates nothing: a
    /// folder on S3 exists exactly while something is below it.
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Ok(());
        }
        if self.head(path).await?.is_some() {
            return Err(Error::conflict("a file is there, not a folder")
                .with_reason(Reason::NotAFolder)
                .with_path(path));
        }
        self.parents_are_not_files(path).await
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Err(Error::unsupported("the root cannot be deleted").with_path(path));
        }
        if self.head(path).await?.is_some() {
            return self.delete_object(path.as_str(), path).await;
        }
        // Not an object. A folder with anything in it is not empty; a
        // folder that exists only as another tool's marker object is, and
        // deleting it deletes the marker.
        let marker = dir_key(path);
        let opts = options::ListOptions {
            limit: Some(2),
            recursive: true,
            ..Default::default()
        };
        let mut lister = match self.core.op.lister_options(&marker, opts).await {
            Ok(lister) => lister,
            Err(error) => return Err(self.fail(error, path).await),
        };
        let mut only_marker = false;
        while let Some(entry) = lister.next().await {
            match entry {
                Ok(entry) if entry.path() == marker => only_marker = true,
                Ok(_) => {
                    return Err(Error::conflict("the folder is not empty")
                        .with_reason(Reason::FolderNotEmpty)
                        .with_path(path));
                }
                Err(error) => return Err(self.fail(error, path).await),
            }
        }
        if only_marker {
            self.delete_object(&marker, path).await
        } else {
            Err(Error::not_found_at(path))
        }
    }

    /// Copy, then delete (ARCHITECTURE §7.4). Not one step: between the
    /// two, the file is at both names.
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
        if self.try_stat(to).await?.is_some() {
            return Err(Error::conflict("the destination already exists")
                .with_reason(Reason::AlreadyExists)
                .with_path(to));
        }
        self.parents_are_not_files(to).await?;
        if source.is_folder() {
            self.rename_folder(from, to).await?;
            return Ok(Entry::folder(to.clone()));
        }
        self.copy_object(from.as_str(), to.as_str(), from).await?;
        self.now_an_object(to);
        let moved = self.head(to).await?;
        self.delete_object(from.as_str(), from).await?;
        moved.ok_or_else(|| {
            Error::unreachable("the object was copied but the service does not show it yet")
                .with_path(to)
        })
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if from.is_root() {
            return Err(Error::conflict("a folder cannot be copied")
                .with_reason(Reason::IsAFolder)
                .with_path(from));
        }
        if self.head(from).await?.is_none() {
            return Err(self.folder_or_missing(from).await);
        }
        if to.is_root() || self.try_stat(to).await?.is_some() {
            return Err(Error::conflict("the destination already exists")
                .with_reason(Reason::AlreadyExists)
                .with_path(to));
        }
        self.parents_are_not_files(to).await?;
        self.copy_object(from.as_str(), to.as_str(), from).await?;
        self.now_an_object(to);
        self.head(to).await?.ok_or_else(|| {
            Error::unreachable("the object was copied but the service does not show it yet")
                .with_path(to)
        })
    }

    async fn set_modified(&self, path: &RelPath, _time: Timestamp) -> Result<Entry> {
        Err(refused_ability("set a modified time", path))
    }

    async fn changes(&self, _cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        Err(Error::missing_ability("report changes"))
    }

    async fn usage(&self) -> Result<Usage> {
        Err(Error::missing_ability("report usage"))
    }

    /// A pre-signed address (ARCHITECTURE §9.4), good for
    /// [`DIRECT_REQUEST_LIFE`]. An upload carries `If-None-Match: *` where
    /// the service honours conditional writes, so that it cannot replace
    /// a file that appeared at the path after it was planned.
    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        let signed = match what {
            Direct::Download => self.presign_get(path, DIRECT_REQUEST_LIFE).await?,
            Direct::Upload { size, modified } => {
                self.presign_put_with(
                    path,
                    DIRECT_REQUEST_LIFE,
                    Some(size),
                    modified,
                    self.abilities.has(Ability::WriteIfAbsent),
                )
                .await?
            }
            #[allow(
                unreachable_patterns,
                reason = "the enum is non-exhaustive for callers"
            )]
            _ => return Err(Error::missing_ability("hand this transfer to the system")),
        };
        Ok(DirectRequest::new(
            signed.method,
            signed.url,
            signed.headers,
            DIRECT_REQUEST_LIFE,
        ))
    }

    /// The generic probe, run with conditional writes switched on so that
    /// it can see whether this service honours them, and then two checks
    /// of its own: that a write under a condition that *does* hold goes
    /// through. A service that refuses every conditional write is not one
    /// that supports them.
    async fn probe(&self) -> Result<ProbeReport> {
        let trial = self.with_conditional_writes(true);
        let mut report = probe::run(&trial).await?;
        if report.abilities.has(Ability::Write) {
            trial.confirm_conditions(&mut report).await?;
        }
        // The report is about this store, not the trial: what it declared
        // is what `self` declares.
        for check in &mut report.checks {
            check.declared = self.abilities.has(check.ability);
        }
        Ok(report)
    }
}

impl S3Store {
    /// Checks the positive half of each conditional write the generic
    /// probe saw refused, and withdraws the ability when it fails.
    async fn confirm_conditions(&self, report: &mut ProbeReport) -> Result<()> {
        let fatal = |error: &Error| {
            matches!(
                error.kind(),
                ErrorKind::Unreachable | ErrorKind::Auth | ErrorKind::Cancelled
            )
        };
        let name = format!(
            "{}confirm-{:016x}",
            probe::SCRATCH_PREFIX,
            Timestamp::now().as_millis().unsigned_abs()
        );
        let scratch = RelPath::root().join(&name)?;
        let path = scratch.join("conditional.txt")?;
        let outcome: Result<()> = async {
            if report.abilities.has(Ability::WriteIfAbsent) {
                let first = self
                    .write(&path, Body::from("one"), WriteOptions::new().if_absent())
                    .await;
                if let Err(error) = &first {
                    if fatal(error) {
                        return Err(error.clone());
                    }
                    withdraw(
                        report,
                        Ability::WriteIfAbsent,
                        format!(
                            "a write that required absence was refused where nothing was: {error}"
                        ),
                    );
                }
            }
            if report.abilities.has(Ability::WriteIfVersion) {
                let current = self.write_bytes(&path, Bytes::from_static(b"two")).await?;
                let replaced = match current.version {
                    Some(version) => {
                        self.write(
                            &path,
                            Body::from("three"),
                            WriteOptions::new().if_version(version),
                        )
                        .await
                    }
                    None => Err(Error::internal("a written object has no ETag")),
                };
                if let Err(error) = &replaced {
                    if fatal(error) {
                        return Err(error.clone());
                    }
                    withdraw(
                        report,
                        Ability::WriteIfVersion,
                        format!("a write that required the current version was refused: {error}"),
                    );
                }
            }
            Ok(())
        }
        .await;
        let _ = crate::remove_tree(self, &scratch).await;
        outcome
    }
}

/// Marks an ability the generic probe believed in as absent after all.
fn withdraw(report: &mut ProbeReport, ability: Ability, note: String) {
    report.abilities.set(ability, false);
    match report
        .checks
        .iter_mut()
        .find(|check| check.ability == ability)
    {
        Some(check) => {
            check.outcome = ProbeOutcome::Absent;
            check.note = note;
        }
        None => report
            .checks
            .push(ProbeCheck::new(ability, false, ProbeOutcome::Absent, note)),
    }
}

impl S3Store {
    /// What a read that failed before its first byte returns. A missing
    /// object may be a folder. A range that starts at or past the end is
    /// not an error: it is an empty answer.
    async fn read_failure(&self, error: opendal_core::Error, path: &RelPath) -> Result<ByteStream> {
        match error.kind() {
            Dal::RangeNotSatisfied => Ok(Box::pin(stream::empty())),
            Dal::NotFound => Err(self.folder_or_missing(path).await),
            _ => Err(self.fail(error, path).await),
        }
    }
}

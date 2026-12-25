//! The log the core keeps, and its export (SPEC §14.4, §18 "Log detail";
//! ARCHITECTURE §5.3).
//!
//! A small rotating text log in the support folder, `logs/ferry.log`,
//! for the day something went wrong overnight and nobody was looking.
//! Nothing is sent anywhere; the user exports it from Diagnostics
//! ([`Core::export_log`]).
//!
//! # What a line may hold
//!
//! | Level | Written when the setting is | May hold |
//! |---|---|---|
//! | `error`, `warn`, `info` | `normal` or `detailed` | IDs, counts, times, codes. **No path, no file name, no network name** |
//! | `debug` | `detailed` only | The same, and paths |
//!
//! **Never, at any level:** credentials, passwords, tokens, vault keys,
//! file contents, or a path inside a vault. The first line of defence is
//! that no such thing is ever passed to this module. The second is the
//! [`Scrubber`]: every secret that crosses the secret store, and every
//! password a call is given, is remembered in memory, and any line that
//! contains one has it replaced before the line is written. So do things
//! that look like credentials whatever they are: `Bearer …`, signed
//! query parameters, `password=…`.
//!
//! # Bounds
//!
//! One file is at most 2 MB; nine older files are kept, so the log never
//! exceeds 20 MB, and a file older than seven days is removed.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;

use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::FerryError;
use crate::events::Event;
use crate::runtime;
use crate::services::SecretStore;

/// The folder inside the support folder.
pub(crate) const FOLDER: &str = "logs";
const CURRENT: &str = "ferry.log";
/// One file's size limit.
const FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Older files kept beside the current one.
const KEPT: u32 = 9;
/// A file older than this is removed.
const MAX_AGE_MS: i64 = 7 * ferry_db::DAY_MS;
/// A secret shorter than this is not remembered: replacing every `ab`
/// in a log would say more about the secret than the log ever could.
const MIN_SECRET: usize = 4;
/// What a secret is replaced with.
const REDACTED: &str = "[redacted]";
/// The longest line written.
const MAX_LINE: usize = 2000;

/// How much a line matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    /// Paths allowed. Written only when the setting is `detailed`.
    Debug,
    /// Something happened.
    Info,
    /// Something is off and the core carried on.
    Warn,
    /// Something failed.
    Error,
}

impl Level {
    const fn word(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info ",
            Self::Warn => "warn ",
            Self::Error => "error",
        }
    }
}

/// The secrets the core has been shown, so that none can be written.
#[derive(Default)]
pub(crate) struct Scrubber {
    secrets: Mutex<Vec<String>>,
}

impl std::fmt::Debug for Scrubber {
    /// Never prints one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self
            .secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        write!(f, "Scrubber({count} secrets)")
    }
}

impl Scrubber {
    /// Remembers a secret, and when it is JSON every string inside it:
    /// a token is stored as a record, and a line would hold one field.
    pub(crate) fn remember(&self, secret: &str) {
        let mut found = Vec::new();
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(secret) {
            strings_of(&json, &mut found);
        }
        found.push(secret.to_owned());
        let mut secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        for secret in found {
            if secret.len() >= MIN_SECRET && !secrets.contains(&secret) {
                secrets.push(secret);
            }
        }
        // The longest first, so that a secret containing another is
        // replaced whole.
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    }

    /// A line with every remembered secret, and everything shaped like a
    /// credential, replaced.
    pub(crate) fn scrub(&self, line: &str) -> String {
        let mut out = line.to_owned();
        for secret in self
            .secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), REDACTED);
            }
        }
        scrub_shapes(&out)
    }
}

fn strings_of(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => out.push(text.clone()),
        serde_json::Value::Array(items) => items.iter().for_each(|item| strings_of(item, out)),
        serde_json::Value::Object(fields) => fields.values().for_each(|item| strings_of(item, out)),
        _ => {}
    }
}

/// Words after which the rest of the token is a credential whatever it
/// is, compared without regard to case.
const SHAPES: &[&str] = &[
    "bearer ",
    "basic ",
    "digest ",
    "authorization: ",
    "password=",
    "passwd=",
    "pwd=",
    "secret=",
    "token=",
    "access_token=",
    "refresh_token=",
    "client_secret=",
    "code=",
    "upload_id=",
    "x-amz-signature=",
    "x-amz-credential=",
    "x-amz-security-token=",
    "signature=",
    "sig=",
];

fn scrub_shapes(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < line.len() {
        let hit = SHAPES
            .iter()
            .filter_map(|shape| {
                lower[at..]
                    .find(shape)
                    .map(|found| (at + found, shape.len()))
            })
            .min();
        let Some((start, len)) = hit else {
            out.push_str(&line[at..]);
            break;
        };
        // A word boundary before it, so that `encode=` is not `code=`.
        let bounded = line[..start]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_ascii_alphanumeric() && before != '_' && before != '-');
        let value_from = start + len;
        if !bounded {
            out.push_str(&line[at..value_from]);
            at = value_from;
            continue;
        }
        // A header's value is the rest of it: a scheme and a credential.
        let whole = SHAPES
            .iter()
            .any(|shape| shape.ends_with(": ") && lower[start..].starts_with(shape));
        let value_len = line[value_from..]
            .find(|c: char| {
                if whole {
                    matches!(c, '"' | '\'' | '\n' | '\r')
                } else {
                    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ',' | ';' | ')' | '>')
                }
            })
            .unwrap_or(line.len() - value_from);
        out.push_str(&line[at..value_from]);
        if value_len > 0 {
            out.push_str(REDACTED);
        }
        at = value_from + value_len;
    }
    out
}

/// A secret store that shows the scrubber everything that passes.
pub(crate) struct WatchedSecrets {
    pub(crate) inner: Arc<dyn SecretStore>,
    pub(crate) scrubber: Arc<Scrubber>,
}

#[async_trait::async_trait]
impl SecretStore for WatchedSecrets {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        let value = self.inner.get(name).await?;
        if let Some(value) = &value {
            self.scrubber.remember(value);
        }
        Ok(value)
    }

    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        self.scrubber.remember(&value);
        self.inner.set(name, value).await
    }

    async fn delete(&self, name: String) -> Result<(), FerryError> {
        self.inner.delete(name).await
    }
}

/// The log: a folder, the open file, and the scrubber.
#[derive(Debug)]
pub(crate) struct Log {
    folder: PathBuf,
    file: Mutex<Option<(File, u64)>>,
    pub(crate) scrubber: Arc<Scrubber>,
}

impl Log {
    pub(crate) fn new(support: &Path, scrubber: Arc<Scrubber>) -> Self {
        Self {
            folder: support.join(FOLDER),
            file: Mutex::new(None),
            scrubber,
        }
    }

    fn path(&self, index: u32) -> PathBuf {
        match index {
            0 => self.folder.join(CURRENT),
            n => self.folder.join(format!("ferry.{n}.log")),
        }
    }

    /// The files that exist, oldest first.
    fn files(&self) -> Vec<PathBuf> {
        (0..=KEPT)
            .rev()
            .map(|index| self.path(index))
            .filter(|path| path.is_file())
            .collect()
    }

    fn open(&self) -> Option<(File, u64)> {
        std::fs::create_dir_all(&self.folder).ok()?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path(0))
            .ok()?;
        let size = file.metadata().map_or(0, |meta| meta.len());
        Some((file, size))
    }

    /// Moves every file one place along and drops the oldest, and any
    /// that has grown too old.
    fn rotate(&self) {
        let _ = std::fs::remove_file(self.path(KEPT));
        for index in (0..KEPT).rev() {
            let _ = std::fs::rename(self.path(index), self.path(index + 1));
        }
        self.drop_old();
    }

    fn drop_old(&self) {
        let now = now_ms();
        for index in 1..=KEPT {
            let path = self.path(index);
            let modified = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|age| i64::try_from(age.as_millis()).ok());
            if modified.is_some_and(|at| now - at > MAX_AGE_MS) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Writes one line. Failing to write is not an error anyone can act
    /// on: the line is lost and the core carries on.
    fn write(&self, level: Level, area: &str, message: &str) {
        let mut text = self.scrubber.scrub(message);
        // One line each: a message with a line break in it would let
        // whatever wrote it forge the next line.
        if text.contains(['\n', '\r']) {
            text = text.replace(['\n', '\r'], " ");
        }
        if text.len() > MAX_LINE {
            let mut end = MAX_LINE;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push('…');
        }
        let line = format!("{} {} {area}: {text}\n", stamp(now_ms()), level.word());
        let mut guard = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.as_ref().is_some_and(|(_, size)| *size >= FILE_BYTES) {
            *guard = None;
            self.rotate();
        }
        if guard.is_none() {
            *guard = self.open();
            if guard.as_ref().is_some_and(|(_, size)| *size >= FILE_BYTES) {
                *guard = None;
                self.rotate();
                *guard = self.open();
            }
        }
        if let Some((file, size)) = guard.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            *size += line.len() as u64;
        }
    }

    fn clear(&self) {
        let mut guard = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = None;
        for index in 0..=KEPT {
            let _ = std::fs::remove_file(self.path(index));
        }
    }
}

/// A time as `2026-12-25T10:11:12.123Z`.
pub(crate) fn stamp(ms: i64) -> String {
    let c = ferry_engine::names::civil(ms, 0);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        c.year,
        c.month,
        c.day,
        c.hour,
        c.minute,
        c.second,
        ms.rem_euclid(1000)
    )
}

fn detailed(shared: &Shared) -> bool {
    shared
        .db
        .setting(&ferry_db::keys::LOG_DETAIL)
        .is_ok_and(|detail| detail == "detailed")
}

/// Something happened. No path, no name of a file or a network.
pub(crate) fn info(shared: &Shared, area: &str, message: &str) {
    shared.log.write(Level::Info, area, message);
}

/// Something is off. No path, no name of a file or a network.
pub(crate) fn warn(shared: &Shared, area: &str, message: &str) {
    shared.log.write(Level::Warn, area, message);
}

/// Something failed. No path, no name of a file or a network.
pub(crate) fn error(shared: &Shared, area: &str, message: &str) {
    shared.log.write(Level::Error, area, message);
}

/// The detail, paths included, written only when the Log Detail setting
/// is `detailed`. The message is not built otherwise. Never for a path
/// inside a vault: the caller checks.
pub(crate) fn debug(shared: &Shared, area: &str, message: impl FnOnce() -> String) {
    if detailed(shared) {
        shared.log.write(Level::Debug, area, &message());
    }
}

/// Whether a location's names may be written at the detailed level:
/// never those inside a vault (SPEC §10.5).
fn names_may_be_logged(shared: &Shared, location_id: i64) -> bool {
    let mut next = Some(ferry_db::LocationId(location_id));
    for _ in 0..8 {
        let Some(id) = next else { return true };
        let Ok(location) = shared.db.location(id) else {
            return false;
        };
        if location.kind == ferry_db::LocationKind::Vault {
            return false;
        }
        next = location.parent_location_id;
    }
    false
}

/// Whether a pair's paths may be written at the detailed level.
fn pair_names_may_be_logged(shared: &Shared, pair_id: i64) -> bool {
    let Ok(pair) = shared.db.pair(ferry_db::PairId(pair_id)) else {
        return false;
    };
    let Ok(sync) = shared.db.sync(pair.sync_id) else {
        return false;
    };
    names_may_be_logged(shared, sync.hub_location_id.0)
        && names_may_be_logged(shared, pair.target_location_id.0)
}

/// Writes what the event stream says that is worth keeping. One reader
/// of the stream, so that the log and the screens cannot disagree.
pub(crate) fn record_event(shared: &Shared, event: &Event) {
    match event {
        Event::EnvironmentChanged { environment } => info(
            shared,
            "device",
            &format!(
                "network {:?}, power {}, low power {}, tailscale {}",
                environment.network,
                environment.on_power,
                environment.low_power_mode,
                crate::backends::tailscale_up(&environment.tailscale_addresses)
            ),
        ),
        Event::AppLockChanged { locked } => info(shared, "lock", &format!("app locked: {locked}")),
        Event::ConnectionStateChanged {
            connection_id,
            state,
        } => info(
            shared,
            "connection",
            &format!("connection {connection_id} is {state:?}"),
        ),
        Event::VaultUnlocked { vault_id } => {
            info(shared, "vault", &format!("vault {vault_id} unlocked"))
        }
        Event::VaultLocked { vault_id, reason } => info(
            shared,
            "vault",
            &format!("vault {vault_id} locked: {reason:?}"),
        ),
        Event::SyncRunStarted {
            run_id,
            sync_id,
            trigger,
        } => info(
            shared,
            "sync",
            &format!("run {run_id} of sync {sync_id} started ({trigger:?})"),
        ),
        Event::SyncPairPlanned {
            run_id,
            pair_id,
            summary,
            guards,
        } => info(
            shared,
            "sync",
            &format!(
                "run {run_id} pair {pair_id} planned: {} changes, {} guards",
                summary.changes,
                guards.len()
            ),
        ),
        Event::SyncPairFinished {
            run_id,
            pair_id,
            result,
            detail,
        } => info(
            shared,
            "sync",
            &format!(
                "run {run_id} pair {pair_id} ended {result:?}{}",
                detail
                    .as_deref()
                    .map(|detail| format!(": {detail}"))
                    .unwrap_or_default()
            ),
        ),
        Event::SyncItemFinished {
            run_id,
            pair_id,
            item_id,
            path,
            state,
            code,
        } => {
            if let Some(code) = code {
                warn(
                    shared,
                    "sync",
                    &format!("run {run_id} item {item_id} {state:?}: {code}"),
                );
            }
            debug(shared, "sync", || {
                if pair_names_may_be_logged(shared, *pair_id) {
                    format!("run {run_id} item {item_id} {state:?}: {path}")
                } else {
                    format!("run {run_id} item {item_id} {state:?}: (a name in a vault)")
                }
            });
        }
        Event::SyncConflictRaised {
            run_id,
            pair_id,
            kind,
            ..
        } => info(
            shared,
            "sync",
            &format!("run {run_id} pair {pair_id} conflict: {kind:?}"),
        ),
        Event::TransferChanged { transfer } => info(
            shared,
            "transfer",
            &format!(
                "job {} ({:?}) is {:?}{}",
                transfer.id,
                transfer.kind,
                transfer.state,
                transfer
                    .error_code
                    .as_deref()
                    .map(|code| format!(": {code}"))
                    .unwrap_or_default()
            ),
        ),
        Event::TransferItemFailed {
            transfer_id,
            failure,
        } => warn(
            shared,
            "transfer",
            &format!(
                "job {transfer_id} item failed: {}",
                failure.error.detail().code
            ),
        ),
        Event::ListingRefreshFailed {
            location_id, error, ..
        } => warn(
            shared,
            "browse",
            &format!(
                "listing of location {location_id} failed: {}",
                error.detail().code
            ),
        ),
        Event::Missed { count } => warn(shared, "events", &format!("{count} events not delivered")),
        _ => {}
    }
}

/// Starts the task that writes the event stream's part of the log.
pub(crate) fn follow_events(shared: &Arc<Shared>) -> Result<(), FerryError> {
    let Some(mut events) = shared.bus.receiver() else {
        return Ok(());
    };
    let core = Arc::downgrade(shared);
    shared.tasks.spawn_on(
        async move {
            loop {
                match events.recv().await {
                    Ok(Event::Stopped) => return,
                    Ok(event) => {
                        let Some(shared) = core.upgrade() else { return };
                        record_event(&shared, &event);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(count)) => {
                        let Some(shared) = core.upgrade() else { return };
                        warn(&shared, "log", &format!("{count} events not written"));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                }
            }
        },
        runtime::handle()?.handle(),
    );
    Ok(())
}

/// What the log holds now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct LogInfo {
    /// The folder the log is kept in.
    pub folder: String,
    /// How many files.
    pub files: u32,
    /// Their size together, in bytes. Never more than 20 MB.
    pub bytes: u64,
    /// The Log Detail setting: `normal` or `detailed`.
    pub detail: String,
}

/// An exported log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct LogExport {
    /// The file written.
    pub path: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Its lines, the heading included.
    pub lines: u64,
}

fn io_error(what: &str, path: &Path, error: &std::io::Error) -> FerryError {
    FerryError::new(crate::error::ErrorKind::Permission, "log.export.failed")
        .with_path(path.to_string_lossy())
        .with_message(format!("{what}: {error}"))
}

#[uniffi::export]
impl Core {
    /// What the log holds: where, how many files, how large
    /// (ARCHITECTURE §5.3).
    #[must_use]
    pub fn log_info(&self) -> LogInfo {
        let log = &self.shared.log;
        let files = log.files();
        LogInfo {
            folder: log.folder.to_string_lossy().into_owned(),
            files: u32::try_from(files.len()).unwrap_or(u32::MAX),
            bytes: files
                .iter()
                .filter_map(|path| std::fs::metadata(path).ok())
                .map(|meta| meta.len())
                .sum(),
            detail: if detailed(&self.shared) {
                "detailed"
            } else {
                "normal"
            }
            .to_owned(),
        }
    }

    /// Writes the whole log to one file at `destination`, oldest line
    /// first, under a heading that says which build wrote it. The file
    /// is what the user shares from Diagnostics; nothing is sent
    /// anywhere by the core (SPEC §14.4). It contains no credential,
    /// password, token, vault key or file content, and no path unless
    /// Log Detail was `detailed` when the line was written.
    ///
    /// # Errors
    ///
    /// `Permission`, code `log.export.failed`, with the path, when the
    /// file cannot be written.
    pub async fn export_log(&self, destination: String) -> Result<LogExport, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let build = crate::build_info::BuildInfo::current();
            let heading = format!(
                "Ferry log, exported {}\n{}\nschema {}, log detail {}\n\
                 This file holds no password, token or key, and no file content.\n\n",
                stamp(now_ms()),
                build.summary(),
                shared.start.schema_now,
                if detailed(&shared) {
                    "detailed"
                } else {
                    "normal"
                },
            );
            let files = shared.log.files();
            let scrubber = Arc::clone(&shared.log.scrubber);
            let done = tokio::task::spawn_blocking(move || -> Result<LogExport, FerryError> {
                let path = PathBuf::from(&destination);
                let mut out =
                    File::create(&path).map_err(|error| io_error("creating", &path, &error))?;
                let mut bytes = 0_u64;
                let mut lines = 0_u64;
                let mut put = |text: &str| -> Result<(), FerryError> {
                    // Scrubbed again: a secret first seen after a line
                    // was written is still not exported.
                    let text = scrubber.scrub(text);
                    out.write_all(text.as_bytes())
                        .map_err(|error| io_error("writing", &path, &error))?;
                    bytes += text.len() as u64;
                    lines += text.matches('\n').count() as u64;
                    Ok(())
                };
                put(&heading)?;
                for file in files {
                    // A file that went away while this ran was rotated
                    // out; what is left is still in order.
                    if let Ok(text) = std::fs::read(&file) {
                        put(&String::from_utf8_lossy(&text))?;
                    }
                }
                Ok(LogExport {
                    path: destination,
                    bytes,
                    lines,
                })
            })
            .await;
            match done {
                Ok(result) => result,
                Err(error) => Err(FerryError::internal("log.export.task", error)),
            }
        })
        .await
    }

    /// Removes the log.
    pub fn clear_log(&self) {
        self.shared.log.clear();
        info(&self.shared, "log", "cleared");
    }

    /// Writes a line of the app's own to the log, at the `info` level:
    /// what the platform did that the core cannot see (a background task
    /// granted, expired, refused). The same rules hold: no path, no
    /// name, nothing secret; the line is scrubbed like any other.
    pub fn log_note(&self, area: String, message: String) {
        let area: String = area
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .take(24)
            .collect();
        info(&self.shared, &format!("app.{area}"), &message);
    }
}

#[cfg(test)]
mod tests;

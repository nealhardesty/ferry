//! Files handed to the system to transfer (ARCHITECTURE §9.4, SPEC §15.5).
//!
//! On iOS the system can move a file while the app is suspended. The core
//! decides which files, makes the requests, and does the bookkeeping; the
//! app carries the requests to the system and carries the outcomes back.
//!
//! ```text
//! app                               core
//!  set_system_transfers(service)
//!  hand_over_transfers(sync, n) ->  plans; for each new file between a
//!                                   device folder and S3 or Drive:
//!                                   records it, asks the store for a
//!                                   request
//!  service.begin(request)       <-
//!  ... the system transfers, the app may be suspended or gone ...
//!  system_transfer_progress(id, bytes)
//!  system_transfer_finished(id, outcome) -> verifies both files; writes
//!                                   the snapshot row and "done" in one
//!                                   transaction, once
//! ```
//!
//! Three rules, each of them a promise kept (SPEC §7):
//!
//! * **Only a new file is handed over**, from a plan no guard holds. The
//!   system's request checks nothing before it writes, so it is never
//!   given a path that holds something (P1).
//! * **A run and the system never work on one sync at the same time.**
//!   Before a run starts, every transfer of its sync still in the
//!   system's hands is withdrawn, and the run waits for the platform to
//!   say each is stopped. An unattended wake leaves such a sync alone
//!   instead (`handed_over`).
//! * **Nothing is recorded that was not verified.** A transfer the system
//!   calls done is done when the source is still the file that was
//!   planned and the destination holds a file of its size. Otherwise it
//!   failed, nothing is written to the snapshot, and the next run plans
//!   the file like any other.
//!
//! **The request is a permission** (a signature, a session address, a
//! token). It exists in memory between the store and the service, is in
//! no log line and no database row, and its `Debug` shows none of it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use ferry_db::{
    Location, LocationKind, NewSystemTransfer, Side, SyncId, SystemTransfer, SystemTransferId,
    SystemTransferState as DbState,
};
use ferry_engine::{Handoff, HandoffClaim, Settled};
use ferry_store::backend::device::DeviceStore;
use ferry_store::{Direct, RelPath, Store};

use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

const HOUR_MS: i64 = 60 * 60 * 1000;

/// Why an unattended wake leaves a sync alone: its files are in the
/// system's hands (SPEC §16.3).
pub(crate) const HANDED_OVER: &str = "handed_over";

/// One header of a request.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct HttpHeader {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
}

/// One file for the system to transfer. **It is a permission:** whoever
/// holds `url` and `headers` can make the transfer until `good_until_ms`.
/// Give it to the system's transfer session and nowhere else: do not log
/// it, do not store it beyond what the session itself keeps.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct SystemTransferRequest {
    /// The transfer, for every later call about it.
    pub transfer_id: i64,
    /// Its sync.
    pub sync_id: i64,
    /// Whether the file goes to the server. Otherwise it comes from it.
    pub upload: bool,
    /// `PUT` or `GET`.
    pub method: String,
    /// The address.
    pub url: String,
    /// Headers the request must carry, exactly these.
    pub headers: Vec<HttpHeader>,
    /// For an upload: the file to send, an absolute path, sent whole as
    /// the body. `None` for a download: the system chooses where it
    /// leaves the bytes, and the app says where in
    /// [`SystemTransferOutcome::downloaded_path`].
    pub local_path: Option<String>,
    /// The file's name, for whatever the system shows.
    pub name: String,
    /// Its size in bytes.
    pub size: u64,
    /// When the request stops working, in Unix milliseconds. A transfer
    /// not finished by then fails and is handed over again another time.
    pub good_until_ms: i64,
}

impl std::fmt::Debug for SystemTransferRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemTransferRequest")
            .field("transfer_id", &self.transfer_id)
            .field("sync_id", &self.sync_id)
            .field("upload", &self.upload)
            .field("method", &self.method)
            .field("url", &"[redacted]")
            .field("headers", &self.headers.len())
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for HttpHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: [redacted]", self.name)
    }
}

/// How the system says a transfer ended.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct SystemTransferOutcome {
    /// The status of the server's answer. `None` when there was none: the
    /// transfer failed before one arrived.
    #[uniffi(default = None)]
    pub http_status: Option<u16>,
    /// The system's own word for a failure, when it gave one. It goes in
    /// the log, scrubbed; nothing is decided from it.
    #[uniffi(default = None)]
    pub error: Option<String>,
    /// For a download that arrived: where the system left the bytes, an
    /// absolute path the core can read. The core copies the file into
    /// place and removes this one.
    #[uniffi(default = None)]
    pub downloaded_path: Option<String>,
}

/// Where a system transfer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum SystemTransferState {
    /// Recorded; the system has not taken it yet.
    Prepared,
    /// In the system's hands.
    Handed,
    /// Arrived, verified, and recorded: the file is in step.
    Done,
    /// Did not arrive, or what arrived could not be verified. Nothing
    /// was recorded; the next run plans the file again.
    Failed,
    /// Taken back before it ended: a run of its sync was starting, or
    /// it was cancelled.
    Withdrawn,
}

impl From<DbState> for SystemTransferState {
    fn from(state: DbState) -> Self {
        match state {
            DbState::Prepared => Self::Prepared,
            DbState::Handed => Self::Handed,
            DbState::Done => Self::Done,
            DbState::Failed => Self::Failed,
            DbState::Withdrawn => Self::Withdrawn,
        }
    }
}

/// One file handed to the system, as the core records it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SystemTransferRecord {
    /// Its ID.
    pub id: i64,
    /// Its sync.
    pub sync_id: i64,
    /// The pair of that sync.
    pub pair_id: i64,
    /// The file's path below the folder it goes to.
    pub path: String,
    /// Whether it goes to the server.
    pub upload: bool,
    /// Its size in bytes.
    pub size: u64,
    /// Bytes the system last reported moved.
    pub bytes_done: u64,
    /// Where it stands.
    pub state: SystemTransferState,
    /// Why it failed or was withdrawn: `http_403`, `no_answer`,
    /// `destination_taken`, `source_changed`, `not_arrived`,
    /// `size_mismatch`, `content_mismatch`, `unverified`, `expired`,
    /// `not_taken`, `run_starting`, `cancelled`.
    pub error_code: Option<String>,
    /// When its request stops working, in Unix milliseconds.
    pub good_until_ms: i64,
    /// When it was recorded.
    pub created_ms: i64,
    /// When it ended.
    pub finished_ms: Option<i64>,
}

/// The system's transfer session, as the app wraps it (ARCHITECTURE
/// §9.3). On iOS: one background `URLSession`.
///
/// `begin` returns when the system has **taken** the request, not when
/// the transfer ends; the end is told with
/// [`Core::system_transfer_finished`], from the session's delegate,
/// whenever that is called, in this launch of the app or a later one.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait SystemTransfers: Send + Sync {
    /// Gives the system one request. An upload sends `local_path` as the
    /// body (an upload task from a file); a download is a download task.
    /// An error means the system did not take it; the core records the
    /// transfer as failed and the file waits for a run.
    async fn begin(&self, request: SystemTransferRequest) -> Result<(), FerryError>;

    /// Stops one transfer and returns once it is stopped: no byte of it
    /// will be sent after this returns. Stopping one that has already
    /// ended, or that the system no longer knows, is not an error. An
    /// error means it may still be running, and the core then starts no
    /// run of its sync.
    async fn cancel(&self, transfer_id: i64) -> Result<(), FerryError>;
}

/// What the core keeps for system transfers.
#[derive(Default)]
pub(crate) struct Handed {
    service: RwLock<Option<Arc<dyn SystemTransfers>>>,
}

impl std::fmt::Debug for Handed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handed")
            .field("service", &self.service().is_some())
            .finish()
    }
}

impl Handed {
    fn service(&self) -> Option<Arc<dyn SystemTransfers>> {
        self.service
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn record(row: &SystemTransfer, upload: bool) -> SystemTransferRecord {
    SystemTransferRecord {
        id: row.id.0,
        sync_id: row.sync_id.0,
        pair_id: row.pair_id.0,
        path: row.dest_path.clone(),
        upload,
        size: row.size,
        bytes_done: row.bytes_done,
        state: row.state.into(),
        error_code: row.error_code.clone(),
        good_until_ms: row.good_until,
        created_ms: row.created_at,
        finished_ms: row.finished_at,
    }
}

/// The two ends of a transfer: the folder on this device and the folder
/// on the server.
struct Ends {
    upload: bool,
    device: Location,
    remote: Location,
}

impl Shared {
    /// Which end of a pair is the device's and which the server's, when
    /// it has one of each that a system transfer can use: a plain folder
    /// on this device (not a picked folder, whose access ends with the
    /// app; not one iCloud keeps, whose files may not be here) and a
    /// folder on a connection. Anything else, a vault included, is not
    /// handed over.
    fn ends(&self, pair: ferry_db::PairId, to: Side) -> Option<Ends> {
        let pair = self.db.pair(pair).ok()?;
        let sync = self.db.sync(pair.sync_id).ok()?;
        let hub = self.db.location(sync.spec.hub_location_id).ok()?;
        let target = self.db.location(pair.target_location_id).ok()?;
        let (from, into) = match to {
            Side::Target => (hub, target),
            Side::Hub => (target, hub),
        };
        let plain = |location: &Location| {
            location.kind == LocationKind::Device
                && location.bookmark.is_none()
                && location.parent_location_id.is_none()
                && !self.is_cloud_location(location.id.0)
        };
        match (from.kind, into.kind) {
            (LocationKind::Device, LocationKind::Remote) if plain(&from) => Some(Ends {
                upload: true,
                device: from,
                remote: into,
            }),
            (LocationKind::Remote, LocationKind::Device) if plain(&into) => Some(Ends {
                upload: false,
                device: into,
                remote: from,
            }),
            _ => None,
        }
    }

    fn transfer_record(&self, row: &SystemTransfer) -> SystemTransferRecord {
        let upload = self
            .ends(row.pair_id, row.to_side)
            .is_none_or(|ends| ends.upload);
        record(row, upload)
    }

    /// Whether a sync has files in the system's hands whose requests
    /// still work, and until when.
    pub(crate) fn handed_over_until(&self, sync: SyncId) -> Option<i64> {
        let now = now_ms();
        self.db
            .system_transfers(Some(sync), true)
            .ok()?
            .iter()
            .filter(|row| row.good_until > now)
            .map(|row| row.good_until)
            .max()
    }

    /// Ends the transfers whose requests stopped working a while ago:
    /// the system can no longer finish them.
    async fn expire_transfers(&self, sync: Option<SyncId>) {
        let now = now_ms();
        let Ok(live) = self.db.system_transfers(sync, true) else {
            return;
        };
        for row in live {
            if row.good_until + HOUR_MS >= now {
                continue;
            }
            if let Some(service) = self.handed.service() {
                let _ = service.cancel(row.id.0).await;
            }
            let _ =
                self.db
                    .end_system_transfer(row.id, DbState::Failed, Some("expired"), None, now);
        }
    }

    /// Takes back every transfer of a sync that has not ended, before a
    /// run of it starts. The run and the system must not both write the
    /// same files, so this returns only when the platform has said each
    /// one is stopped.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `transfers.system.busy`, when one may still be
    /// running: the platform could not stop it, or the app has not yet
    /// handed the core its transfer service in this launch.
    pub(crate) async fn withdraw_transfers(&self, sync: SyncId) -> Result<(), FerryError> {
        self.expire_transfers(Some(sync)).await;
        let live = self.db.system_transfers(Some(sync), true)?;
        if live.is_empty() {
            return Ok(());
        }
        let service = self.handed.service();
        for row in live {
            // One only recorded is asked about too: the system may have
            // taken it in the moment before that could be written down.
            if !row.state.is_ended() {
                let stopped = match &service {
                    Some(service) => service.cancel(row.id.0).await.is_ok(),
                    None => false,
                };
                if !stopped {
                    crate::log::warn(
                        self,
                        "transfer",
                        &format!(
                            "system transfer {} could not be stopped; no run starts",
                            row.id.0
                        ),
                    );
                    return Err(FerryError::new(ErrorKind::Conflict, "transfers.system.busy")
                        .with_message(
                            "the system is still transferring files of this sync and could not be stopped",
                        ));
                }
            }
            self.db.end_system_transfer(
                row.id,
                DbState::Withdrawn,
                Some("run_starting"),
                None,
                now_ms(),
            )?;
        }
        crate::log::info(
            self,
            "transfer",
            &format!("sync {}: system transfers withdrawn for a run", sync.0),
        );
        Ok(())
    }

    async fn hand_over(
        self: &Arc<Self>,
        sync_id: i64,
        limit: u32,
    ) -> Result<Vec<SystemTransferRecord>, FerryError> {
        let Some(service) = self.handed.service() else {
            return Err(
                FerryError::new(ErrorKind::Unsupported, "transfers.system.none")
                    .with_message("this build has no system transfer session"),
            );
        };
        let sync = SyncId(sync_id);
        let row = self.db.sync(sync)?;
        // A sync that is running, switched off, or waiting for a person
        // has nothing handed over behind it.
        if !row.spec.enabled || self.is_running(sync_id) || self.awaits_approval(sync) {
            return Ok(Vec::new());
        }
        self.expire_transfers(Some(sync)).await;
        let device = self
            .environment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let environment = crate::sync_runs::environment(&device);
        let candidates = self.engine()?.handoffs(sync, &environment).await?;
        let live: Vec<(ferry_db::PairId, String)> = self
            .db
            .system_transfers(Some(sync), true)?
            .into_iter()
            .map(|row| (row.pair_id, row.snapshot_key))
            .collect();

        let mut out = Vec::new();
        for handoff in candidates {
            if out.len() >= limit as usize {
                break;
            }
            if live
                .iter()
                .any(|(pair, key)| *pair == handoff.pair && *key == handoff.key)
            {
                continue;
            }
            let Some(ends) = self.ends(handoff.pair, handoff.to) else {
                continue;
            };
            match self.hand_one(&service, sync, &handoff, &ends).await {
                Ok(Some(record)) => out.push(record),
                Ok(None) => {}
                // The server did not answer: the rest would not either.
                Err(error) if error.kind() == ErrorKind::Unreachable => break,
                Err(error) => crate::log::warn(
                    self,
                    "transfer",
                    &format!("not handed over: {}", error.detail().code),
                ),
            }
        }
        if !out.is_empty() {
            crate::log::info(
                self,
                "transfer",
                &format!("sync {sync_id}: {} file(s) handed to the system", out.len()),
            );
        }
        Ok(out)
    }

    /// Hands one file over. `None` when this file cannot go this way.
    async fn hand_one(
        &self,
        service: &Arc<dyn SystemTransfers>,
        sync: SyncId,
        handoff: &Handoff,
        ends: &Ends,
    ) -> Result<Option<SystemTransferRecord>, FerryError> {
        let Some(size) = handoff.source.size else {
            return Ok(None);
        };
        let remote = self.store(ends.remote.id.0).await?;
        let (path, what) = if ends.upload {
            (
                &handoff.dest,
                Direct::Upload {
                    size,
                    modified: handoff.source.modified,
                },
            )
        } else {
            (&handoff.source.path, Direct::Download)
        };
        let request = match remote.direct_request(path, what).await {
            Ok(request) => request,
            // This store has no such thing, or not for a file this size.
            Err(error) if error.kind() == ferry_store::ErrorKind::Unsupported => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let now = now_ms();
        let good_until =
            now.saturating_add(i64::try_from(request.good_for.as_millis()).unwrap_or(i64::MAX));
        let Some(row) = self.db.create_system_transfer(
            &NewSystemTransfer {
                sync_id: sync,
                pair_id: handoff.pair,
                snapshot_key: handoff.key.clone(),
                source_path: handoff.source.path.as_str().to_owned(),
                dest_path: handoff.dest.as_str().to_owned(),
                to_side: handoff.to,
                size,
                source_modified: handoff
                    .source
                    .modified
                    .map(ferry_store::Timestamp::as_millis),
                source_version: handoff
                    .source
                    .version
                    .as_ref()
                    .map(|version| version.as_str().to_owned()),
                good_until,
            },
            now,
        )?
        else {
            return Ok(None);
        };
        let local_path = ends.upload.then(|| {
            local_file(&ends.device, &handoff.source.path)
                .to_string_lossy()
                .into_owned()
        });
        let outgoing = SystemTransferRequest {
            transfer_id: row.id.0,
            sync_id: sync.0,
            upload: ends.upload,
            method: request.method,
            url: request.url,
            headers: request
                .headers
                .into_iter()
                .map(|(name, value)| HttpHeader { name, value })
                .collect(),
            local_path,
            name: handoff.dest.name().to_owned(),
            size,
            good_until_ms: good_until,
        };
        match service.begin(outgoing).await {
            Ok(()) => {
                self.db.hand_system_transfer(row.id)?;
            }
            Err(error) => {
                crate::log::warn(
                    self,
                    "transfer",
                    &format!(
                        "system transfer {} was not taken: {}",
                        row.id.0,
                        error.detail().code
                    ),
                );
                self.db.end_system_transfer(
                    row.id,
                    DbState::Failed,
                    Some("not_taken"),
                    None,
                    now_ms(),
                )?;
            }
        }
        let row = self.db.system_transfer(row.id)?;
        Ok(Some(record(&row, ends.upload)))
    }

    async fn transfer_finished(
        self: &Arc<Self>,
        transfer_id: i64,
        outcome: SystemTransferOutcome,
    ) -> Result<SystemTransferRecord, FerryError> {
        let id = SystemTransferId(transfer_id);
        let row = self.db.system_transfer(id)?;
        let downloaded = outcome.downloaded_path.as_deref().map(PathBuf::from);
        let end = self
            .settle_transfer(&row, &outcome, downloaded.as_deref())
            .await;
        // Whatever happened, the system's copy of a download is not kept.
        if let Some(path) = &downloaded {
            let _ = tokio::fs::remove_file(path).await;
        }
        let (state, code) = end?;
        if state != DbState::Done {
            // `Done` was written with its snapshot row, by the engine's
            // commit. Everything else ends here; a transfer that had
            // ended already is left as it ended.
            self.db
                .end_system_transfer(id, state, code.as_deref(), None, now_ms())?;
        }
        let row = self.db.system_transfer(id)?;
        let words = match (&row.state, &row.error_code) {
            (DbState::Done, _) => "done".to_owned(),
            (state, code) => format!("{state} ({})", code.as_deref().unwrap_or("no code")),
        };
        if let Some(error) = &outcome.error {
            crate::log::warn(
                self,
                "transfer",
                &format!("system transfer {transfer_id}: {error}"),
            );
        }
        crate::log::info(
            self,
            "transfer",
            &format!("system transfer {transfer_id}: {words}"),
        );
        Ok(self.transfer_record(&row))
    }

    /// Decides how a transfer the system reported ended. `Done` means the
    /// snapshot row and the state are already written.
    async fn settle_transfer(
        self: &Arc<Self>,
        row: &SystemTransfer,
        outcome: &SystemTransferOutcome,
        downloaded: Option<&Path>,
    ) -> Result<(DbState, Option<String>), FerryError> {
        if row.state.is_ended() {
            // Told before. What was decided then stands.
            return Ok((row.state, row.error_code.clone()));
        }
        let failed = |code: &str| Ok((DbState::Failed, Some(code.to_owned())));
        match outcome.http_status {
            None => return failed("no_answer"),
            // The path held something by the time the request arrived,
            // and the server refused to replace it.
            Some(412) => return failed("destination_taken"),
            Some(status) if !(200..300).contains(&status) => {
                return failed(&format!("http_{status}"));
            }
            Some(_) => {}
        }
        let upload = self
            .ends(row.pair_id, row.to_side)
            .is_none_or(|ends| ends.upload);
        let arrived: Option<(Arc<dyn Store>, RelPath)> = if upload {
            None
        } else {
            // The bytes are wherever the system left them: that folder,
            // read as a store, for as long as this call lasts.
            let found = downloaded.and_then(|path| {
                let name = RelPath::new(path.file_name()?.to_str()?).ok()?;
                let folder: Arc<dyn Store> = Arc::new(DeviceStore::new(path.parent()?));
                Some((folder, name))
            });
            let Some(found) = found else {
                return failed("not_arrived");
            };
            Some(found)
        };
        let (Ok(source), Ok(dest)) = (RelPath::new(&row.source_path), RelPath::new(&row.dest_path))
        else {
            return failed("unverified");
        };
        let claim = HandoffClaim {
            pair: row.pair_id,
            key: row.snapshot_key.clone(),
            to: row.to_side,
            source,
            dest,
            size: row.size,
            modified: row.source_modified,
            version: row.source_version.clone(),
            arrived,
        };
        let db = self.db.clone();
        let (id, pair) = (row.id, row.pair_id);
        let settled = self
            .engine()?
            .settle_handoff(&claim, move |change| {
                Ok(db.end_system_transfer(
                    id,
                    DbState::Done,
                    None,
                    Some((pair, std::slice::from_ref(&change))),
                    now_ms(),
                )?)
            })
            .await;
        match settled {
            Ok(Settled::Recorded(_)) => Ok((DbState::Done, None)),
            Ok(Settled::Not(why)) => failed(why),
            Err(error) => {
                // A side could not be looked at. Nothing is recorded on
                // trust: the next run looks, and finds the file there.
                crate::log::warn(
                    self,
                    "transfer",
                    &format!(
                        "system transfer {} could not be verified: {}",
                        row.id.0,
                        FerryError::from(error).detail().code
                    ),
                );
                failed("unverified")
            }
        }
    }

    async fn cancel_transfer(&self, transfer_id: i64) -> Result<SystemTransferRecord, FerryError> {
        let id = SystemTransferId(transfer_id);
        let row = self.db.system_transfer(id)?;
        if !row.state.is_ended() {
            // Whether marked as taken or not: see `withdraw_transfers`.
            if !row.state.is_ended() {
                let Some(service) = self.handed.service() else {
                    return Err(
                        FerryError::new(ErrorKind::Unsupported, "transfers.system.none")
                            .with_message("this build has no system transfer session"),
                    );
                };
                service.cancel(transfer_id).await?;
            }
            self.db.end_system_transfer(
                id,
                DbState::Withdrawn,
                Some("cancelled"),
                None,
                now_ms(),
            )?;
        }
        Ok(self.transfer_record(&self.db.system_transfer(id)?))
    }
}

/// Where a file of a device location is on disk.
fn local_file(location: &Location, path: &RelPath) -> PathBuf {
    let mut out = PathBuf::from(&location.root_path);
    for part in path.as_str().split('/') {
        out.push(part);
    }
    out
}

#[uniffi::export]
impl Core {
    /// Hands the core the system's transfer session (ARCHITECTURE §9.3).
    /// Call it once, after [`Core::start`], in every launch, before
    /// anything is synced: while transfers from an earlier launch are in
    /// the system's hands and the core has no way to stop them, it starts
    /// no run of their syncs.
    pub fn set_system_transfers(&self, service: Arc<dyn SystemTransfers>) {
        *self
            .shared
            .handed
            .service
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(service);
    }

    /// Hands up to `limit` files of a sync to the system: the new files a
    /// run would copy now between a folder on this device and S3 or
    /// Google Drive. Call it when the time for a run is about to end with
    /// work left (a sync that waits as `out_of_time`), or instead of a
    /// run when there is no time for one.
    ///
    /// Returns what was handed over, which may be nothing: when the sync
    /// is running, off, or waiting for approval; when a condition is
    /// unmet or a side cannot be reached; when nothing it would do is a
    /// new file between such folders. A file the system did not take is
    /// in the list as `Failed`, code `not_taken`.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `transfers.system.none`, before
    /// [`Core::set_system_transfers`]; `NotFound`.
    pub async fn hand_over_transfers(
        &self,
        sync_id: i64,
        limit: u32,
    ) -> Result<Vec<SystemTransferRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.hand_over(sync_id, limit).await }).await
    }

    /// Notes how far a transfer has got, for the interface. May be
    /// called as often as the system reports; says nothing about the
    /// outcome.
    pub fn system_transfer_progress(&self, transfer_id: i64, bytes_done: u64) {
        let _ = self
            .shared
            .db
            .note_system_transfer_progress(SystemTransferId(transfer_id), bytes_done);
    }

    /// Tells the core that the system finished with a transfer, well or
    /// badly. The core verifies both files, and only then records the
    /// file as in step, in the same transaction as the transfer's end.
    ///
    /// **Safe to call twice**, and from a later launch: a transfer ends
    /// once, and the second call returns what the first decided. A
    /// downloaded file is removed from where the system left it, whatever
    /// the outcome.
    ///
    /// # Errors
    ///
    /// `NotFound` for a transfer the core does not know (its sync was
    /// removed); `Internal` when the database fails.
    pub async fn system_transfer_finished(
        &self,
        transfer_id: i64,
        outcome: SystemTransferOutcome,
    ) -> Result<SystemTransferRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.transfer_finished(transfer_id, outcome).await }).await
    }

    /// The system transfers of a sync, or of every sync, newest first:
    /// with `live_only`, those that have not ended. After a launch, the
    /// app compares the live ones with what its session still holds, and
    /// reports as finished with no answer any the session has lost.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn system_transfers(
        &self,
        sync_id: Option<i64>,
        live_only: bool,
    ) -> Result<Vec<SystemTransferRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.expire_transfers(sync_id.map(SyncId)).await;
            Ok(shared
                .db
                .system_transfers(sync_id.map(SyncId), live_only)?
                .iter()
                .map(|row| shared.transfer_record(row))
                .collect())
        })
        .await
    }

    /// Stops one transfer and records it as withdrawn. One that has
    /// ended is returned as it ended.
    ///
    /// # Errors
    ///
    /// `NotFound`; the service's own error when it could not stop it, in
    /// which case nothing is recorded.
    pub async fn cancel_system_transfer(
        &self,
        transfer_id: i64,
    ) -> Result<SystemTransferRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.cancel_transfer(transfer_id).await }).await
    }
}

#[cfg(test)]
mod tests;

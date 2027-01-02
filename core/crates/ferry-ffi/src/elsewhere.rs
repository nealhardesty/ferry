//! A side of a sync that comes to lead elsewhere (SPEC §6.19): a connection
//! given another address, an account another person's sign-in, a folder
//! another path, a sync another first folder.
//!
//! What a sync remembers is true only of the folders it was learned from.
//! Read against another folder, every file that is missing there looks
//! deleted and would be deleted on the other side (SPEC §7, P1). So:
//!
//! 1. the runs of every sync concerned are ended, and no new one starts; so
//!    are the copies, moves and deletions in the queue;
//! 2. the change and the forgetting are one transaction (`ferry-db`), in
//!    which those copies, moves and deletions end for good;
//! 3. what was built for the old place is dropped: stores, unlocked vaults,
//!    and a plan that waited for approval;
//! 4. runs and transfers may start again. The first run is a first run, which never deletes,
//!    and it shows its plan and waits.
//!
//! A run keeps the read half of its sync's lock from before it opens a
//! store until it has written everything it writes, so nothing learned at
//! the old place is written after the change.

use std::collections::{BTreeMap, HashMap};
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ferry_db::{Reached, SyncId, Through};
use tokio::sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};

use crate::backends;
use crate::connections::{ConnectionDraft, ConnectionSettings};
use crate::core::Shared;
use crate::error::FerryError;
use crate::vaults::LockReason;

/// One lock for each sync: held for reading by its runs, and for writing by
/// a change of where one of its sides leads.
#[derive(Debug, Default)]
pub(crate) struct Gates {
    locks: Mutex<HashMap<i64, Arc<RwLock<()>>>>,
    /// How many such changes there were. An approval given before one is
    /// not an approval of what comes after it.
    changes: AtomicU64,
}

impl Gates {
    fn lock_of(&self, sync_id: i64) -> Arc<RwLock<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(sync_id).or_default())
    }

    /// Waits until no change is being made to where a sync's sides lead,
    /// and holds the next one off for as long as the answer is kept.
    pub(crate) async fn enter(&self, sync_id: i64) -> OwnedRwLockReadGuard<()> {
        self.lock_of(sync_id).read_owned().await
    }

    /// How many changes there were.
    pub(crate) fn changes(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }
}

/// Syncs of which no run is under way, and none starts while this is kept;
/// and the same of transfers, for locations.
#[must_use]
pub(crate) struct Still {
    syncs: BTreeMap<i64, OwnedRwLockWriteGuard<()>>,
    transfers: Option<ferry_ops::Held>,
}

impl Shared {
    /// Ends the runs of these syncs, waits until they have ended, and lets
    /// none start until the answer is dropped.
    pub(crate) async fn still(&self, syncs: &[SyncId]) -> Still {
        // Always in the order of their IDs, so that two changes at once
        // cannot wait for each other.
        let mut held: BTreeMap<i64, _> = syncs.iter().map(|sync| (sync.0, None)).collect();
        for (sync_id, slot) in &mut held {
            let mut turn = pin!(self.syncs.gates.lock_of(*sync_id).write_owned());
            let mut asked = false;
            let guard = std::future::poll_fn(|cx| {
                let polled = turn.as_mut().poll(cx);
                // In line first, and only then are the runs ended: one
                // that comes later waits behind this change.
                if polled.is_pending() && !asked {
                    asked = true;
                    for run in self.running_runs() {
                        if run.sync_id() == *sync_id {
                            run.cancel();
                        }
                    }
                }
                polled
            })
            .await;
            *slot = Some(guard);
        }
        Still {
            syncs: held
                .into_iter()
                .filter_map(|(id, guard)| Some((id, guard?)))
                .collect(),
            transfers: None,
        }
    }

    /// As [`Shared::still`], for every sync reached through something, and
    /// for the queue: no copy, move or deletion there runs or starts.
    pub(crate) async fn still_through(&self, through: Through) -> Result<Still, FerryError> {
        loop {
            let before = self.db.reached(through)?;
            let mut still = self.still(&before.syncs).await;
            let held = self.ops.hold(&before.locations).await?;
            // A sync or a location may have been made while this waited.
            let now = self.db.reached(through)?;
            if held.covers(&now.locations)
                && now
                    .syncs
                    .iter()
                    .all(|sync| still.syncs.contains_key(&sync.0))
            {
                still.transfers = Some(held);
                for sync in now.syncs {
                    // What the system still carries is for the old place.
                    // One that cannot be stopped is ended with the change,
                    // in the same transaction, and is never recorded.
                    let _ = self.withdraw_transfers(sync).await;
                }
                return Ok(still);
            }
        }
    }

    /// Makes `change`, which leads something elsewhere and forgets what was
    /// learned through it in one transaction, and drops what was built.
    pub(crate) async fn lead_elsewhere<T>(
        &self,
        still: Still,
        through: Through,
        change: impl FnOnce() -> Result<T, FerryError>,
    ) -> Result<T, FerryError> {
        let Reached {
            locations, vaults, ..
        } = self.db.reached(through)?;
        // Before the change: if the app dies in between, a save asks once
        // more than it had to.
        self.ops.part_working_copies(&locations).await?;
        let changed = change()?;
        self.registry.built_from_something_else();
        for location in locations {
            self.registry.rebuild_location(location.0);
            self.listings.forget_location(location.0);
        }
        for vault in vaults {
            // An unlocked vault reads and writes where it was unlocked.
            let _ = self.lock_vault_call(vault.0, LockReason::User);
            self.registry.drop_vault(vault.0);
        }
        self.sides_changed(still);
        Ok(changed)
    }

    /// The end of every such change: a plan that waited was made for the
    /// folders as they were.
    pub(crate) fn sides_changed(&self, still: Still) {
        for sync_id in still.syncs.keys() {
            crate::sync_runs::forget_approval(self, *sync_id);
        }
        // After the plans are gone: see `Core::approve_run`.
        self.syncs.gates.changes.fetch_add(1, Ordering::AcqRel);
        let any = !still.syncs.is_empty();
        drop(still);
        if any {
            self.syncs_changed();
        }
    }
}

/// Whether a connection saved as `before` may reach other files when it is
/// saved as `after`. Everything a server is found by or tells people apart
/// by counts. What cannot change which files are seen does not: the name,
/// the password or key, an accepted key or certificate, what carries a terminal, and the way a
/// bucket's address is written. In doubt the answer is yes: it costs one
/// question, and the other mistake costs files.
pub(crate) fn leads_elsewhere(before: &ferry_db::Connection, after: &ConnectionDraft) -> bool {
    if before.account_id.map(|id| id.0) != after.account_id {
        return true;
    }
    match backends::settings_of(before) {
        Ok(settings) => place(&settings) != place(&after.settings),
        Err(_) => true,
    }
}

/// What decides which files a connection reaches, each part written in one
/// way only. A setting added to a kind has to be placed here or ignored by
/// name.
pub(crate) fn place(settings: &ConnectionSettings) -> Vec<String> {
    use crate::connections::{DriveSettings, S3Settings, SmbSettings, WebDavSettings};
    use crate::ssh::SshSettings;
    let host = |host: &str| host.trim().trim_end_matches('.').to_lowercase();
    let maybe = |text: &Option<String>| text.as_deref().unwrap_or_default().trim().to_owned();
    match settings {
        ConnectionSettings::Smb { smb } => {
            let SmbSettings {
                host: home,
                away_host,
                port,
                share,
                user,
                domain,
                sign_in,
            } = smb;
            vec![
                host(home),
                host(&maybe(away_host)),
                port.to_string(),
                share.trim().to_lowercase(),
                maybe(user),
                maybe(domain),
                format!("{sign_in:?}"),
            ]
        }
        ConnectionSettings::S3 { s3 } => {
            let S3Settings {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                virtual_host_style: _,
            } = s3;
            let region = maybe(region);
            vec![
                address(&maybe(endpoint)),
                if region.is_empty() {
                    "us-east-1".to_owned()
                } else {
                    region
                },
                bucket.trim().to_owned(),
                maybe(prefix).trim_matches('/').to_owned(),
                access_key_id.trim().to_owned(),
            ]
        }
        ConnectionSettings::WebDav { webdav } => {
            let WebDavSettings {
                url,
                user,
                pinned_certificate: _,
            } = webdav;
            vec![address(url), maybe(user)]
        }
        ConnectionSettings::GoogleDrive { drive } => {
            let DriveSettings { root_folder_id } = drive;
            vec![maybe(root_folder_id)]
        }
        ConnectionSettings::Ssh { ssh } => {
            let SshSettings {
                host: home,
                away_host,
                port,
                user,
                sign_in: _,
                public_key: _,
                host_key: _,
                folder,
                terminal: _,
                // Ferry's own, and changed by `accept_ssh_files` alone.
                files: _,
            } = ssh;
            vec![
                host(home),
                host(&maybe(away_host)),
                port.to_string(),
                user.trim().to_owned(),
                maybe(folder),
            ]
        }
    }
}

/// A web address with its scheme and host in lower case and no `/` at the
/// end. The path and a user name in it are kept as written.
fn address(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (user, host) = server.split_at(server.rfind('@').map_or(0, |at| at + 1));
    format!(
        "{}://{user}{}{path}",
        scheme.to_lowercase(),
        host.to_lowercase()
    )
}

#[cfg(test)]
mod tests;

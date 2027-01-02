//! What the copies that are made by themselves need: the passphrase, a
//! fingerprint that says whether anything changed, and how the last copy
//! went. Making them, and keeping the last few, is the app's: it knows when
//! the system lets it, and where the folder is.

use ferry_db::keys;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::{BackupStatus, empty_passphrase};
use crate::convert::now_ms;
use crate::core::Shared;
use crate::error::FerryError;

/// The secret-store name of the passphrase.
const PASSPHRASE: &str = "backup.passphrase";
/// Where the last copy is noted, in the database's own values.
const LAST: &str = "backup.last";
/// At most one copy a day by itself.
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// What is kept for backups while the core runs.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// Held while a backup is brought back, and while what an earlier
    /// attempt left is cleared away.
    pub(super) restoring: tokio::sync::Mutex<()>,
}

/// How the last copy went.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Last {
    fingerprint: Option<String>,
    made_ms: Option<i64>,
    failed_ms: Option<i64>,
    failed_code: Option<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Shared {
    pub(super) async fn kept_passphrase(&self) -> Result<Option<Zeroizing<String>>, FerryError> {
        let kept = self.services.secrets.get(PASSPHRASE.to_owned()).await?;
        Ok(kept.map(Zeroizing::new))
    }

    pub(super) async fn keep_backup_passphrase(
        &self,
        passphrase: Option<String>,
    ) -> Result<(), FerryError> {
        self.ensure_running()?;
        let (secrets, name) = (&self.services.secrets, PASSPHRASE.to_owned());
        match passphrase {
            None => secrets.delete(name).await,
            Some(passphrase) if passphrase.is_empty() => Err(empty_passphrase()),
            Some(passphrase) => secrets.set(name, passphrase).await,
        }
    }

    /// Tells this installation from another in files that leave the device.
    /// Not the installation's own ID, which stays here.
    pub(super) fn backup_mark(&self) -> Result<String, FerryError> {
        let id = self.db.device_id()?;
        let hash = Sha256::digest(format!("ferry backup {id}").as_bytes());
        Ok(hex(&hash[..8]))
    }

    pub(super) fn backup_fingerprint(&self) -> Result<String, FerryError> {
        let (mut setup, _) = self.definitions()?;
        // Neither is something the person set up.
        setup.made_at_ms = 0;
        setup.made_by.version = String::new();
        let text = serde_json::to_vec(&setup)
            .map_err(|error| FerryError::internal("backup.fingerprint", error))?;
        let mut hash = Sha256::new();
        hash.update(&text);
        // A password that was replaced changes nothing above. It does
        // change when its row was written.
        for (kind, id, at) in self.changed_rows()? {
            hash.update(format!("\n{kind} {id} {at}").as_bytes());
        }
        Ok(hex(&hash.finalize()))
    }

    /// The rows a secret belongs to, and when each was last changed.
    fn changed_rows(&self) -> Result<Vec<(&'static str, i64, i64)>, FerryError> {
        let mut rows = Vec::new();
        for row in self.db.connections()? {
            rows.push(("connection", row.id.0, row.updated_at));
        }
        for row in self.db.vaults()? {
            rows.push(("vault", row.id.0, row.updated_at));
        }
        for row in self.db.accounts()? {
            rows.push(("account", row.id.0, row.updated_at));
        }
        rows.sort_unstable();
        Ok(rows)
    }

    fn last_copy(&self) -> Result<Last, FerryError> {
        let text = self.db.meta(LAST)?.unwrap_or_default();
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    fn set_last_copy(&self, last: &Last) -> Result<(), FerryError> {
        let text = serde_json::to_string(last)
            .map_err(|error| FerryError::internal("backup.last", error))?;
        Ok(self.db.set_meta(LAST, &text)?)
    }

    pub(super) fn backup_status(&self) -> Result<BackupStatus, FerryError> {
        self.ensure_running()?;
        let fingerprint = self.backup_fingerprint()?;
        let last = self.last_copy()?;
        let changed = last.fingerprint.as_deref() != Some(fingerprint.as_str());
        let now = now_ms();
        // A clock that was set back must not put it off for years.
        let rested = last
            .made_ms
            .is_none_or(|made| now.saturating_sub(made) >= DAY_MS || made > now);
        Ok(BackupStatus {
            fingerprint,
            changed,
            due: changed && rested,
            last_ms: last.made_ms,
            failed_ms: last.failed_ms,
            failed_code: last.failed_code,
        })
    }

    pub(super) fn note_backup_made(&self, fingerprint: String) -> Result<(), FerryError> {
        self.ensure_running()?;
        self.set_last_copy(&Last {
            fingerprint: Some(fingerprint),
            made_ms: Some(now_ms()),
            failed_ms: None,
            failed_code: None,
        })
    }

    pub(super) fn note_backup_failed(&self, code: String) -> Result<(), FerryError> {
        self.ensure_running()?;
        self.set_last_copy(&Last {
            failed_ms: Some(now_ms()),
            failed_code: Some(code),
            ..self.last_copy()?
        })
    }

    pub(super) fn backup_file_name(&self, encrypted: bool) -> Result<String, FerryError> {
        self.ensure_running()?;
        let offset = self
            .syncs
            .utc_offset
            .load(std::sync::atomic::Ordering::Relaxed);
        let at = ferry_engine::names::civil(now_ms(), offset);
        let device = self.db.setting(&keys::DEVICE_NAME)?;
        Ok(ferry_backup::file_name(
            device.as_deref(),
            &self.backup_mark()?,
            ferry_backup::Stamp {
                year: at.year,
                month: at.month,
                day: at.day,
                hour: at.hour,
                minute: at.minute,
                second: at.second,
            },
            encrypted,
        ))
    }
}

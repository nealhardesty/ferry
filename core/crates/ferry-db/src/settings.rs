//! Settings and identity: `setting`, `meta`.
//!
//! Every setting lives here and travels in a configuration export
//! (SPEC §18). A setting is a key and a JSON value. Each key is declared
//! once, in [`keys`], with its type and its default; the table holds only
//! what the user changed, so a default that improves in a later version
//! reaches everyone who never touched it.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{LocationId, UnixMillis};

/// A setting: its key, the type of its value, and its default.
///
/// The declared ones are in [`keys`]. A layer above can declare its own
/// with [`Setting::new`]; a key is public surface once it is in an export
/// (SPEC §24.3), so it is never renamed.
pub struct Setting<T> {
    key: &'static str,
    default: fn() -> T,
    _value: PhantomData<fn() -> T>,
}

impl<T> Setting<T> {
    /// Declares a setting.
    #[must_use]
    pub const fn new(key: &'static str, default: fn() -> T) -> Self {
        Self {
            key,
            default,
            _value: PhantomData,
        }
    }

    /// The key it is stored under.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        self.key
    }

    /// Its value when the user has not chosen one.
    #[must_use]
    pub fn default_value(&self) -> T {
        (self.default)()
    }
}

impl<T> std::fmt::Debug for Setting<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Setting").field(&self.key).finish()
    }
}

/// The settings of SPEC §18, with the defaults given there.
///
/// Where SPEC §18 gives one row for two values ("4 on Wi-Fi, 2 on mobile
/// data"), there are two keys. Settings whose default is "the system's"
/// are optional and default to `None`. Enumerated values are lower-case
/// text; the layer above owns their meaning.
pub mod keys {
    use super::Setting;

    macro_rules! setting {
        ($(#[$meta:meta])* $name:ident: $ty:ty = $key:literal, $default:expr) => {
            $(#[$meta])*
            pub const $name: Setting<$ty> = Setting::new($key, || $default);
        };
    }

    setting!(
        /// General: the device name used in conflict copies and commit
        /// messages. `None` until asked at first launch.
        DEVICE_NAME: Option<String> = "general.device_name", None
    );

    setting!(
        /// Appearance: `system`, `light` or `dark`.
        THEME: String = "appearance.theme", "system".into()
    );
    setting!(
        /// Appearance: the accent colour. `None`: the system's.
        ACCENT_COLOUR: Option<String> = "appearance.accent_colour", None
    );
    setting!(
        /// Appearance: the default view, `list`, `icons` or `tree`.
        DEFAULT_VIEW: String = "appearance.default_view", "list".into()
    );
    setting!(
        /// Appearance: `small`, `medium` or `large`.
        ICON_SIZE: String = "appearance.icon_size", "medium".into()
    );
    setting!(
        /// Appearance: folders sort before files.
        FOLDERS_FIRST: bool = "appearance.folders_first", true
    );
    setting!(
        /// Appearance: hidden files are shown.
        SHOW_HIDDEN: bool = "appearance.show_hidden", true
    );
    setting!(
        /// Appearance: embellishments (SPEC §22.6).
        EMBELLISHMENTS: bool = "appearance.embellishments", true
    );

    setting!(
        /// Sync defaults: the mode of a new sync.
        SYNC_MODE: String = "sync.mode", "two_way".into()
    );
    setting!(
        /// Sync defaults: the triggers of a new sync.
        SYNC_TRIGGERS: serde_json::Value = "sync.triggers", serde_json::json!(["manual", "on_open"])
    );
    setting!(
        /// Sync defaults: the conditions every sync uses unless it has its
        /// own (SPEC §5.4).
        SYNC_CONDITIONS: serde_json::Value = "sync.conditions", serde_json::json!({ "wifi_only": true })
    );
    setting!(
        /// Sync defaults: the conflict rule.
        SYNC_CONFLICT_RULE: String = "sync.conflict_rule", "keep_both".into()
    );
    setting!(
        /// Sync defaults: days trash is kept.
        SYNC_TRASH_DAYS: u32 = "sync.trash_days", 30
    );
    setting!(
        /// Sync defaults: the mass-change guard, in percent.
        SYNC_GUARD_PERCENT: u8 = "sync.guard_percent", 25
    );
    setting!(
        /// Sync defaults: the size limit on mobile data, in bytes. `None`: off.
        SYNC_MOBILE_MAX_SIZE: Option<u64> = "sync.mobile_max_size", None
    );
    setting!(
        /// Sync defaults: leave synced copies out of the device backup.
        SYNC_EXCLUDE_FROM_BACKUP: bool = "sync.exclude_from_backup", true
    );
    setting!(
        /// Sync defaults: tell me when a scheduled sync is overdue.
        SYNC_NOTIFY_OVERDUE: bool = "sync.notify_overdue", true
    );
    setting!(
        /// Notifications: a run needs approval (SPEC §21.4).
        NOTIFY_APPROVAL: bool = "notify.needs_approval", true
    );
    setting!(
        /// Notifications: a conflict was raised.
        NOTIFY_CONFLICT: bool = "notify.conflict", true
    );
    setting!(
        /// Notifications: a run failed, or a connection needs sign-in.
        NOTIFY_FAILED: bool = "notify.run_failed", true
    );
    setting!(
        /// Notifications: a sync is waiting for a locked vault, at most
        /// once a day.
        NOTIFY_LOCKED_VAULT: bool = "notify.locked_vault", true
    );
    setting!(
        /// Notifications: a run finished normally.
        NOTIFY_FINISHED: bool = "notify.run_finished", false
    );

    setting!(
        /// Transfers: how many at once on Wi-Fi.
        TRANSFERS_WIFI: u32 = "transfers.at_once_wifi", 4
    );
    setting!(
        /// Transfers: how many at once on mobile data.
        TRANSFERS_MOBILE: u32 = "transfers.at_once_mobile", 2
    );
    setting!(
        /// Transfers: ask before a transfer larger than this many bytes on
        /// mobile data. `None`: never ask.
        TRANSFERS_ASK_ABOVE: Option<u64> = "transfers.ask_above_on_mobile", Some(100 * 1024 * 1024)
    );

    setting!(
        /// Security: the app lock is on.
        APP_LOCK: bool = "security.app_lock", false
    );
    setting!(
        /// Security: lock after this many seconds away. 0: immediately.
        APP_LOCK_AFTER_SECS: u32 = "security.app_lock_after_secs", 0
    );
    setting!(
        /// Security: the app lock's fallback, `passcode` or `pin`. The PIN
        /// itself is never here (SPEC §14.3).
        APP_LOCK_FALLBACK: String = "security.app_lock_fallback", "passcode".into()
    );
    setting!(
        /// Security: lock vaults after this many seconds without use.
        VAULT_LOCK_AFTER_SECS: u32 = "security.vault_lock_after_secs", 600
    );

    setting!(
        /// Recents: keep them at all.
        RECENTS_ENABLED: bool = "recents.enabled", true
    );
    setting!(
        /// Recents: how many files.
        RECENTS_FILES: u32 = "recents.files", 20
    );
    setting!(
        /// Recents: how many folders.
        RECENTS_FOLDERS: u32 = "recents.folders", 10
    );
    setting!(
        /// Recents: locations left out, by ID. Vaults are always left out.
        RECENTS_EXCLUDED_LOCATIONS: Vec<crate::LocationId> = "recents.excluded_locations", Vec::new()
    );

    setting!(
        /// Reading: how the pages of a document that was never read stand:
        /// the layout last chosen for any (SPEC §22.10).
        READING_LAYOUT: String = "reading.layout", "continuous".into()
    );
    setting!(
        /// Reading: dark pages, as the Android app still has them. The
        /// paper takes their place.
        READING_DARK_PAGES: bool = "reading.dark_pages", false
    );
    setting!(
        /// Reading: the paper, for every document: `white` (as printed),
        /// `sepia`, `gray`, `black`, or `auto` (white, and black where the
        /// system is dark).
        READING_PAPER: String = "reading.paper", "white".into()
    );
    setting!(
        /// Reading: a tap at the left or right edge turns the page.
        READING_TAP_EDGES: bool = "reading.tap_edges", true
    );
    setting!(
        /// Reading: the size of the words when a document is shown as text,
        /// in percent of the system's text size.
        READING_TEXT_SIZE: u32 = "reading.text_size", 100
    );
    setting!(
        /// Reading: how fast a document scrolls by itself, in thousandths of
        /// the pane's height a second.
        READING_SCROLL_SPEED: u32 = "reading.scroll_speed", 30
    );
    setting!(
        /// Reading: how fast it is read aloud, in percent of the voice's own
        /// speed.
        READING_SPEECH_RATE: u32 = "reading.speech_rate", 100
    );
    setting!(
        /// Reading: Continue Reading at the top of Recents. Off with Recents
        /// too.
        READING_CONTINUE: bool = "reading.continue", true
    );

    setting!(
        /// Thumbnails: remote thumbnails, `wifi`, `always` or `never`.
        THUMBS_REMOTE: String = "thumbnails.remote", "wifi".into()
    );
    setting!(
        /// Thumbnails: the cache's size limit, in bytes.
        THUMBS_CACHE_BYTES: u64 = "thumbnails.cache_bytes", 500 * 1024 * 1024
    );

    setting!(
        /// Sharing: the server's port.
        SHARING_PORT: u16 = "sharing.port", 8443
    );
    setting!(
        /// Sharing: serve HTTPS.
        SHARING_HTTPS: bool = "sharing.https", true
    );
    setting!(
        /// Sharing: serve plain HTTP.
        SHARING_HTTP: bool = "sharing.http", false
    );
    setting!(
        /// Sharing: the networks listened on.
        SHARING_NETWORKS: Vec<String> = "sharing.networks", vec!["local".into(), "tailscale".into()]
    );
    setting!(
        /// Sharing: stop when idle for this many minutes.
        SHARING_IDLE_MINUTES: u32 = "sharing.idle_minutes", 60
    );
    setting!(
        /// Sharing: the upload size limit, in bytes.
        SHARING_UPLOAD_MAX: u64 = "sharing.upload_max_bytes", 2 * 1024 * 1024 * 1024
    );

    setting!(
        /// Git: the author name. `None`: from the GitHub account.
        GIT_AUTHOR_NAME: Option<String> = "git.author_name", None
    );
    setting!(
        /// Git: the author email. `None`: from the GitHub account.
        GIT_AUTHOR_EMAIL: Option<String> = "git.author_email", None
    );
    setting!(
        /// Git: the commit message template.
        GIT_COMMIT_MESSAGE: String = "git.commit_message", "Update from {device}: {count} files".into()
    );

    setting!(
        /// Accounts: the Google client ID the user supplies (D-10). A
        /// public value, not a secret, and still never in the repository.
        GOOGLE_CLIENT_ID: Option<String> = "accounts.google_client_id", None
    );

    setting!(
        /// Automation: let other apps start syncs (Android).
        AUTOMATION_ALLOW_APPS: bool = "automation.allow_other_apps", false
    );
    setting!(
        /// Updates: check GitHub for a new version (Android).
        UPDATES_CHECK: bool = "updates.check_github", false
    );
    setting!(
        /// Diagnostics: log detail, `normal` or `detailed`.
        LOG_DETAIL: String = "diagnostics.log_detail", "normal".into()
    );
}

fn stored(c: &Sqlite, key: &str) -> Result<Option<String>> {
    Ok(
        c.prepare_cached("SELECT value FROM setting WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?,
    )
}

/// A setting's value on the caller's connection.
pub(crate) fn get<T: DeserializeOwned>(c: &Sqlite, setting: &Setting<T>) -> Result<T> {
    Ok(stored(c, setting.key)?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| setting.default_value()))
}

pub(crate) fn put(c: &Sqlite, key: &str, value: &serde_json::Value, now: UnixMillis) -> Result<()> {
    c.prepare_cached(
        "INSERT INTO setting (key, value, updated_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )?
    .execute(params![key, serde_json::to_string(value)?, now])?;
    if key == keys::RECENTS_ENABLED.key || key == keys::RECENTS_EXCLUDED_LOCATIONS.key {
        crate::reading::unlist_left_out(c)?;
    }
    Ok(())
}

/// What [`Db::set_meta`] writes, inside a transaction.
pub(crate) fn put_meta(c: &Sqlite, key: &str, value: &str) -> Result<()> {
    c.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Settings.
impl Db {
    /// A setting's value: what the user chose, or its default.
    ///
    /// A stored value that no longer fits the setting's type (written by
    /// another version) reads as the default; it is never an error to read
    /// a setting.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn setting<T: DeserializeOwned>(&self, setting: &Setting<T>) -> Result<T> {
        self.read(|c| get(c, setting))
    }

    /// Sets a setting.
    ///
    /// # Errors
    ///
    /// If the value cannot be made into JSON or the database cannot be
    /// written.
    pub fn set_setting<T: Serialize>(
        &self,
        setting: &Setting<T>,
        value: &T,
        now: UnixMillis,
    ) -> Result<()> {
        let json = serde_json::to_value(value)?;
        self.write(|tx| put(tx, setting.key, &json, now))
    }

    /// Returns a setting to its default.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn reset_setting<T>(&self, setting: &Setting<T>) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM setting WHERE key = ?1", [setting.key])?;
            Ok(())
        })
    }

    /// True when the user has chosen a value for the setting.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn setting_is_set<T>(&self, setting: &Setting<T>) -> Result<bool> {
        self.read(|c| Ok(stored(c, setting.key)?.is_some()))
    }

    /// A setting by key, as stored, for keys this crate does not declare.
    /// `None` when nothing is stored.
    ///
    /// # Errors
    ///
    /// [`Error::Unreadable`] if the stored text is not JSON.
    pub fn setting_json(&self, key: &str) -> Result<Option<serde_json::Value>> {
        self.read(|c| {
            stored(c, key)?
                .map(|text| {
                    serde_json::from_str(&text).map_err(|e| Error::Unreadable {
                        column: format!("setting {key}"),
                        detail: e.to_string(),
                    })
                })
                .transpose()
        })
    }

    /// Sets a setting by key.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn set_setting_json(
        &self,
        key: &str,
        value: &serde_json::Value,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| put(tx, key, value, now))
    }

    /// Every setting the user changed, by key: the settings part of a
    /// configuration export (SPEC §13). Defaults are not included, so an
    /// import does not freeze them.
    ///
    /// # Errors
    ///
    /// [`Error::Unreadable`] if a stored value is not JSON.
    pub fn changed_settings(&self) -> Result<BTreeMap<String, serde_json::Value>> {
        self.read(|c| {
            let mut out = BTreeMap::new();
            let mut stmt = c.prepare_cached("SELECT key, value FROM setting ORDER BY key")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                let text: String = row.get(1)?;
                let value = serde_json::from_str(&text).map_err(|e| Error::Unreadable {
                    column: format!("setting {key}"),
                    detail: e.to_string(),
                })?;
                out.insert(key, value);
            }
            Ok(out)
        })
    }

    /// Sets many settings in one transaction: the settings part of a
    /// configuration import. Keys not named keep their values.
    ///
    /// # Errors
    ///
    /// If the database cannot be written. Nothing is changed then.
    pub fn import_settings(
        &self,
        values: &BTreeMap<String, serde_json::Value>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            for (key, value) in values {
                put(tx, key, value, now)?;
            }
            Ok(())
        })
    }
}

/// Identity.
impl Db {
    /// This installation's ID: 32 hexadecimal digits, made at random when
    /// the database was created. It tells one phone's records from
    /// another's and is not shown to anyone.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if the row is missing, which only damage can
    /// cause.
    pub fn device_id(&self) -> Result<String> {
        self.meta("device_id")?
            .ok_or_else(|| Error::not_found("meta", "device_id"))
    }

    /// When the database was created.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn created_at(&self) -> Result<Option<UnixMillis>> {
        Ok(self.meta("created_at")?.and_then(|v| v.parse().ok()))
    }

    /// A value from the `meta` table: facts about the database itself.
    /// Settings do not go here.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.read(|c| {
            Ok(c.prepare_cached("SELECT value FROM meta WHERE key = ?1")?
                .query_row([key], |r| r.get(0))
                .optional()?)
        })
    }

    /// Sets a value in the `meta` table.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.write(|tx| put_meta(tx, key, value))
    }
}

/// Hidden files being written, kept in `meta` under the location and the
/// path, so that one an interruption leaves is found by the next run
/// (SPEC §6.13).
impl Db {
    /// Writes down a hidden file that is about to be written.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn note_hidden_file(&self, location: LocationId, path: &str) -> Result<()> {
        self.set_meta(&hidden_key(location, path), path)
    }

    /// Strikes a hidden file off: it has its real name now, or is gone.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_hidden_file(&self, location: LocationId, path: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM meta WHERE key = ?1",
                [hidden_key(location, path)],
            )?;
            Ok(())
        })
    }

    /// The hidden files written down for a location.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn hidden_files(&self, location: LocationId) -> Result<Vec<String>> {
        let from = hidden_key(location, "");
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT value FROM meta WHERE key >= ?1 AND substr(key, 1, length(?1)) = ?1 ORDER BY key",
            )?
            .query_map([from], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
        })
    }
}

fn hidden_key(location: LocationId, path: &str) -> String {
    format!("hidden_file:{}:{path}", location.0)
}

/// The locations Recents leaves out, read on the caller's connection.
pub(crate) fn recents_excluded(c: &Sqlite) -> Result<Vec<LocationId>> {
    get(c, &keys::RECENTS_EXCLUDED_LOCATIONS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_reads_its_default_until_it_is_set() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(db.setting(&keys::SYNC_TRASH_DAYS).unwrap(), 30);
        assert_eq!(db.setting(&keys::SYNC_GUARD_PERCENT).unwrap(), 25);
        assert_eq!(db.setting(&keys::SHARING_PORT).unwrap(), 8443);
        assert_eq!(db.setting(&keys::DEVICE_NAME).unwrap(), None);
        assert_eq!(db.setting(&keys::RECENTS_FILES).unwrap(), 20);
        assert_eq!(db.setting(&keys::RECENTS_FOLDERS).unwrap(), 10);
        assert_eq!(
            db.setting(&keys::TRANSFERS_ASK_ABOVE).unwrap(),
            Some(104_857_600)
        );
        assert_eq!(
            db.setting(&keys::SYNC_CONDITIONS).unwrap(),
            serde_json::json!({ "wifi_only": true })
        );
        assert!(!db.setting_is_set(&keys::SYNC_TRASH_DAYS).unwrap());
        assert!(
            db.changed_settings().unwrap().is_empty(),
            "defaults are not stored"
        );

        db.set_setting(&keys::SYNC_TRASH_DAYS, &7, 10).unwrap();
        db.set_setting(&keys::DEVICE_NAME, &Some("Ada's iPhone".into()), 10)
            .unwrap();
        db.set_setting(&keys::SHARING_NETWORKS, &vec!["local".to_owned()], 10)
            .unwrap();
        assert_eq!(db.setting(&keys::SYNC_TRASH_DAYS).unwrap(), 7);
        assert_eq!(
            db.setting(&keys::DEVICE_NAME).unwrap().as_deref(),
            Some("Ada's iPhone")
        );
        assert_eq!(db.setting(&keys::SHARING_NETWORKS).unwrap(), ["local"]);
        assert!(db.setting_is_set(&keys::SYNC_TRASH_DAYS).unwrap());

        db.set_setting(&keys::SYNC_TRASH_DAYS, &14, 20).unwrap();
        assert_eq!(db.setting(&keys::SYNC_TRASH_DAYS).unwrap(), 14);
        db.reset_setting(&keys::SYNC_TRASH_DAYS).unwrap();
        assert_eq!(db.setting(&keys::SYNC_TRASH_DAYS).unwrap(), 30);
    }

    #[test]
    fn hidden_files_are_kept_by_location_until_they_are_struck_off() {
        let db = Db::open_in_memory().unwrap();
        db.note_hidden_file(LocationId(1), "a/.b.~tmp-1").unwrap();
        db.note_hidden_file(LocationId(1), "a/.b.~tmp-1").unwrap();
        db.note_hidden_file(LocationId(1), ".c%.~tmp-2").unwrap();
        db.note_hidden_file(LocationId(12), ".d.~tmp-3").unwrap();
        assert_eq!(
            db.hidden_files(LocationId(1)).unwrap(),
            [".c%.~tmp-2", "a/.b.~tmp-1"]
        );
        db.forget_hidden_file(LocationId(1), ".c%.~tmp-2").unwrap();
        db.forget_hidden_file(LocationId(1), "never there").unwrap();
        assert_eq!(db.hidden_files(LocationId(1)).unwrap(), ["a/.b.~tmp-1"]);
        assert_eq!(db.hidden_files(LocationId(12)).unwrap(), [".d.~tmp-3"]);
        assert!(db.hidden_files(LocationId(2)).unwrap().is_empty());
        assert!(db.device_id().is_ok());
    }

    #[test]
    fn a_value_of_the_wrong_type_reads_as_the_default() {
        let db = Db::open_in_memory().unwrap();
        db.set_setting_json(
            keys::SYNC_TRASH_DAYS.key(),
            &serde_json::json!("a month"),
            1,
        )
        .unwrap();
        assert_eq!(db.setting(&keys::SYNC_TRASH_DAYS).unwrap(), 30);
        db.set_setting_json(keys::SYNC_GUARD_PERCENT.key(), &serde_json::json!(4000), 1)
            .unwrap();
        assert_eq!(
            db.setting(&keys::SYNC_GUARD_PERCENT).unwrap(),
            25,
            "out of range for the type"
        );
    }

    #[test]
    fn settings_export_and_import_whole() {
        let db = Db::open_in_memory().unwrap();
        db.set_setting(&keys::THEME, &"dark".to_owned(), 1).unwrap();
        db.set_setting_json("future.unknown", &serde_json::json!({ "a": [1, 2] }), 1)
            .unwrap();
        let exported = db.changed_settings().unwrap();
        assert_eq!(exported.len(), 2);
        assert_eq!(
            db.setting_json("future.unknown").unwrap(),
            Some(serde_json::json!({ "a": [1, 2] }))
        );
        assert_eq!(db.setting_json("absent").unwrap(), None);

        let other = Db::open_in_memory().unwrap();
        other.set_setting(&keys::SYNC_TRASH_DAYS, &3, 1).unwrap();
        other.import_settings(&exported, 2).unwrap();
        assert_eq!(other.setting(&keys::THEME).unwrap(), "dark");
        assert_eq!(
            other.setting(&keys::SYNC_TRASH_DAYS).unwrap(),
            3,
            "keys not in the import are kept"
        );
        assert_eq!(other.changed_settings().unwrap().len(), 3);
    }

    #[test]
    fn every_declared_key_is_unique_and_its_default_survives_a_round_trip() {
        fn check<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
            db: &Db,
            seen: &mut Vec<&'static str>,
            s: &Setting<T>,
        ) {
            assert!(!seen.contains(&s.key()), "{} is declared twice", s.key());
            assert!(s.key().contains('.'), "{} has no group", s.key());
            seen.push(s.key());
            let default = s.default_value();
            db.set_setting(s, &default, 1).unwrap();
            assert_eq!(db.setting(s).unwrap(), default, "{}", s.key());
        }
        let db = Db::open_in_memory().unwrap();
        let mut seen = Vec::new();
        macro_rules! all { ($($k:ident),+ $(,)?) => { $( check(&db, &mut seen, &keys::$k); )+ } }
        all!(
            DEVICE_NAME,
            THEME,
            ACCENT_COLOUR,
            DEFAULT_VIEW,
            ICON_SIZE,
            FOLDERS_FIRST,
            SHOW_HIDDEN,
            EMBELLISHMENTS,
            SYNC_MODE,
            SYNC_TRIGGERS,
            SYNC_CONDITIONS,
            SYNC_CONFLICT_RULE,
            SYNC_TRASH_DAYS,
            SYNC_GUARD_PERCENT,
            SYNC_MOBILE_MAX_SIZE,
            SYNC_EXCLUDE_FROM_BACKUP,
            SYNC_NOTIFY_OVERDUE,
            NOTIFY_APPROVAL,
            NOTIFY_CONFLICT,
            NOTIFY_FAILED,
            NOTIFY_LOCKED_VAULT,
            NOTIFY_FINISHED,
            TRANSFERS_WIFI,
            TRANSFERS_MOBILE,
            TRANSFERS_ASK_ABOVE,
            APP_LOCK,
            APP_LOCK_AFTER_SECS,
            APP_LOCK_FALLBACK,
            VAULT_LOCK_AFTER_SECS,
            RECENTS_ENABLED,
            RECENTS_FILES,
            RECENTS_FOLDERS,
            RECENTS_EXCLUDED_LOCATIONS,
            READING_LAYOUT,
            READING_DARK_PAGES,
            READING_PAPER,
            READING_TAP_EDGES,
            READING_TEXT_SIZE,
            READING_SCROLL_SPEED,
            READING_SPEECH_RATE,
            READING_CONTINUE,
            THUMBS_REMOTE,
            THUMBS_CACHE_BYTES,
            SHARING_PORT,
            SHARING_HTTPS,
            SHARING_HTTP,
            SHARING_NETWORKS,
            SHARING_IDLE_MINUTES,
            SHARING_UPLOAD_MAX,
            GIT_AUTHOR_NAME,
            GIT_AUTHOR_EMAIL,
            GIT_COMMIT_MESSAGE,
            GOOGLE_CLIENT_ID,
            AUTOMATION_ALLOW_APPS,
            UPDATES_CHECK,
            LOG_DETAIL,
        );
        assert_eq!(seen.len(), 56);
    }

    #[test]
    fn the_database_knows_who_it_is() {
        let db = Db::open_in_memory().unwrap();
        let id = db.device_id().unwrap();
        assert_eq!(id.len(), 32);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(
            Db::open_in_memory().unwrap().device_id().unwrap(),
            id,
            "random per database"
        );
        assert!(db.created_at().unwrap().unwrap() > 1_700_000_000_000);
        assert_eq!(db.meta("absent").unwrap(), None);
        db.set_meta("note", "one").unwrap();
        db.set_meta("note", "two").unwrap();
        assert_eq!(db.meta("note").unwrap().as_deref(), Some("two"));
    }
}

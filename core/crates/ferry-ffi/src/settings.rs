//! Settings: typed access to what the user chose (ARCHITECTURE §9.2,
//! "Settings"; SPEC §18).
//!
//! Every setting is declared once, in `ferry_db::keys`, with its type and
//! its default. The database stores only what the user changed. This module
//! lists the declared keys so a value of the wrong type is refused at the
//! boundary instead of being stored and then read back as the default.
//!
//! Values cross as JSON text, with typed shortcuts for the three shapes
//! most settings have: a switch, a number, a word. Keys under `app.` are
//! the app's own (which tab was open, a dismissed hint): stored and
//! exported with the rest, and not checked.

use std::sync::Arc;

use ferry_db::{Db, Setting, keys};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;
use crate::runtime;

/// The prefix of keys the app owns. They are stored unchecked.
const APP_PREFIX: &str = "app.";

/// One declared setting: enough to check, default and reset it by name.
struct Declared {
    key: &'static str,
    default: fn() -> Value,
    fits: fn(&Value) -> bool,
    reset: fn(&Db) -> ferry_db::Result<()>,
}

fn default_of<T: Serialize>(setting: &Setting<T>) -> Value {
    serde_json::to_value(setting.default_value()).unwrap_or(Value::Null)
}

fn fits<T: DeserializeOwned>(_: &Setting<T>, value: &Value) -> bool {
    serde_json::from_value::<T>(value.clone()).is_ok()
}

macro_rules! declared {
    ($($name:ident),+ $(,)?) => {
        &[$(
            Declared {
                key: keys::$name.key(),
                default: || default_of(&keys::$name),
                fits: |value| fits(&keys::$name, value),
                reset: |db| db.reset_setting(&keys::$name),
            },
        )+]
    };
}

/// Every key `ferry-db` declares (SPEC §18). A test compares this list
/// with the keys the database crate lists in its own tests' order by
/// reading each back, so one that is missing here is noticed.
const DECLARED: &[Declared] = declared![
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
];

fn declared(key: &str) -> Option<&'static Declared> {
    DECLARED.iter().find(|declared| declared.key == key)
}

/// Whether `key` can take `value`. `None`: there is no such setting.
pub(crate) fn fits_setting(key: &str, value: &Value) -> Option<bool> {
    match declared(key) {
        Some(declared) => Some((declared.fits)(value)),
        None => key.starts_with(APP_PREFIX).then_some(true),
    }
}

fn unknown(key: &str) -> FerryError {
    FerryError::new(ErrorKind::NotFound, "settings.key.unknown")
        .with_message(format!("there is no setting called {key}"))
}

/// A setting, its value and its default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SettingRecord {
    /// The key, such as `security.vault_lock_after_secs`.
    pub key: String,
    /// The value in force, as JSON text: the user's, or the default.
    pub value_json: String,
    /// The default, as JSON text.
    pub default_json: String,
    /// Whether the user changed it.
    pub changed: bool,
}

impl Shared {
    /// The value in force for `key`, as JSON.
    pub(crate) fn setting_value(&self, key: &str) -> Result<Value, FerryError> {
        let stored = self.db.setting_json(key)?;
        match declared(key) {
            // A stored value of the wrong type reads as the default, as it
            // does through `ferry-db`'s own typed call.
            Some(declared) => Ok(stored
                .filter(|value| (declared.fits)(value))
                .unwrap_or_else(declared.default)),
            None if key.starts_with(APP_PREFIX) => Ok(stored.unwrap_or(Value::Null)),
            None => Err(unknown(key)),
        }
    }

    fn set_setting_value(&self, key: &str, value: &Value) -> Result<(), FerryError> {
        self.ensure_running()?;
        match declared(key) {
            Some(declared) if !(declared.fits)(value) => {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "settings.value.type").with_message(
                        format!(
                            "{value} is not a value {key} can take; its default is {}",
                            (declared.default)()
                        ),
                    ),
                );
            }
            Some(_) => {}
            None if key.starts_with(APP_PREFIX) => {}
            None => return Err(unknown(key)),
        }
        self.db.set_setting_json(key, value, now_ms())?;
        self.follow_network();
        self.bus.emit(Event::SettingChanged {
            key: key.to_owned(),
        });
        Ok(())
    }

    fn record(&self, declared: &Declared) -> Result<SettingRecord, FerryError> {
        let stored = self
            .db
            .setting_json(declared.key)?
            .filter(|value| (declared.fits)(value));
        let default = (declared.default)();
        Ok(SettingRecord {
            key: declared.key.to_owned(),
            value_json: stored.as_ref().unwrap_or(&default).to_string(),
            default_json: default.to_string(),
            changed: stored.is_some(),
        })
    }
}

fn wrong_shape(key: &str, wanted: &str) -> FerryError {
    FerryError::new(ErrorKind::Unsupported, "settings.value.type")
        .with_message(format!("{key} is not {wanted}"))
}

#[uniffi::export]
impl Core {
    /// Every declared setting with its value and default, by key
    /// (SPEC §18). The app's own `app.` keys are not listed.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn settings(&self) -> Result<Vec<SettingRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let mut records = DECLARED
                .iter()
                .map(|declared| shared.record(declared))
                .collect::<Result<Vec<_>, _>>()?;
            records.sort_by(|a, b| a.key.cmp(&b.key));
            Ok(records)
        })
        .await
    }

    /// One setting's value in force, as JSON text.
    ///
    /// # Errors
    ///
    /// `NotFound`, code `settings.key.unknown`, for a key that is neither
    /// declared nor under `app.`.
    pub async fn setting_json(&self, key: String) -> Result<String, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { Ok(shared.setting_value(&key)?.to_string()) }).await
    }

    /// Sets a setting from JSON text. Announced as
    /// [`Event::SettingChanged`].
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `settings.value.json`, for text that is not
    /// JSON; `Unsupported`, code `settings.value.type`, for a value the
    /// setting cannot take; `NotFound`, code `settings.key.unknown`.
    pub async fn set_setting_json(
        &self,
        key: String,
        value_json: String,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let value: Value = serde_json::from_str(&value_json).map_err(|error| {
                FerryError::new(ErrorKind::Unsupported, "settings.value.json").with_message(error)
            })?;
            shared.set_setting_value(&key, &value)
        })
        .await
    }

    /// A setting that is a switch.
    ///
    /// # Errors
    ///
    /// As [`setting_json`](Self::setting_json); `Unsupported`, code
    /// `settings.value.type`, when the setting is not a switch.
    pub async fn setting_bool(&self, key: String) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .setting_value(&key)?
                .as_bool()
                .ok_or_else(|| wrong_shape(&key, "a switch"))
        })
        .await
    }

    /// Sets a setting that is a switch.
    ///
    /// # Errors
    ///
    /// As [`set_setting_json`](Self::set_setting_json).
    pub async fn set_setting_bool(&self, key: String, value: bool) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.set_setting_value(&key, &Value::Bool(value)) }).await
    }

    /// A setting that is a whole number.
    ///
    /// # Errors
    ///
    /// As [`setting_json`](Self::setting_json); `Unsupported`, code
    /// `settings.value.type`, when the setting is not a number or has none.
    pub async fn setting_int(&self, key: String) -> Result<i64, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .setting_value(&key)?
                .as_i64()
                .ok_or_else(|| wrong_shape(&key, "a number"))
        })
        .await
    }

    /// Sets a setting that is a whole number.
    ///
    /// # Errors
    ///
    /// As [`set_setting_json`](Self::set_setting_json).
    pub async fn set_setting_int(&self, key: String, value: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.set_setting_value(&key, &Value::from(value)) }).await
    }

    /// A setting that is text. `None` when it is one of the optional
    /// settings and nothing is chosen (the accent colour, the device name).
    ///
    /// # Errors
    ///
    /// As [`setting_json`](Self::setting_json); `Unsupported`, code
    /// `settings.value.type`, when the setting is not text.
    pub async fn setting_text(&self, key: String) -> Result<Option<String>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            match shared.setting_value(&key)? {
                Value::Null => Ok(None),
                Value::String(text) => Ok(Some(text)),
                _ => Err(wrong_shape(&key, "text")),
            }
        })
        .await
    }

    /// Sets a setting that is text.
    ///
    /// # Errors
    ///
    /// As [`set_setting_json`](Self::set_setting_json).
    pub async fn set_setting_text(&self, key: String, value: String) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.set_setting_value(&key, &Value::String(value)) }).await
    }

    /// Puts a setting back to its default. Announced as
    /// [`Event::SettingChanged`].
    ///
    /// # Errors
    ///
    /// `NotFound`, code `settings.key.unknown`.
    pub async fn reset_setting(&self, key: String) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            match declared(&key) {
                Some(declared) => (declared.reset)(&shared.db)?,
                None if key.starts_with(APP_PREFIX) => {
                    shared.db.set_setting_json(&key, &Value::Null, now_ms())?;
                }
                None => return Err(unknown(&key)),
            }
            shared.follow_network();
            shared.bus.emit(Event::SettingChanged { key });
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::testing::started;

    #[test]
    fn every_declared_key_is_unique_and_its_default_fits_it() {
        let mut seen = std::collections::BTreeSet::new();
        for declared in DECLARED {
            assert!(seen.insert(declared.key), "{} twice", declared.key);
            let default = (declared.default)();
            assert!((declared.fits)(&default), "{}: {default}", declared.key);
        }
        // SPEC §18 has 50 rows of keys in `ferry_db::keys` today. A key
        // added there and not here shows up as a count that no longer
        // matches the source.
        let source = include_str!("../../ferry-db/src/settings.rs");
        let in_source = source
            .lines()
            .filter(|line| line.contains(": ") && line.contains(" = \"") && !line.contains("//"))
            .filter(|line| {
                line.trim_start()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_uppercase())
            })
            .count();
        assert_eq!(DECLARED.len(), in_source);
    }

    #[test]
    fn a_setting_reads_its_default_until_changed_and_again_after_reset() {
        let (core, _dir) = started();
        let recorder = Arc::new(crate::events::testing::Recorder::default());
        let key = || keys::VAULT_LOCK_AFTER_SECS.key().to_owned();
        let result = runtime::block_on(async {
            let _subscription = core.subscribe(recorder.clone())?;
            let before = core.setting_int(key()).await?;
            core.set_setting_int(key(), 60).await?;
            let changed = core.setting_int(key()).await?;
            let listed = core.settings().await?;
            core.reset_setting(key()).await?;
            let after = core.setting_int(key()).await?;
            core.stop().await;
            Ok((before, changed, listed, after))
        });
        let (before, changed, listed, after) = result.unwrap();
        assert_eq!((before, changed, after), (600, 60, 600));
        let record = listed.iter().find(|r| r.key == key()).unwrap();
        assert_eq!(record.value_json, "60");
        assert_eq!(record.default_json, "600");
        assert!(record.changed);
        assert_eq!(listed.iter().filter(|r| r.changed).count(), 1);
        let announced = recorder
            .events()
            .iter()
            .filter(|event| matches!(event, Event::SettingChanged { key: k } if *k == key()))
            .count();
        assert_eq!(announced, 2);
    }

    #[test]
    fn a_value_of_the_wrong_type_is_refused_not_stored() {
        let (core, _dir) = started();
        let key = || keys::SHOW_HIDDEN.key().to_owned();
        let result = runtime::block_on(async {
            let refused = core.set_setting_int(key(), 3).await.unwrap_err();
            let not_json = core
                .set_setting_json(key(), "yes please".into())
                .await
                .unwrap_err();
            let wrong_read = core.setting_int(key()).await.unwrap_err();
            Ok((
                refused,
                not_json,
                wrong_read,
                core.setting_bool(key()).await?,
            ))
        });
        let (refused, not_json, wrong_read, value) = result.unwrap();
        assert_eq!(refused.detail().code, "settings.value.type");
        assert_eq!(not_json.detail().code, "settings.value.json");
        assert_eq!(wrong_read.detail().code, "settings.value.type");
        assert!(value, "the default stands");
    }

    #[test]
    fn unknown_keys_are_refused_and_the_apps_own_keys_are_kept() {
        let (core, _dir) = started();
        let result = runtime::block_on(async {
            let unknown = core
                .set_setting_bool("no.such.setting".into(), true)
                .await
                .unwrap_err();
            core.set_setting_json("app.last_tab".into(), "\"syncs\"".into())
                .await?;
            let own = core.setting_text("app.last_tab".into()).await?;
            let optional = core.setting_text(keys::DEVICE_NAME.key().into()).await?;
            core.set_setting_text(keys::DEVICE_NAME.key().into(), "Neal's iPhone".into())
                .await?;
            let named = core.setting_text(keys::DEVICE_NAME.key().into()).await?;
            Ok((unknown, own, optional, named))
        });
        let (unknown, own, optional, named) = result.unwrap();
        assert_eq!(unknown.kind(), ErrorKind::NotFound);
        assert_eq!(unknown.detail().code, "settings.key.unknown");
        assert_eq!(own.as_deref(), Some("syncs"));
        assert_eq!(optional, None);
        assert_eq!(named.as_deref(), Some("Neal's iPhone"));
    }
}

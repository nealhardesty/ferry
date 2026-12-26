//! The Ferry PIN (SPEC §14.3): a PIN of Ferry's own for the app lock,
//! checked by the core so that both apps keep one rule.
//!
//! The PIN is never stored. What is kept, in the platform's secret store
//! and nowhere else, is a record: a version, the scrypt cost, a random
//! salt and the hash. The count of wrong tries is kept beside it and is
//! written *before* a PIN is checked, so ending the app in the middle of
//! a check costs a try and never gains one.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

/// The secret store's name for the record.
pub(crate) const RECORD: &str = "app.pin";
/// The secret store's name for the count of wrong tries.
pub(crate) const TRIES: &str = "app.pin.tries";

/// The fewest and the most digits a PIN has.
const DIGITS: std::ops::RangeInclusive<usize> = 6..=12;
/// scrypt's cost for a new record: N = 2^14, r = 8, p = 1.
const LOG_N: u8 = 14;
const R: u32 = 8;
const P: u32 = 1;
/// Wrong tries allowed before Ferry makes the next one wait.
const FREE_TRIES: u32 = 5;
const MINUTE_MS: i64 = 60_000;
/// The longest wait.
const LONGEST_MS: i64 = 60 * MINUTE_MS;

/// What is kept in place of the PIN.
#[derive(Serialize, Deserialize)]
struct Record {
    v: u32,
    log_n: u8,
    r: u32,
    p: u32,
    salt: String,
    hash: String,
}

/// The wrong tries so far.
#[derive(Serialize, Deserialize, Default, Clone, Copy)]
struct Tries {
    wrong: u32,
    last_ms: i64,
}

/// How long the try after `wrong` wrong ones must wait, counted from the
/// last of them: nothing for the first five, then a minute, doubling to
/// an hour.
const fn wait_after(wrong: u32) -> i64 {
    if wrong < FREE_TRIES {
        return 0;
    }
    let doublings = wrong - FREE_TRIES;
    if doublings >= 6 {
        LONGEST_MS
    } else {
        MINUTE_MS << doublings
    }
}

/// What only this process knows about the PIN.
#[derive(Debug, Default)]
pub(crate) struct PinGuard {
    /// One check at a time, so that two tries cannot share one count.
    turn: tokio::sync::Mutex<()>,
    /// When the current wait ends by a clock nobody can set.
    wait_ends: std::sync::Mutex<Option<Instant>>,
}

/// Where the PIN stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PinState {
    /// A PIN is set.
    pub is_set: bool,
    /// Wrong tries since the last right one.
    pub wrong_tries: u32,
    /// No try is taken before this time. `None` when one may be made now.
    pub wait_until_ms: Option<i64>,
}

/// The answer to a PIN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PinCheck {
    /// It was the PIN.
    pub ok: bool,
    /// The PIN was not looked at, because a wait is in force. Not a try.
    pub waiting: bool,
    /// Wrong tries since the last right one, this one included.
    pub wrong_tries: u32,
    /// No try is taken before this time.
    pub wait_until_ms: Option<i64>,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

fn invalid() -> FerryError {
    FerryError::new(ErrorKind::Unsupported, "pin.invalid").with_message("a PIN is 6 to 12 digits")
}

fn check_shape(pin: &str) -> Result<(), FerryError> {
    if DIGITS.contains(&pin.len()) && pin.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn internal(what: impl std::fmt::Display) -> FerryError {
    FerryError::new(ErrorKind::Internal, "pin.failed").with_message(what.to_string())
}

/// scrypt of a PIN. Slow on purpose: call it off the async threads.
fn derive(pin: &str, salt: &[u8], log_n: u8, r: u32, p: u32) -> Result<[u8; 32], FerryError> {
    // A record is only as trusted as the store it came from: refuse a
    // cost that would take minutes or gigabytes.
    if log_n > 20 || r > 16 || p > 4 {
        return Err(internal("the record's cost is out of range"));
    }
    let params = scrypt::Params::new(log_n, r, p).map_err(internal)?;
    let mut out = [0u8; 32];
    scrypt::scrypt(pin.as_bytes(), salt, &params, &mut out).map_err(internal)?;
    Ok(out)
}

impl Shared {
    fn set_wait_end(&self, end: Option<Instant>) {
        *self
            .pin
            .wait_ends
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = end;
    }

    async fn pin_record(&self) -> Result<Option<Record>, FerryError> {
        let Some(text) = self.services.secrets.get(RECORD.to_owned()).await? else {
            return Ok(None);
        };
        // A record that cannot be read is no record: there is nothing to
        // check a PIN against, and the app falls back as SPEC §14.3 says.
        Ok(serde_json::from_str::<Record>(&text)
            .ok()
            .filter(|record| record.v == 1))
    }

    async fn pin_tries(&self) -> Result<Tries, FerryError> {
        Ok(self
            .services
            .secrets
            .get(TRIES.to_owned())
            .await?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    async fn keep_tries(&self, tries: Tries) -> Result<(), FerryError> {
        let text = serde_json::to_string(&tries).map_err(internal)?;
        self.services.secrets.set(TRIES.to_owned(), text).await
    }

    /// When the wait in force ends, if one is: by the stored count and
    /// the wall clock, and by this process's own clock, whichever is
    /// later. Restarts the wait when the wall clock was set back.
    async fn pin_wait(&self, tries: &mut Tries, now: i64) -> Result<Option<i64>, FerryError> {
        if tries.wrong > 0 && now < tries.last_ms {
            // The clock went backwards: the wait starts again from now.
            tries.last_ms = now;
            self.keep_tries(*tries).await?;
        }
        let mut until = tries.last_ms + wait_after(tries.wrong);
        let guard = *self
            .pin
            .wait_ends
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(left) = guard.and_then(|end| end.checked_duration_since(Instant::now())) {
            let left = i64::try_from(left.as_millis()).unwrap_or(LONGEST_MS);
            until = until.max(now + left);
        }
        Ok((until > now).then_some(until))
    }

    pub(crate) async fn pin_state(&self) -> Result<PinState, FerryError> {
        let is_set = self.pin_record().await?.is_some();
        let mut tries = self.pin_tries().await?;
        let wait_until_ms = if is_set {
            self.pin_wait(&mut tries, now_ms()).await?
        } else {
            None
        };
        Ok(PinState {
            is_set,
            wrong_tries: if is_set { tries.wrong } else { 0 },
            wait_until_ms,
        })
    }

    /// Checks a PIN against the record, counting the try first.
    async fn try_pin(&self, pin: &str) -> Result<PinCheck, FerryError> {
        check_shape(pin)?;
        let Some(record) = self.pin_record().await? else {
            return Err(
                FerryError::new(ErrorKind::NotFound, "pin.not_set").with_message("no PIN is set")
            );
        };
        let now = now_ms();
        let mut tries = self.pin_tries().await?;
        if let Some(until) = self.pin_wait(&mut tries, now).await? {
            return Ok(PinCheck {
                ok: false,
                waiting: true,
                wrong_tries: tries.wrong,
                wait_until_ms: Some(until),
            });
        }
        // The try is counted before the PIN is looked at.
        tries.wrong = tries.wrong.saturating_add(1);
        tries.last_ms = now;
        self.keep_tries(tries).await?;

        let salt = unhex(&record.salt).ok_or_else(|| internal("the record's salt is damaged"))?;
        let want = unhex(&record.hash).ok_or_else(|| internal("the record's hash is damaged"))?;
        let pin = Zeroizing::new(pin.to_owned());
        let (log_n, r, p) = (record.log_n, record.r, record.p);
        let got = tokio::task::spawn_blocking(move || derive(&pin, &salt, log_n, r, p))
            .await
            .map_err(internal)??;
        let ok: bool = got.as_slice().ct_eq(want.as_slice()).into();
        let wait = if ok { 0 } else { wait_after(tries.wrong) };
        self.set_wait_end(
            (wait > 0)
                .then(|| Instant::now() + Duration::from_millis(u64::try_from(wait).unwrap_or(0))),
        );
        if ok {
            self.services.secrets.delete(TRIES.to_owned()).await?;
            return Ok(PinCheck {
                ok: true,
                waiting: false,
                wrong_tries: 0,
                wait_until_ms: None,
            });
        }
        if wait > 0 {
            crate::log::warn(
                self,
                "lock",
                &format!("{} wrong PIN tries; the next waits", tries.wrong),
            );
        }
        Ok(PinCheck {
            ok: false,
            waiting: false,
            wrong_tries: tries.wrong,
            wait_until_ms: (wait > 0).then_some(now + wait),
        })
    }

    async fn keep_pin(&self, pin: &str, log_n: u8) -> Result<(), FerryError> {
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(internal)?;
        let owned = Zeroizing::new(pin.to_owned());
        let hash = tokio::task::spawn_blocking(move || derive(&owned, &salt, log_n, R, P))
            .await
            .map_err(internal)??;
        let record = Record {
            v: 1,
            log_n,
            r: R,
            p: P,
            salt: hex(&salt),
            hash: hex(&hash),
        };
        let text = serde_json::to_string(&record).map_err(internal)?;
        self.services.secrets.set(RECORD.to_owned(), text).await?;
        self.services.secrets.delete(TRIES.to_owned()).await
    }

    /// Sets or changes the PIN, at a given scrypt cost.
    pub(crate) async fn set_pin_at(
        &self,
        current: Option<String>,
        new_pin: &str,
        log_n: u8,
    ) -> Result<PinCheck, FerryError> {
        self.ensure_running()?;
        check_shape(new_pin)?;
        let _turn = self.pin.turn.lock().await;
        if self.pin_record().await?.is_some() {
            // Only the PIN changes the PIN.
            let Some(current) = current else {
                return Err(FerryError::new(ErrorKind::Auth, "pin.needed")
                    .with_message("the current PIN is needed to change it"));
            };
            let check = self.try_pin(&current).await?;
            if !check.ok {
                return Ok(check);
            }
        }
        self.keep_pin(new_pin, log_n).await?;
        crate::log::info(self, "lock", "a PIN was set");
        Ok(PinCheck {
            ok: true,
            waiting: false,
            wrong_tries: 0,
            wait_until_ms: None,
        })
    }
}

#[uniffi::export]
impl Core {
    /// Whether a PIN is set, how many wrong tries have been made, and
    /// whether the next must wait. Asks the secret store, so it is right
    /// after a restart too.
    ///
    /// # Errors
    ///
    /// The secret store's own.
    pub async fn pin_state(&self) -> Result<PinState, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.pin_state().await }).await
    }

    /// Sets the PIN, or changes it. `current` is needed when one is set,
    /// and is a try like any other: a wrong one is answered with `ok`
    /// false and nothing changes. A new PIN forgives the count.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `pin.invalid`, when a PIN is not 6 to 12
    /// digits; `Auth`, code `pin.needed`, when one is set and `current`
    /// is `None`.
    pub async fn set_pin(
        &self,
        current: Option<String>,
        new_pin: String,
    ) -> Result<PinCheck, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.set_pin_at(current, &new_pin, LOG_N).await }).await
    }

    /// Checks a PIN. A wrong PIN is an answer, not an error. After five
    /// wrong tries the next waits a minute, and each further wrong try
    /// doubles the wait, up to an hour; a try made during a wait is not
    /// looked at and does not count (`waiting`). A right PIN forgives the
    /// count.
    ///
    /// # Errors
    ///
    /// `NotFound`, code `pin.not_set`; `Unsupported`, code `pin.invalid`,
    /// for something that is not 6 to 12 digits, which is not a try.
    pub async fn check_pin(&self, pin: String) -> Result<PinCheck, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let _turn = shared.pin.turn.lock().await;
            shared.try_pin(&pin).await
        })
        .await
    }

    /// Removes the PIN, given the PIN: for switching the lock off, or
    /// going back to the device passcode. A wrong one is answered with
    /// `ok` false and nothing is removed.
    ///
    /// # Errors
    ///
    /// As [`Core::check_pin`].
    pub async fn remove_pin(&self, current: String) -> Result<PinCheck, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let _turn = shared.pin.turn.lock().await;
            let check = shared.try_pin(&current).await?;
            if check.ok {
                shared.services.secrets.delete(RECORD.to_owned()).await?;
                shared.services.secrets.delete(TRIES.to_owned()).await?;
                crate::log::info(&shared, "lock", "the PIN was removed");
            }
            Ok(check)
        })
        .await
    }

    /// Forgives the wrong tries without a PIN: for when the device's
    /// biometrics have recognised their user (SPEC §14.3). A wait in
    /// force ends.
    ///
    /// # Errors
    ///
    /// The secret store's own.
    pub async fn forgive_pin_tries(&self) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let _turn = shared.pin.turn.lock().await;
            shared.set_wait_end(None);
            shared.services.secrets.delete(TRIES.to_owned()).await
        })
        .await
    }

    /// Removes a PIN record without the PIN. **Only** for the one case
    /// SPEC §14.3 names: a record found at launch while the app lock is
    /// off, which is what a deleted and reinstalled Ferry leaves in the
    /// Keychain. Refused while the lock is on.
    ///
    /// # Errors
    ///
    /// `Permission`, code `pin.lock_is_on`, while the App Lock setting is
    /// on.
    pub async fn discard_pin_record(&self) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if shared.db.setting(&ferry_db::keys::APP_LOCK).unwrap_or(true) {
                return Err(FerryError::new(ErrorKind::Permission, "pin.lock_is_on")
                    .with_message("the PIN is removed with the PIN while the app lock is on"));
            }
            let _turn = shared.pin.turn.lock().await;
            shared.services.secrets.delete(RECORD.to_owned()).await?;
            shared.services.secrets.delete(TRIES.to_owned()).await
        })
        .await
    }
}

#[cfg(test)]
mod tests;

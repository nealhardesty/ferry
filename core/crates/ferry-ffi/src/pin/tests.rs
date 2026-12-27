//! The Ferry PIN: what is kept, what a wrong try costs, and that neither
//! a restart nor the clock shortens a wait.

use super::*;
use crate::core::Tuning;
use crate::core::testing::{config, started};
use crate::services::{MemorySecretStore, Services};

const PIN: &str = "246813";
/// scrypt at a cost a test can afford; the record says which was used.
const CHEAP: u8 = 4;

fn block<T>(work: impl std::future::Future<Output = Result<T, FerryError>>) -> T {
    crate::runtime::block_on(work).unwrap()
}

/// As if this much time had passed: the stored time of the last try is
/// moved back, and this process's own clock forgets its wait.
async fn pass(core: &Core, ms: i64) {
    let mut tries = core.shared.pin_tries().await.unwrap();
    tries.last_ms -= ms;
    core.shared.keep_tries(tries).await.unwrap();
    *core.shared.pin.wait_ends.lock().unwrap() = None;
}

#[test]
fn spec_14_3_the_wait_is_a_minute_after_five_wrong_tries_and_doubles_to_an_hour() {
    let waits: Vec<i64> = (0..=13)
        .map(|wrong| wait_after(wrong) / MINUTE_MS)
        .collect();
    assert_eq!(waits, [0, 0, 0, 0, 0, 1, 2, 4, 8, 16, 32, 60, 60, 60]);
    assert_eq!(wait_after(u32::MAX), LONGEST_MS);
}

#[test]
fn spec_14_3_a_pin_is_six_to_twelve_digits_and_is_never_kept() {
    let (core, _dir) = started();
    block(async {
        assert_eq!(
            core.pin_state().await?,
            PinState {
                is_set: false,
                wrong_tries: 0,
                wait_until_ms: None
            }
        );
        for bad in ["12345", "1234567890123", "12345a", "١٢٣٤٥٦", "", "12 456"] {
            let refused = core.set_pin(None, bad.into()).await.unwrap_err();
            assert_eq!(refused.detail().code, "pin.invalid", "{bad:?}");
        }
        assert_eq!(
            core.check_pin(PIN.into()).await.unwrap_err().detail().code,
            "pin.not_set"
        );

        assert!(core.shared.set_pin_at(None, PIN, CHEAP).await?.ok);
        assert!(core.pin_state().await?.is_set);
        let secrets = &core.shared.services.secrets;
        let record = secrets.get(RECORD.into()).await?.unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&record).unwrap();
        assert_eq!(parsed["v"], 1);
        assert_eq!(
            parsed["salt"].as_str().unwrap().len(),
            32,
            "16 random bytes"
        );
        assert_eq!(parsed["hash"].as_str().unwrap().len(), 64, "32 bytes");
        assert!(!record.contains(PIN));
        // The same PIN set again has another salt and another hash.
        assert!(
            core.shared
                .set_pin_at(Some(PIN.into()), PIN, CHEAP)
                .await?
                .ok
        );
        let again = secrets.get(RECORD.into()).await?.unwrap();
        assert_ne!(record, again);

        assert!(core.check_pin(PIN.into()).await?.ok);
        // Something that cannot be a PIN is not a try.
        assert_eq!(
            core.check_pin("abc".into())
                .await
                .unwrap_err()
                .detail()
                .code,
            "pin.invalid"
        );
        assert_eq!(core.pin_state().await?.wrong_tries, 0);
        Ok(())
    });
}

#[test]
fn spec_14_3_a_new_pin_is_hashed_at_the_stated_cost() {
    let (core, _dir) = started();
    block(async {
        assert!(core.set_pin(None, PIN.into()).await?.ok);
        let record = core
            .shared
            .services
            .secrets
            .get(RECORD.into())
            .await?
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&record).unwrap();
        assert_eq!(
            (
                parsed["log_n"].as_u64(),
                parsed["r"].as_u64(),
                parsed["p"].as_u64()
            ),
            (Some(14), Some(8), Some(1))
        );
        assert!(core.check_pin(PIN.into()).await?.ok);
        assert!(!core.check_pin("246814".into()).await?.ok);
        Ok(())
    });
}

#[test]
fn spec_14_3_five_wrong_tries_make_the_next_wait_and_a_try_during_the_wait_is_not_looked_at() {
    let (core, _dir) = started();
    block(async {
        core.shared.set_pin_at(None, PIN, CHEAP).await?;
        for n in 1..=4 {
            let wrong = core.check_pin("000000".into()).await?;
            assert_eq!(
                (
                    wrong.ok,
                    wrong.waiting,
                    wrong.wrong_tries,
                    wrong.wait_until_ms
                ),
                (false, false, n, None)
            );
        }
        let before = now_ms();
        let fifth = core.check_pin("000000".into()).await?;
        assert_eq!(
            (fifth.ok, fifth.waiting, fifth.wrong_tries),
            (false, false, 5)
        );
        let until = fifth.wait_until_ms.unwrap();
        assert!((before + MINUTE_MS..=now_ms() + MINUTE_MS).contains(&until));
        assert_eq!(core.pin_state().await?.wrong_tries, 5);
        assert!(core.pin_state().await?.wait_until_ms.is_some());

        // During the wait even the right PIN is not looked at, and
        // asking costs nothing.
        for pin in [PIN, "000000", PIN] {
            let held = core.check_pin(pin.into()).await?;
            assert_eq!((held.ok, held.waiting, held.wrong_tries), (false, true, 5));
            assert!(held.wait_until_ms.is_some());
        }

        // The minute over, a wrong try doubles the wait.
        pass(&core, MINUTE_MS + 1).await;
        assert_eq!(core.pin_state().await?.wait_until_ms, None);
        let sixth = core.check_pin("000000".into()).await?;
        assert_eq!(sixth.wrong_tries, 6);
        let wait = sixth.wait_until_ms.unwrap() - now_ms();
        assert!(
            (2 * MINUTE_MS - 2000..=2 * MINUTE_MS).contains(&wait),
            "{wait}"
        );

        // And the right PIN, when the wait is over, forgives everything.
        pass(&core, 2 * MINUTE_MS + 1).await;
        let right = core.check_pin(PIN.into()).await?;
        assert_eq!(
            (right.ok, right.wrong_tries, right.wait_until_ms),
            (true, 0, None)
        );
        assert_eq!(
            core.pin_state().await?,
            PinState {
                is_set: true,
                wrong_tries: 0,
                wait_until_ms: None
            }
        );
        assert_eq!(core.check_pin("000000".into()).await?.wrong_tries, 1);
        Ok(())
    });
}

#[test]
fn spec_14_3_neither_a_restart_nor_the_clock_shortens_a_wait() {
    let (config, _dir) = config();
    let secrets: Arc<dyn crate::services::SecretStore> = Arc::new(MemorySecretStore::default());
    let services = || Services {
        secrets: Arc::clone(&secrets),
        platform_stores: Vec::new(),
    };
    block(async {
        let core = Core::start_with(config.clone(), services(), Tuning::default()).await?;
        core.shared.set_pin_at(None, PIN, CHEAP).await?;
        for _ in 0..5 {
            core.check_pin("111111".into()).await?;
        }
        let until = core.pin_state().await?.wait_until_ms.unwrap();

        // The clock put forward within this run of the app: its own
        // clock, which cannot be set, still holds the wait.
        let mut tries = core.shared.pin_tries().await?;
        let real = tries;
        tries.last_ms -= 10 * MINUTE_MS;
        core.shared.keep_tries(tries).await?;
        let held = core.check_pin(PIN.into()).await?;
        assert!(held.waiting && !held.ok, "{held:?}");
        core.shared.keep_tries(real).await?;
        core.stop().await;
        drop(core);

        // Closing Ferry does not shorten it.
        let core = Core::start_with(config.clone(), services(), Tuning::default()).await?;
        let state = core.pin_state().await?;
        assert_eq!((state.is_set, state.wrong_tries), (true, 5));
        assert!((state.wait_until_ms.unwrap() - until).abs() < 1000);
        assert!(core.check_pin(PIN.into()).await?.waiting);

        // The clock put back restarts the wait from now.
        let mut tries = core.shared.pin_tries().await?;
        tries.last_ms = now_ms() + 30 * MINUTE_MS;
        core.shared.keep_tries(tries).await?;
        let restarted = core.pin_state().await?.wait_until_ms.unwrap() - now_ms();
        assert!(
            (MINUTE_MS - 2000..=MINUTE_MS).contains(&restarted),
            "{restarted}"
        );
        assert!(core.shared.pin_tries().await?.last_ms <= now_ms());
        core.stop().await;
        Ok(())
    });
}

#[test]
fn spec_14_3_only_the_pin_changes_or_removes_the_pin() {
    let (core, _dir) = started();
    block(async {
        core.shared.set_pin_at(None, PIN, CHEAP).await?;
        // Changing it needs the current one.
        let needed = core.set_pin(None, "135790".into()).await.unwrap_err();
        assert_eq!(
            (needed.kind(), needed.detail().code.as_str()),
            (ErrorKind::Auth, "pin.needed")
        );
        let wrong = core
            .shared
            .set_pin_at(Some("999999".into()), "135790", CHEAP)
            .await?;
        assert_eq!((wrong.ok, wrong.wrong_tries), (false, 1));
        assert!(core.check_pin(PIN.into()).await?.ok, "unchanged");
        assert!(
            core.shared
                .set_pin_at(Some(PIN.into()), "135790", CHEAP)
                .await?
                .ok
        );
        assert!(!core.check_pin(PIN.into()).await?.ok);
        assert!(core.check_pin("135790".into()).await?.ok);

        // Removing it too.
        let wrong = core.remove_pin(PIN.into()).await?;
        assert!(!wrong.ok);
        assert!(core.pin_state().await?.is_set);
        // While the lock is on, the record is not removed without it.
        core.set_setting_bool("security.app_lock".into(), true)
            .await?;
        let refused = core.discard_pin_record().await.unwrap_err();
        assert_eq!(refused.detail().code, "pin.lock_is_on");
        assert!(core.pin_state().await?.is_set);
        assert!(core.remove_pin("135790".into()).await?.ok);
        assert_eq!(
            core.pin_state().await?,
            PinState {
                is_set: false,
                wrong_tries: 0,
                wait_until_ms: None
            }
        );
        let secrets = &core.shared.services.secrets;
        assert_eq!(secrets.get(RECORD.into()).await?, None);
        assert_eq!(secrets.get(TRIES.into()).await?, None);

        // A record left by an earlier installation, found with the lock
        // off, is removed at launch.
        core.set_setting_bool("security.app_lock".into(), false)
            .await?;
        core.shared.set_pin_at(None, PIN, CHEAP).await?;
        core.discard_pin_record().await?;
        assert!(!core.pin_state().await?.is_set);
        Ok(())
    });
}

#[test]
fn spec_14_3_biometrics_forgive_the_count_and_a_damaged_record_is_no_record() {
    let (core, _dir) = started();
    block(async {
        core.shared.set_pin_at(None, PIN, CHEAP).await?;
        for _ in 0..5 {
            core.check_pin("111111".into()).await?;
        }
        assert!(core.check_pin(PIN.into()).await?.waiting);
        core.forgive_pin_tries().await?;
        assert_eq!(
            core.pin_state().await?,
            PinState {
                is_set: true,
                wrong_tries: 0,
                wait_until_ms: None
            }
        );
        assert!(core.check_pin(PIN.into()).await?.ok);

        let secrets = &core.shared.services.secrets;
        secrets.set(RECORD.into(), "not a record".into()).await?;
        assert!(!core.pin_state().await?.is_set);
        assert_eq!(
            core.check_pin(PIN.into()).await.unwrap_err().detail().code,
            "pin.not_set"
        );
        // A record that asks for an absurd cost is refused, not obeyed.
        secrets
            .set(
                RECORD.into(),
                r#"{"v":1,"log_n":30,"r":8,"p":1,"salt":"00","hash":"00"}"#.into(),
            )
            .await?;
        let refused = core.check_pin(PIN.into()).await.unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Internal);
        Ok(())
    });
}

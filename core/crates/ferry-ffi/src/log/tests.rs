//! The log: what it may hold, that it stays within its bounds, and that
//! no secret the core was shown is ever in it.

use std::path::Path;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::sync_runs::RunTrigger;
use crate::syncs::{SyncMode, new_sync_draft};
use crate::vaults::{VaultCipher, VaultCreateRequest};

fn exported(core: &Core, dir: &Path) -> String {
    let to = dir.join("export.txt");
    let export =
        crate::runtime::block_on(core.export_log(to.to_string_lossy().into_owned())).unwrap();
    let text = std::fs::read_to_string(&to).unwrap();
    assert_eq!(export.bytes, text.len() as u64);
    assert_eq!(export.lines, text.matches('\n').count() as u64);
    text
}

#[test]
fn a_remembered_secret_is_replaced_and_so_is_every_string_of_a_stored_record() {
    let scrubber = Scrubber::default();
    scrubber.remember("hunter2-and-more");
    scrubber.remember(r#"{"refresh_token":"1//0gRefreshTokenValue","expires":3600,"scopes":["drive.readonly.scope"]}"#);
    scrubber.remember("ab"); // too short to be worth replacing
    let line = scrubber.scrub("login hunter2-and-more failed; token 1//0gRefreshTokenValue; cab");
    assert_eq!(line, "login [redacted] failed; token [redacted]; cab");
    assert!(!format!("{scrubber:?}").contains("hunter2"));
    // A secret that contains another is replaced whole.
    scrubber.remember("hunter2-and-more-and-yet-more");
    assert_eq!(
        scrubber.scrub("x hunter2-and-more-and-yet-more y"),
        "x [redacted] y"
    );
}

#[test]
fn what_is_shaped_like_a_credential_is_replaced_whatever_it_is() {
    let scrubber = Scrubber::default();
    let cases = [
        (
            "Authorization: Bearer ya29.a0AfH6SMB",
            "Authorization: [redacted]",
        ),
        (
            "GET /b/k?X-Amz-Signature=abc123&X-Amz-Date=2026",
            "GET /b/k?X-Amz-Signature=[redacted]&X-Amz-Date=2026",
        ),
        (
            "https://u/upload?upload_id=ADPycdu&part=1",
            "https://u/upload?upload_id=[redacted]&part=1",
        ),
        (
            "password=swordfish, user=neo",
            "password=[redacted], user=neo",
        ),
        ("grant code=4/0AX4 done", "grant code=[redacted] done"),
        (
            "barcode=123 and encode=utf8 stay",
            "barcode=123 and encode=utf8 stay",
        ),
        ("nothing to see", "nothing to see"),
    ];
    for (line, want) in cases {
        assert_eq!(scrubber.scrub(line), want, "{line}");
    }
}

#[test]
fn no_secret_given_to_the_core_is_in_the_log_or_its_export() {
    let (core, dir) = started();
    let vault_password = "correct horse battery staple";
    let connection_secret = "S3-secret-access-key-0123456789";
    let token = r#"{"refresh_token":"1//refresh-token-of-the-account","client_secret":"GOCSPX-client-secret"}"#;
    crate::runtime::block_on(async {
        core.set_setting_text("diagnostics.log_detail".into(), "detailed".into())
            .await?;
        let disk = core
            .add_location(device_draft("Disk", &dir.path().join("disk"), true))
            .await?
            .id;
        // A vault, made and unlocked with a password.
        let vault = core
            .create_vault_with_cost(
                VaultCreateRequest {
                    location_id: disk,
                    name: "Papers".into(),
                    password: vault_password.into(),
                    cipher: VaultCipher::AesGcm,
                    keep_password: false,
                    unattended: false,
                    lock_after_secs: None,
                },
                16,
            )
            .await?;
        core.lock_vault(vault.vault.id)?;
        let wrong = core
            .unlock_vault(vault.vault.id, Some("a wrong password".into()), false)
            .await;
        assert!(wrong.is_err());
        core.unlock_vault(vault.vault.id, Some(vault_password.into()), false)
            .await?;
        // Secrets that cross the secret store, as a connection's and an
        // account's do.
        let secrets = &core.shared.services.secrets;
        secrets
            .set("connection.7.secret".into(), connection_secret.into())
            .await?;
        secrets.set("account.3.token".into(), token.into()).await?;
        assert_eq!(
            secrets.get("connection.7.secret".into()).await?.as_deref(),
            Some(connection_secret)
        );
        // Whatever a careless line holds, the secret is not written.
        for message in [
            format!("signing in with {connection_secret}"),
            format!("vault opened with {vault_password}"),
            "refresh 1//refresh-token-of-the-account with GOCSPX-client-secret".to_owned(),
            "the wrong one was: a wrong password".to_owned(),
            "url https://s3.example/b/k?X-Amz-Signature=deadbeefcafe&x=1".to_owned(),
        ] {
            core.log_note("test".into(), message);
        }
        // A sync into the vault, so that the log has real lines.
        let source = dir.path().join("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("tax-return-2026.pdf"),
            b"file content that is private",
        )
        .unwrap();
        let hub = core
            .add_location(device_draft("Source", &source, true))
            .await?
            .id;
        let sync = core
            .add_sync(new_sync_draft(
                "Safe".into(),
                hub,
                vec![vault.vault.location_id.unwrap()],
                SyncMode::Mirror,
            ))
            .await?
            .sync
            .sync
            .id;
        let first = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        core.approve_run(first.run.id)?.wait().await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();

    let text = exported(&core, dir.path());
    assert!(text.contains("started:"), "{text}");
    assert!(text.contains("vault 1 unlocked"));
    assert!(text.contains("of sync 1"));
    assert!(text.contains("[redacted]"));
    for secret in [
        vault_password,
        connection_secret,
        "1//refresh-token-of-the-account",
        "GOCSPX-client-secret",
        "a wrong password",
        "deadbeefcafe",
        "file content that is private",
    ] {
        assert!(!text.contains(secret), "the log holds {secret:?}:\n{text}");
    }
    // A name inside a vault is not written even at the detailed level.
    assert!(!text.contains("tax-return-2026"), "{text}");
    // Nor is anything of it in the files themselves.
    let folder = std::path::PathBuf::from(core.log_info().folder);
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let raw = std::fs::read_to_string(entry.path()).unwrap();
        for secret in [vault_password, connection_secret, "GOCSPX-client-secret"] {
            assert!(!raw.contains(secret));
        }
    }
}

#[test]
fn paths_are_written_only_at_the_detailed_level() {
    let (core, dir) = started();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    crate::runtime::block_on(async {
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(a.join("holiday-plans.txt"), b"x").unwrap();
        let hub = core.add_location(device_draft("A", &a, true)).await?.id;
        let target = core.add_location(device_draft("B", &b, true)).await?.id;
        let sync = core
            .add_sync(new_sync_draft(
                "Pair".into(),
                hub,
                vec![target],
                SyncMode::TwoWay,
            ))
            .await?
            .sync
            .sync
            .id;
        let first = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        core.approve_run(first.run.id)?.wait().await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();
    let normal = exported(&core, dir.path());
    assert!(normal.contains("log detail normal"));
    assert!(
        normal.contains("ended done") || normal.contains("ended Done"),
        "{normal}"
    );
    assert!(!normal.contains("holiday-plans"), "{normal}");
    assert!(!normal.contains(&*a.to_string_lossy()), "no folder either");

    crate::runtime::block_on(async {
        core.set_setting_text("diagnostics.log_detail".into(), "detailed".into())
            .await?;
        std::fs::write(a.join("second-file.txt"), b"y").unwrap();
        let sync = core.syncs().await?[0].sync.id;
        core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();
    // The events are written by a task of the core's; stopping waits
    // for it.
    crate::runtime::block_on(async {
        core.stop().await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
    let detailed =
        std::fs::read_to_string(Path::new(&core.log_info().folder).join("ferry.log")).unwrap();
    assert!(detailed.contains("second-file.txt"), "{detailed}");
    assert!(
        !detailed.contains("holiday-plans"),
        "written before, at normal"
    );
}

#[test]
fn the_log_stays_within_its_bounds_and_can_be_cleared() {
    let (core, dir) = started();
    let line = "x".repeat(1900);
    // 14,000 lines of about 2 kB: 27 MB offered.
    for _ in 0..14_000 {
        core.log_note("fill".into(), line.clone());
    }
    let info = core.log_info();
    assert_eq!(info.files, KEPT + 1, "{info:?}");
    assert!(
        info.bytes <= u64::from(KEPT + 1) * (FILE_BYTES + 2100),
        "{info:?}"
    );
    assert!(info.bytes <= 20 * 1024 * 1024 + 21_000, "{info:?}");
    assert_eq!(info.detail, "normal");
    let text = exported(&core, dir.path());
    assert!(text.starts_with("Ferry log, exported "));
    // A line with a line break in it is one line.
    core.log_note(
        "forge!? area with spaces".into(),
        "one\n2099-01-01T00:00:00.000Z error core: forged".into(),
    );
    let last = exported(&core, dir.path());
    let last = last.lines().last().unwrap();
    assert!(
        last.contains("app.forgeareawithspaces: one 2099-01-01"),
        "{last}"
    );

    core.clear_log();
    let info = core.log_info();
    assert_eq!(info.files, 1);
    assert!(info.bytes < 200);
}

#[test]
fn a_time_is_stamped_in_utc() {
    assert_eq!(stamp(1_800_000_000_123), "2027-01-15T08:00:00.123Z");
    assert_eq!(stamp(0), "1970-01-01T00:00:00.000Z");
}

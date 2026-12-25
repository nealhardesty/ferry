//! The store conformance suite (ARCHITECTURE §7.7) against the backend
//! pointed at the fake Drive, in the shapes the app will use it in.

use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::drive::DriveConfig;
use ferry_store::testing::conformance;
use ferry_store::{Store, StoreExt};

use crate::fake::ROOT_ID;
use crate::{Rig, p, test_config, test_uploads};

fn judge(report: &conformance::Report, rig: &Rig) {
    eprintln!("drive conformance: {report}");
    report.assert_passed();
    // The suite has checks for abilities Drive lacks; nothing else may be
    // skipped, or a regression could hide as "does not apply".
    let skipped: Vec<&str> = report.skipped().map(|check| check.name).collect();
    for name in &skipped {
        assert!(
            [
                "write_if_absent",
                "write_if_version",
                "read_only_location_refuses_changes",
                "folders_exist_only_while_full_where_declared"
            ]
            .contains(name),
            "an unexpected check was skipped: {name} ({report})"
        );
    }
    rig.assert_nothing_destroyed();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bare_backend_conforms() {
    let rig = Rig::new().await;
    let report = conformance::run(&rig.drive).await;
    judge(&report, &rig);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_backend_conforms_inside_the_four_layers() {
    let rig = Rig::new().await;
    let store = rig.stacked();
    let report = conformance::run(&*store).await;
    judge(&report, &rig);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_conforms_when_every_listing_is_paged_and_pages_come_up_short() {
    let rig = Rig::with(test_config().with_page_size(3).with_walk_batch(2)).await;
    {
        let mut state = rig.fake.lock();
        state.max_page = Some(2);
        state.empty_first_page = true;
    }
    let report = conformance::run(&rig.drive).await;
    judge(&report, &rig);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_conforms_with_no_folder_memory_at_all() {
    let rig = Rig::with(test_config().with_folder_cache(Duration::ZERO)).await;
    let report = conformance::run(&rig.drive).await;
    judge(&report, &rig);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_conforms_when_searching_several_folders_at_once_finds_nothing() {
    let rig = Rig::new().await;
    rig.fake.lock().break_multi_parent_search = true;
    let report = conformance::run(&rig.drive).await;
    judge(&report, &rig);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_conforms_when_every_upload_is_resumable_and_unsized() {
    // A limit of zero sends even a three-byte file through a session.
    let mut uploads = test_uploads();
    uploads.single_request_limit = 0;
    let rig = Rig::with(test_config().with_upload(uploads)).await;
    let report = conformance::run(&rig.drive).await;
    judge(&report, &rig);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_location_on_a_subfolder_conforms_and_stays_inside_it() {
    let rig = Rig::new().await;
    let outside = rig
        .fake
        .add(ROOT_ID, "not-ferrys.txt", "text/plain", b"leave me");
    let location = rig.drive.subfolder(&p("Backups/Phone")).await.unwrap();
    let store: Arc<dyn Store> = Arc::new(location);
    let report = conformance::run(&*store).await;
    judge(&report, &rig);

    // The suite cleaned up after itself, inside the subfolder only.
    assert!(store.list_all(&p("")).await.unwrap().is_empty());
    let untouched = rig.fake.file(&outside).unwrap();
    assert!(!untouched.trashed);
    assert_eq!(untouched.content, b"leave me");
    let at_root: Vec<String> = rig
        .drive
        .list_all(&p(""))
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.name().to_owned())
        .collect();
    assert_eq!(at_root.len(), 2, "{at_root:?}");
    assert!(
        at_root.contains(&"Backups".to_owned()) && at_root.contains(&"not-ferrys.txt".to_owned())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_default_settings_conform_too() {
    // 5 MB in one request, 8 MiB pieces: nothing in the suite is that big,
    // so this is the path most real files take.
    let rig = Rig::with(DriveConfig::default()).await;
    let report = conformance::run(&rig.drive).await;
    judge(&report, &rig);
}

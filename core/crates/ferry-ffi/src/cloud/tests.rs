//! iCloud Drive through the boundary, with `ferry-store`'s stand-in
//! service behind the trait the app implements.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferry_store::backend::device::{CloudFiles, CloudIntent};
use ferry_store::testing::cloud::FakeCloud;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::events::Event;
use crate::events::testing::Recorder;
use crate::ops::{BrowseMode, BrowsePage, BrowseRequest};
use crate::sync_runs::{RunResult, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};

/// What an app's service is: the stand-in, behind the app's trait. It
/// keeps only the folder it was given, as iCloud keeps its container.
struct Service {
    cloud: FakeCloud,
    root: std::path::PathBuf,
    open: Mutex<HashMap<u64, Box<dyn Send + Sync>>>,
    next: AtomicU64,
    ended_unknown: AtomicU64,
}

impl Service {
    fn new(root: &Path) -> Arc<Self> {
        Arc::new(Self {
            cloud: FakeCloud::new(),
            root: root.to_owned(),
            open: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            ended_unknown: AtomicU64::new(0),
        })
    }
}

fn up(error: ferry_store::Error) -> FerryError {
    error.into()
}

fn item_up(item: ferry_store::backend::device::CloudItem) -> CloudItem {
    CloudItem {
        name: item.name,
        is_folder: item.is_folder,
        size: item.size,
        modified_ms: item.modified.map(ferry_store::Timestamp::as_millis),
        content: match item.content {
            ferry_store::backend::device::CloudContent::NotDownloaded => {
                CloudContent::NotDownloaded
            }
            ferry_store::backend::device::CloudContent::Downloading => CloudContent::Downloading,
            _ => CloudContent::Downloaded,
        },
        uploaded: item.uploaded,
        uploading: item.uploading,
        percent: item.percent,
        conflicts: item
            .conflicts
            .into_iter()
            .map(|version| CloudVersion {
                id: version.id,
                modified_ms: version.modified.map(ferry_store::Timestamp::as_millis),
                device: version.device,
            })
            .collect(),
        error: item.error,
    }
}

#[async_trait::async_trait]
impl CloudDrive for Service {
    fn covers(&self, path: String) -> bool {
        Path::new(&path).starts_with(&self.root)
    }

    async fn items(&self, folder: String) -> Result<Vec<CloudItem>, FerryError> {
        let items = self.cloud.items(Path::new(&folder)).await.map_err(up)?;
        Ok(items.into_iter().map(item_up).collect())
    }

    async fn item(&self, path: String) -> Result<Option<CloudItem>, FerryError> {
        Ok(self
            .cloud
            .item(Path::new(&path))
            .await
            .map_err(up)?
            .map(item_up))
    }

    async fn begin_access(
        &self,
        access: CloudAccess,
        path: String,
        other_path: Option<String>,
    ) -> Result<u64, FerryError> {
        let intent = match access {
            CloudAccess::Read => CloudIntent::Read,
            CloudAccess::Write => CloudIntent::Write,
            CloudAccess::Delete => CloudIntent::Delete,
            CloudAccess::Move => CloudIntent::Move,
        };
        let guard = self
            .cloud
            .begin(
                intent,
                Path::new(&path),
                other_path.as_deref().map(Path::new),
            )
            .await
            .map_err(up)?;
        let token = self.next.fetch_add(1, Ordering::SeqCst);
        self.open.lock().unwrap().insert(token, guard);
        Ok(token)
    }

    fn end_access(&self, token: u64) {
        if self.open.lock().unwrap().remove(&token).is_none() {
            self.ended_unknown.fetch_add(1, Ordering::SeqCst);
        }
    }

    async fn start_download(&self, path: String) -> Result<(), FerryError> {
        self.cloud
            .start_download(Path::new(&path))
            .await
            .map_err(up)
    }

    async fn evict(&self, path: String) -> Result<(), FerryError> {
        self.cloud.evict(Path::new(&path)).await.map_err(up)
    }

    async fn keep_version(
        &self,
        path: String,
        version_id: String,
        save_as: String,
    ) -> Result<(), FerryError> {
        self.cloud
            .keep_version(Path::new(&path), &version_id, Path::new(&save_as))
            .await
            .map_err(up)
    }
}

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

fn ask(location_id: i64, path: &str, mode: BrowseMode) -> BrowseRequest {
    BrowseRequest {
        location_id,
        path: path.to_owned(),
        sort: None,
        show_hidden: Some(true),
        mode,
        offset: 0,
        limit: 200,
    }
}

fn names(page: &BrowsePage) -> Vec<&str> {
    page.items.iter().map(|item| item.name.as_str()).collect()
}

fn row<'a>(page: &'a BrowsePage, name: &str) -> &'a crate::ops::BrowseItem {
    page.items
        .iter()
        .find(|item| item.name == name)
        .unwrap_or_else(|| panic!("no row {name}: {:?}", names(page)))
}

fn code(result: Result<impl Sized, FerryError>) -> String {
    match result {
        Ok(_) => "allowed".to_owned(),
        Err(error) => error.detail().code,
    }
}

#[test]
fn a_folder_icloud_keeps_shows_every_file_as_itself_and_says_where_its_content_is() {
    let (core, dir) = started();
    let drive = dir.path().join("Mobile Documents/Ferry");
    let plain = dir.path().join("plain");
    write(&drive, "docs/report.pdf", b"the whole report");
    write(&drive, "docs/notes.txt", b"notes");
    write(&plain, "a.txt", b"a");
    let service = Service::new(&dir.path().join("Mobile Documents"));
    crate::runtime::block_on(async {
        let cloud = core
            .add_location(device_draft("iCloud", &drive, false))
            .await?
            .id;
        let local = core
            .add_location(device_draft("Plain", &plain, false))
            .await?
            .id;
        // Until the app hands the service over, it is a folder like any.
        assert!(!core.is_cloud_location(cloud)?);
        let page = core.browse(ask(cloud, "docs", BrowseMode::Refresh)).await?;
        assert_eq!(row(&page, "report.pdf").cloud, None);

        core.set_cloud_drive(service.clone());
        assert!(core.is_cloud_location(cloud)?);
        assert!(!core.is_cloud_location(local)?);
        assert_eq!(
            core.is_cloud_location(9_999).unwrap_err().kind(),
            ErrorKind::NotFound
        );

        // The system takes the report off the device.
        service
            .cloud
            .evict_now(&drive.join("docs/report.pdf"))
            .unwrap();
        assert!(drive.join("docs/.report.pdf.icloud").exists());
        for mode in [BrowseMode::Refresh, BrowseMode::CacheThenRefresh] {
            let page = core.browse(ask(cloud, "docs", mode)).await?;
            assert_eq!(names(&page), ["notes.txt", "report.pdf"], "{mode:?}");
            let report = row(&page, "report.pdf");
            assert_eq!(report.size, Some(16), "its own size, not the stand-in's");
            assert_eq!(report.kind, crate::ops::ItemKind::File);
            assert!(!report.hidden);
            let state = report.cloud.as_ref().expect("a cloud row says where it is");
            assert_eq!(state.content, CloudContent::NotDownloaded);
            assert!(state.uploaded);
            assert_eq!(
                row(&page, "notes.txt").cloud.as_ref().unwrap().content,
                CloudContent::Downloaded
            );
            assert_eq!(
                page.hidden_count, 0,
                "the stand-in is not a hidden file either"
            );
        }
        assert!(
            service.cloud.downloads().is_empty(),
            "looking downloads nothing"
        );
        let status = core
            .cloud_status(cloud, "docs/report.pdf".into())
            .await?
            .unwrap();
        assert_eq!(
            (status.content, status.size),
            (CloudContent::NotDownloaded, Some(16))
        );
        assert_eq!(core.cloud_status(cloud, "docs/nothing".into()).await?, None);
        // A search finds it by its own name, too.
        let search = core.search(cloud, String::new(), "report".into(), true)?;
        let mut found = Vec::new();
        while let Some(batch) = Arc::clone(&search).next_batch().await {
            found.extend(batch.hits.into_iter().map(|hit| hit.item.name));
            if batch.done {
                break;
            }
        }
        assert_eq!(found, ["report.pdf"]);

        // Opening it brings it down, through the store: it is not opened
        // in place, where there is nothing to open.
        let opened = core
            .open_file(cloud, "docs/report.pdf".into())?
            .wait()
            .await?;
        assert_eq!(
            std::fs::read(&opened.local_path).unwrap(),
            b"the whole report"
        );
        assert!(
            !Path::new(&opened.local_path).starts_with(&drive),
            "{}",
            opened.local_path
        );
        assert_eq!(service.cloud.downloads(), [drive.join("docs/report.pdf")]);

        // "Remove Download" and "Download Now".
        core.cloud_evict(cloud, "docs/notes.txt".into()).await?;
        assert!(service.cloud.is_away(&drive.join("docs/notes.txt")));
        let page = core.browse(ask(cloud, "docs", BrowseMode::Refresh)).await?;
        assert_eq!(
            row(&page, "notes.txt").cloud.as_ref().unwrap().content,
            CloudContent::NotDownloaded
        );
        core.cloud_download(cloud, "docs/notes.txt".into()).await?;
        assert_eq!(
            std::fs::read(drive.join("docs/notes.txt")).unwrap(),
            b"notes"
        );
        // What has not gone up is the only copy: it stays.
        service
            .cloud
            .set_uploaded(&drive.join("docs/notes.txt"), false);
        let refused = core
            .cloud_evict(cloud, "docs/notes.txt".into())
            .await
            .unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Conflict);
        assert_eq!(refused.detail().code, "cloud.not-uploaded");
        assert!(crate::error_words("cloud.not-uploaded".into()).is_some());
        assert!(drive.join("docs/notes.txt").exists());
        assert_eq!(
            code(core.cloud_evict(cloud, "docs/nothing".into()).await),
            "store.not_found"
        );
        // None of it applies to a folder iCloud does not keep.
        for refused in [
            code(core.cloud_evict(local, "a.txt".into()).await),
            code(core.cloud_download(local, "a.txt".into()).await),
            code(core.cloud_status(local, "a.txt".into()).await),
        ] {
            assert_eq!(refused, "cloud.not-a-cloud-folder");
        }
        let page = core.browse(ask(local, "", BrowseMode::Refresh)).await?;
        assert_eq!(row(&page, "a.txt").cloud, None);

        // Every access that was opened was closed, once.
        assert!(service.open.lock().unwrap().is_empty());
        assert_eq!(service.cloud.open_accesses(), 0);
        assert_eq!(service.ended_unknown.load(Ordering::SeqCst), 0);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn what_icloud_changes_by_itself_is_shown_when_the_app_says_so() {
    let (core, dir) = started();
    let drive = dir.path().join("Mobile Documents/Ferry");
    write(&drive, "docs/a.txt", b"a");
    let service = Service::new(&drive);
    let recorder = Arc::new(Recorder::default());
    crate::runtime::block_on(async {
        core.set_cloud_drive(service.clone());
        let cloud = core
            .add_location(device_draft("iCloud", &drive, false))
            .await?
            .id;
        let _subscription = core.subscribe(recorder.clone())?;
        let page = core.browse(ask(cloud, "docs", BrowseMode::Refresh)).await?;
        assert_eq!(names(&page), ["a.txt"]);

        // Another device adds a file; it arrives not downloaded. A held
        // listing does not know.
        service
            .cloud
            .arrive(
                &drive.join("docs/from-the-laptop.txt"),
                b"written elsewhere",
                ferry_store::Timestamp::from_millis(1_750_000_000_000),
            )
            .unwrap();
        let held = core
            .browse(ask(cloud, "docs", BrowseMode::CacheOnly))
            .await?;
        assert_eq!(names(&held), ["a.txt"]);

        // The app's watcher says so, by absolute path.
        let told = core.cloud_changed(vec![
            drive
                .join("docs/from-the-laptop.txt")
                .to_string_lossy()
                .into_owned(),
            "/somewhere/else/entirely.txt".into(),
        ]);
        assert_eq!(told, 1);
        let mut heard = false;
        for _ in 0..300 {
            heard = recorder.events().iter().any(|event| {
                matches!(event, Event::FolderChanged { location_id, path }
                    if *location_id == cloud && path == "docs")
            });
            if heard {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(heard, "{:?}", recorder.events());
        let page = core
            .browse(ask(cloud, "docs", BrowseMode::CacheThenRefresh))
            .await?;
        assert_eq!(names(&page), ["a.txt", "from-the-laptop.txt"]);
        let arrived = row(&page, "from-the-laptop.txt");
        assert_eq!(arrived.size, Some(17));
        assert_eq!(arrived.modified_ms, Some(1_750_000_000_000));
        assert_eq!(
            arrived.cloud.as_ref().unwrap().content,
            CloudContent::NotDownloaded
        );

        // A version iCloud held back comes out beside the file, named as
        // Ferry names a conflict copy, by the device that wrote it.
        core.set_utc_offset_minutes(0);
        service.cloud.add_version(
            &drive.join("docs/a.txt"),
            "v1",
            b"the laptop's a",
            Some("Laptop"),
            ferry_store::Timestamp::from_millis(1_750_000_000_000),
        );
        core.cloud_changed(vec![
            drive.join("docs/a.txt").to_string_lossy().into_owned(),
        ]);
        let page = core.browse(ask(cloud, "docs", BrowseMode::Refresh)).await?;
        let copy = ferry_engine::names::conflict_name("a.txt", "Laptop", 1_750_000_000_000, 0, 1);
        assert!(
            copy.contains("conflict") && copy.contains("Laptop"),
            "{copy}"
        );
        let mut listed = names(&page);
        listed.sort_unstable();
        let mut expected = ["a.txt", copy.as_str(), "from-the-laptop.txt"];
        expected.sort_unstable();
        assert_eq!(listed, expected);
        assert_eq!(
            std::fs::read(drive.join("docs").join(&copy)).unwrap(),
            b"the laptop's a"
        );
        assert_eq!(std::fs::read(drive.join("docs/a.txt")).unwrap(), b"a");
        // Once: the next listing makes no second copy.
        let again = core.browse(ask(cloud, "docs", BrowseMode::Refresh)).await?;
        assert_eq!(names(&again).len(), 3);
        assert!(service.open.lock().unwrap().is_empty());
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

/// SPEC §7, P1, through the boundary: the phone's iCloud folder is
/// mirrored to a plain folder, and the system then takes every file off
/// the device. Nothing is deleted from the copy, nothing is downloaded
/// to find that out, and a file made elsewhere arrives whole.
#[test]
fn a_sync_never_takes_a_file_that_is_not_downloaded_for_a_deletion() {
    let (core, dir) = started();
    let drive = dir.path().join("Mobile Documents/Ferry");
    let copy = dir.path().join("copy");
    write(&drive, "a.txt", b"alpha");
    write(&drive, "dir/b.txt", b"beta");
    std::fs::create_dir_all(&copy).unwrap();
    let service = Service::new(&drive);
    crate::runtime::block_on(async {
        core.set_cloud_drive(service.clone());
        let hub = core
            .add_location(device_draft("iCloud", &drive, false))
            .await?
            .id;
        let target = core
            .add_location(device_draft("Copy", &copy, false))
            .await?
            .id;
        for mode in [SyncMode::Mirror, SyncMode::TwoWay] {
            let sync = core
                .add_sync(new_sync_draft("S".into(), hub, vec![target], mode))
                .await?
                .sync
                .sync
                .id;
            let run = || async {
                let first = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
                if first.needs_approval {
                    return core.approve_run(first.run.id)?.wait().await;
                }
                Ok(first)
            };
            let done = run().await?;
            assert_eq!(done.run.result, Some(RunResult::Done), "{mode:?}: {done:?}");
            assert_eq!(std::fs::read(copy.join("dir/b.txt")).unwrap(), b"beta");

            let downloads = service.cloud.downloads().len();
            service.cloud.evict_now(&drive.join("a.txt")).unwrap();
            service.cloud.evict_now(&drive.join("dir/b.txt")).unwrap();
            let after = run().await?;
            assert_eq!(
                after.run.result,
                Some(RunResult::Done),
                "{mode:?}: {after:?}"
            );
            assert_eq!(after.pairs[0].summary.changes, 0, "{mode:?}: {after:?}");
            assert_eq!(std::fs::read(copy.join("a.txt")).unwrap(), b"alpha");
            assert_eq!(std::fs::read(copy.join("dir/b.txt")).unwrap(), b"beta");
            assert!(!copy.join(".a.txt.icloud").exists());
            assert_eq!(service.cloud.downloads().len(), downloads, "{mode:?}");

            // iCloud cannot yet say what one stand-in is: the run does
            // not go ahead on a guess.
            service.cloud.set_known(&drive.join("a.txt"), false);
            let unsure = run().await?;
            assert_ne!(unsure.run.result, Some(RunResult::Done), "{unsure:?}");
            assert!(copy.join("a.txt").exists());
            service.cloud.set_known(&drive.join("a.txt"), true);

            // A file from another device comes down whole when synced.
            let name = format!("new-{mode:?}.bin");
            service
                .cloud
                .arrive(
                    &drive.join(&name),
                    &[5_u8; 3000],
                    ferry_store::Timestamp::now(),
                )
                .unwrap();
            let brought = run().await?;
            assert_eq!(brought.run.result, Some(RunResult::Done), "{brought:?}");
            assert_eq!(std::fs::read(copy.join(&name)).unwrap(), [5_u8; 3000]);

            // Back on the device for the next mode.
            core.cloud_download(hub, "a.txt".into()).await?;
            core.cloud_download(hub, "dir/b.txt".into()).await?;
            core.remove_sync(sync, true).await?;
        }
        assert!(service.open.lock().unwrap().is_empty());
        assert_eq!(service.ended_unknown.load(Ordering::SeqCst), 0);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn the_self_test_asks_icloud_for_each_folder_it_keeps_and_says_when_it_asked_nothing() {
    use crate::diagnostics::{SelfTestCheck, SelfTestOptions};
    let (core, dir) = started();
    let drive = dir.path().join("Mobile Documents/Ferry");
    write(&drive, "a.txt", b"a");
    write(&drive, "b.txt", b"b");
    let service = Service::new(&dir.path().join("Mobile Documents"));
    crate::runtime::block_on(async {
        let note = |core: Arc<Core>| async move {
            let report = core.self_test(SelfTestOptions::default())?.wait().await?;
            let step = report
                .steps
                .into_iter()
                .find(|step| step.check == SelfTestCheck::PlatformStores)
                .expect("the step is there");
            Ok::<_, FerryError>((step.note.unwrap_or_default(), step.failure))
        };
        assert_eq!(
            note(core.clone()).await?.0,
            "none provided, iCloud: no service"
        );
        core.set_cloud_drive(service.clone());
        assert_eq!(
            note(core.clone()).await?.0,
            "none provided, iCloud: service in place, no folder of it added"
        );
        core.add_location(device_draft("iCloud", &drive, false))
            .await?;
        let (said, failure) = note(core.clone()).await?;
        assert_eq!(said, "none provided, iCloud: 1 folder(s) listed, 2 item(s)");
        assert!(failure.is_none());
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

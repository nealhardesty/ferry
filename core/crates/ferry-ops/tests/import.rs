//! Import (SPEC §9.1): files and folders that are on the device but in no
//! location go through the queue like a copy, with progress, pause,
//! resume, cancel and the name-clash question.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{World, asking, done, files, put, settled, text};
use ferry_db::{ClashPolicy, PageRequest, TransferKind, TransferState};
use ferry_ops::{ClashChoice, DEVICE_FILES, ErrorKind, JobPhase, NAMES_NOT_KEPT, OpsEvent};
use ferry_store::backend::sim::{Fault, Op, SimStore};

/// A folder standing for what a picker or a drop handed the app.
struct Inbox(tempfile::TempDir);

impl Inbox {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn write(&self, path: &str, content: &str) -> String {
        let file = self.0.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, content).unwrap();
        file.to_string_lossy().into_owned()
    }

    fn path(&self, path: &str) -> String {
        self.0.path().join(path).to_string_lossy().into_owned()
    }

    fn root(&self) -> &Path {
        self.0.path()
    }
}

/// Every file below a folder, sorted.
fn all(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            if entry.path().is_dir() {
                dirs.push(entry.path());
            } else {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn picked_files_and_a_dropped_folder_come_in_through_the_queue() {
    let w = World::new();
    let inbox = Inbox::new();
    let other = Inbox::new();
    let photo = inbox.write("Holiday photo.jpg", &"p".repeat(2_500_000));
    let note = other.write("note.txt", "from another folder");
    inbox.write("Trip/day 1.txt", "one");
    inbox.write("Trip/more/day 2.txt", "two");
    std::fs::create_dir_all(inbox.root().join("Trip/empty")).unwrap();
    let before = all(inbox.root());
    let mut events = w.ops.subscribe();

    let job = w
        .ops
        .import(
            vec![photo.clone(), inbox.path("Trip"), note],
            w.b,
            "Incoming",
            ClashPolicy::Ask,
        )
        .unwrap();
    assert_eq!(job.kind, TransferKind::Upload);
    assert_eq!(job.source, None, "the source is no location");
    assert_eq!(job.source_paths[0], photo);
    assert_eq!(
        (job.dest, job.dest_path.as_deref()),
        (Some(w.b), Some("Incoming"))
    );

    let job = done(&w.ops, job.id).await;
    assert_eq!((job.files_done, job.files_total), (4, Some(4)));
    assert_eq!(job.bytes_total, Some(2_500_000 + 19 + 3 + 3));
    let arrived: Vec<String> = files(&w.sb).into_keys().collect();
    assert_eq!(
        arrived,
        [
            "Incoming/Holiday photo.jpg",
            "Incoming/Trip/day 1.txt",
            "Incoming/Trip/more/day 2.txt",
            "Incoming/note.txt",
        ]
    );
    assert_eq!(files(&w.sb)["Incoming/Holiday photo.jpg"].len(), 2_500_000);
    assert!(
        w.sb.tree().contains_key("Incoming/Trip/empty"),
        "an empty folder comes in too"
    );
    // The sources are the app's to remove: the import never touches them.
    assert_eq!(all(inbox.root()), before);

    // It reported like any job: progress, and the folder to list again.
    let (mut progressed, mut changed) = (false, false);
    while let Some(event) = events.try_next() {
        match event {
            OpsEvent::JobProgress(progress) if progress.job == job.id => progressed = true,
            OpsEvent::FolderChanged { location, path } if location == w.b => {
                changed |= path == "Incoming";
            }
            _ => {}
        }
    }
    assert!(progressed && changed);
    // And it is in the list with the others.
    let listed = w.ops.jobs(PageRequest::default()).unwrap();
    assert!(listed.items.iter().any(|j| j.id == job.id));
}

#[tokio::test]
async fn a_name_that_is_taken_asks_like_a_copy() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    let inbox = Inbox::new();
    put(&w.sb, "a.txt", "existing a");
    put(&w.sb, "b.txt", "existing b");
    let sources = vec![
        inbox.write("a.txt", "incoming a"),
        inbox.write("b.txt", "incoming b"),
        inbox.write("c.txt", "incoming c"),
    ];

    let job = w
        .ops
        .import(sources.clone(), w.b, "", ClashPolicy::Ask)
        .unwrap();
    let question = asking(&w.ops, job.id).await;
    assert_eq!(question.existing.path, "a.txt");
    assert_eq!(question.existing.location, w.b);
    // The incoming file belongs to no location: it is named by itself.
    assert_eq!(question.incoming.location, DEVICE_FILES);
    assert_eq!(
        (question.incoming.name.as_str(), question.incoming.size),
        ("a.txt", Some(10))
    );
    assert_eq!(w.ops.job(job.id).unwrap().phase, JobPhase::Asking);
    w.ops
        .answer_clash(job.id, ClashChoice::Skip, false)
        .unwrap();
    loop {
        if asking(&w.ops, job.id).await.existing.path == "b.txt" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    w.ops
        .answer_clash(job.id, ClashChoice::KeepBoth, true)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sb, "a.txt").as_deref(), Some("existing a"));
    assert_eq!(text(&w.sb, "b.txt").as_deref(), Some("existing b"));
    assert_eq!(text(&w.sb, "b 2.txt").as_deref(), Some("incoming b"));
    assert_eq!(text(&w.sb, "c.txt").as_deref(), Some("incoming c"));

    // With the rule given up front nothing is asked.
    let job = w
        .ops
        .import(sources, w.b, "", ClashPolicy::Replace)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sb, "a.txt").as_deref(), Some("incoming a"));
}

#[tokio::test]
async fn an_import_pauses_resumes_and_cancels() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    let inbox = Inbox::new();
    for n in 0..6 {
        inbox.write(&format!("album/f{n}.txt"), "some content");
    }
    w.sb.inject(Fault::delay(Duration::from_millis(40)).on(Op::Write));
    let job = w
        .ops
        .import(vec![inbox.path("album")], w.b, "", ClashPolicy::Ask)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    w.ops.pause(job.id).unwrap();
    let paused = settled(&w.ops, job.id).await;
    assert_eq!(paused.state, TransferState::Paused);
    assert!(paused.can_resume());
    let so_far = files(&w.sb).len();
    assert!(so_far < 6, "paused part-way: {so_far}");
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(files(&w.sb).len(), so_far, "a paused import does nothing");

    w.sb.clear_faults();
    w.sb.take_log();
    w.ops.resume(job.id).unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(files(&w.sb).len(), 6);
    assert_eq!(
        w.sb.count(Op::Write),
        6 - so_far,
        "what had arrived is not sent again"
    );

    // Cancelled part-way: what arrived is whole, and nothing is half there.
    w.sb.inject(Fault::delay(Duration::from_millis(40)).on(Op::Write));
    let job = w
        .ops
        .import(vec![inbox.path("album")], w.b, "second", ClashPolicy::Ask)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    w.ops.cancel(job.id).unwrap();
    let cancelled = settled(&w.ops, job.id).await;
    assert_eq!(cancelled.state, TransferState::Cancelled);
    let second: Vec<_> = files(&w.sb)
        .into_iter()
        .filter(|(path, _)| path.starts_with("second/"))
        .collect();
    assert!(second.len() < 6);
    assert!(second.iter().all(|(path, bytes)| path.ends_with(".txt")
        && !path.contains("ferry-tmp")
        && bytes == "some content"));
}

#[tokio::test]
async fn an_import_interrupted_by_the_app_closing_resumes_after_a_restart() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    let inbox = Inbox::new();
    for n in 0..5 {
        inbox.write(&format!("f{n}.txt"), "content");
    }
    let sources: Vec<String> = (0..5).map(|n| inbox.path(&format!("f{n}.txt"))).collect();
    w.sb.inject(Fault::delay(Duration::from_millis(40)).on(Op::Write));
    let job = w.ops.import(sources, w.b, "", ClashPolicy::Ask).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    w.ops.shutdown().await;
    assert_eq!(w.ops.job(job.id).unwrap().state, TransferState::Interrupted);
    w.sb.clear_faults();

    let again = w.relaunch();
    again.start().unwrap();
    let found = again.job(job.id).unwrap();
    assert_eq!(found.state, TransferState::Interrupted);
    assert_eq!(found.source_paths.len(), 5, "the row kept the paths");
    again.resume(job.id).unwrap();
    done(&again, job.id).await;
    assert_eq!(files(&w.sb).len(), 5);
}

#[tokio::test]
async fn a_source_that_is_gone_fails_alone_and_the_rest_come_in() {
    let w = World::new();
    let inbox = Inbox::new();
    let here = inbox.write("here.txt", "here");
    let gone = inbox.path("gone.txt");
    let job = w
        .ops
        .import(vec![gone, here], w.b, "", ClashPolicy::Ask)
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(job.error_code.as_deref(), Some("not_found"));
    assert_eq!(text(&w.sb, "here.txt").as_deref(), Some("here"));
    let report = w.ops.job_report(job.id).unwrap();
    assert_eq!(report.failure_count, 1);
    assert_eq!(report.failures[0].path, "gone.txt");
}

#[tokio::test]
async fn what_cannot_be_imported_is_refused_when_it_is_queued() {
    let w = World::new();
    let inbox = Inbox::new();
    let file = inbox.write("a.txt", "a");
    let none = w
        .ops
        .import(Vec::new(), w.b, "", ClashPolicy::Ask)
        .unwrap_err();
    assert_eq!(none.kind, ErrorKind::Unsupported);
    let relative = w
        .ops
        .import(vec!["relative/a.txt".into()], w.b, "", ClashPolicy::Ask)
        .unwrap_err();
    assert_eq!(relative.kind, ErrorKind::Unsupported);
    assert_eq!(relative.path.as_deref(), Some("relative/a.txt"));
    let escape = w
        .ops
        .import(vec![file.clone()], w.b, "../out", ClashPolicy::Ask)
        .unwrap_err();
    assert_eq!(escape.kind, ErrorKind::Unsupported);
    let nowhere = w
        .ops
        .import(vec![file], ferry_db::LocationId(999), "", ClashPolicy::Ask)
        .unwrap_err();
    assert_eq!(nowhere.kind, ErrorKind::NotFound);
    assert!(w.ops.jobs(PageRequest::default()).unwrap().items.is_empty());
}

#[tokio::test]
async fn an_import_into_a_vault_writes_no_name_down() {
    // SPEC §10.5: the row of a job that touches a vault holds no path, and
    // the names of imported files are names of files in the vault.
    let w = World::new();
    w.stores.keep_names_private(w.b);
    let inbox = Inbox::new();
    let secret = inbox.write("tax-return-synthetic.pdf", "numbers");
    let job = w
        .ops
        .import(vec![secret.clone()], w.b, "papers", ClashPolicy::Ask)
        .unwrap();
    // This launch still knows what it is doing.
    assert_eq!(job.source_paths, [secret]);
    done(&w.ops, job.id).await;
    assert_eq!(
        text(&w.sb, "papers/tax-return-synthetic.pdf").as_deref(),
        Some("numbers")
    );
    let row = w.db.transfer(job.id).unwrap();
    assert!(row.source_paths.is_empty());
    assert_eq!(row.dest_path.as_deref(), Some(""));

    // A queued import into a vault does not outlive the launch.
    w.sb.inject(Fault::delay(Duration::from_millis(200)).on(Op::Write));
    let slow = inbox.write("slow.txt", "s");
    let job = w.ops.import(vec![slow], w.b, "", ClashPolicy::Ask).unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    w.ops.shutdown().await;
    let again = w.relaunch();
    again.start().unwrap();
    let after = again.job(job.id).unwrap();
    assert_eq!(after.state, TransferState::Failed);
    assert_eq!(after.error_code.as_deref(), Some(NAMES_NOT_KEPT));
}

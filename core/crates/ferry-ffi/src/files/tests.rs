//! The file calls over device folders and the simulated store.

use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::sim::SimStore;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::events::testing::Recorder;

/// A core with one device location, and the folder it is.
fn with_folder() -> (Arc<Core>, i64, PathBuf, tempfile::TempDir) {
    let (core, dir) = started();
    let folder = dir.path().join("files");
    let location = runtime::block_on(core.add_location(device_draft("Files", &folder, true)))
        .unwrap()
        .id;
    (core, location, folder, dir)
}

/// A core with one location backed by a simulated store.
fn with_sim() -> (Arc<Core>, i64, Arc<SimStore>, tempfile::TempDir) {
    let (core, dir) = started();
    let mut draft = device_draft("Sim", &dir.path().join("unused"), true);
    draft.probe = false;
    let location = runtime::block_on(core.add_location(draft)).unwrap().id;
    let sim = Arc::new(SimStore::new());
    core.shared.registry.attach(location, sim.clone());
    (core, location, sim, dir)
}

fn names(page: &EntryPage) -> Vec<&str> {
    page.entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect()
}

#[test]
fn names_sort_the_way_people_expect() {
    let mut list = vec![
        "b10.txt", "B2.txt", "a.txt", "b1.txt", "10", "9", "Zebra", "apple",
    ];
    list.sort_by_key(|name| natural_key(name));
    assert_eq!(
        list,
        [
            "9", "10", "a.txt", "apple", "b1.txt", "B2.txt", "b10.txt", "Zebra"
        ]
    );
}

#[test]
fn a_folder_is_listed_in_pages_folders_first_in_natural_order() {
    let (core, location, folder, _dir) = with_folder();
    for n in 1..=25 {
        std::fs::write(folder.join(format!("file{n}.txt")), vec![0_u8; n]).unwrap();
    }
    std::fs::create_dir(folder.join("zz-folder")).unwrap();
    std::fs::write(folder.join(".hidden"), b"").unwrap();

    runtime::block_on(async {
        let request = |cursor: Option<String>| ListRequest {
            cursor,
            limit: 10,
            ..ListRequest::default()
        };
        let first = core.list(location, String::new(), request(None)).await?;
        assert_eq!(first.total, 27);
        assert_eq!(first.entries.len(), 10);
        assert_eq!(first.entries[0].name, "zz-folder", "folders first");
        assert_eq!(first.entries[0].kind, EntryKind::Folder);
        assert_eq!(first.entries[1].name, ".hidden");
        assert!(first.entries[1].hidden);
        assert_eq!(first.entries[2].name, "file1.txt");
        assert_eq!(first.entries[3].name, "file2.txt", "not file10");

        let second = core
            .list(location, String::new(), request(first.next.clone()))
            .await?;
        let third = core
            .list(location, String::new(), request(second.next.clone()))
            .await?;
        assert_eq!(second.entries.len(), 10);
        assert_eq!(third.entries.len(), 7);
        assert_eq!(third.next, None);
        assert_eq!(third.entries.last().unwrap().name, "file25.txt");
        let mut all: Vec<String> = [&first, &second, &third]
            .iter()
            .flat_map(|page| page.entries.iter().map(|e| e.name.clone()))
            .collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 27, "no entry twice, none missing");

        let visible = ListRequest {
            show_hidden: false,
            limit: 1000,
            ..ListRequest::default()
        };
        let shown = core.list(location, String::new(), visible).await?;
        assert_eq!(shown.total, 26);
        assert!(!names(&shown).contains(&".hidden"));

        let largest = ListRequest {
            sort: SortKey::Size,
            descending: true,
            folders_first: false,
            limit: 2,
            ..ListRequest::default()
        };
        let big = core.list(location, String::new(), largest).await?;
        assert_eq!(names(&big), ["file25.txt", "file24.txt"]);

        let bad = ListRequest {
            cursor: Some("not-a-cursor".into()),
            ..ListRequest::default()
        };
        let refused = core.list(location, String::new(), bad).await.unwrap_err();
        assert_eq!(refused.detail().code, "files.cursor.invalid");
        Ok(())
    })
    .unwrap();
}

#[test]
fn listing_something_that_is_not_a_folder_says_which_it_is() {
    let (core, location, folder, _dir) = with_folder();
    std::fs::write(folder.join("a.txt"), b"a").unwrap();
    runtime::block_on(async {
        let file = core
            .list(location, "a.txt".into(), ListRequest::default())
            .await
            .unwrap_err();
        assert_eq!(file.kind(), ErrorKind::Conflict);
        assert_eq!(file.detail().code, "store.conflict.not_a_folder");
        let missing = core
            .list(location, "nowhere".into(), ListRequest::default())
            .await
            .unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        let unknown = core
            .list(9999, String::new(), ListRequest::default())
            .await
            .unwrap_err();
        assert_eq!(unknown.kind(), ErrorKind::NotFound);
        assert_eq!(unknown.detail().code, "db.not-found");
        let escape = core.stat(location, "../outside".into()).await.unwrap_err();
        assert_eq!(escape.kind(), ErrorKind::Unsupported);
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_root_is_a_folder_and_small_reads_and_writes_are_small() {
    let (core, location, folder, _dir) = with_folder();
    runtime::block_on(async {
        let root = core.stat(location, String::new()).await?;
        assert_eq!(root.kind, EntryKind::Folder);
        assert_eq!(root.path, "");
        // Slashes at the ends are forgiven.
        assert_eq!(
            core.stat(location, "/".into()).await?.kind,
            EntryKind::Folder
        );

        let written = core
            .write_small(
                location,
                "/notes/today.md".into(),
                b"# Today".to_vec(),
                false,
            )
            .await?;
        assert_eq!(written.path, "notes/today.md");
        assert_eq!(
            std::fs::read(folder.join("notes/today.md")).unwrap(),
            b"# Today"
        );
        let replaced = core
            .write_small(location, "notes/today.md".into(), b"# Later".to_vec(), true)
            .await?;
        assert_eq!(replaced.size, Some(7));
        assert_eq!(
            core.read_range(location, "notes/today.md".into(), 2, 5)
                .await?,
            b"Later"
        );
        // Past the end is not an error: there is just nothing there.
        assert!(
            core.read_range(location, "notes/today.md".into(), 99, 5)
                .await?
                .is_empty()
        );

        let too_much = core
            .read_range(location, "notes/today.md".into(), 0, SMALL_LIMIT + 1)
            .await
            .unwrap_err();
        assert_eq!(too_much.detail().code, "files.read.too-large");
        let too_big = core
            .write_small(
                location,
                "big".into(),
                vec![0; SMALL_LIMIT as usize + 1],
                true,
            )
            .await
            .unwrap_err();
        assert_eq!(too_big.detail().code, "files.write.too-large");
        Ok(())
    })
    .unwrap();
}

#[test]
fn folders_are_made_renamed_and_deleted() {
    let (core, location, folder, _dir) = with_folder();
    runtime::block_on(async {
        let made = core.create_folder(location, "a/b/c".into()).await?;
        assert_eq!(made.kind, EntryKind::Folder);
        assert!(folder.join("a/b/c").is_dir());
        core.create_folder(location, "a/b/c".into()).await?;
        core.write_small(location, "a/b/c/f.txt".into(), b"f".to_vec(), false)
            .await?;

        let moved = core.rename(location, "a/b".into(), "moved".into()).await?;
        assert_eq!(moved.path, "moved");
        assert!(folder.join("moved/c/f.txt").is_file());
        let taken = core
            .rename(location, "a".into(), "moved".into())
            .await
            .unwrap_err();
        assert_eq!(taken.detail().code, "store.conflict.already_exists");

        let not_empty = core
            .delete(location, "moved".into(), false)?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(not_empty.kind(), ErrorKind::Conflict);
        assert_eq!(not_empty.detail().code, "store.conflict.folder_not_empty");
        assert!(
            folder.join("moved/c/f.txt").is_file(),
            "nothing was deleted"
        );

        let report = core.delete(location, "moved".into(), true)?.wait().await?;
        assert_eq!((report.files, report.folders, report.bytes), (1, 2, 1));
        assert!(!folder.join("moved").exists());

        let root = core
            .delete(location, String::new(), true)?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(root.detail().code, "files.delete.root");
        let gone = core
            .delete(location, "moved".into(), true)?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(gone.kind(), ErrorKind::NotFound);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_file_goes_up_and_comes_down_whole_with_its_time_and_progress() {
    let (core, location, sim, dir) = with_sim();
    let recorder = Arc::new(Recorder::default());
    let source = dir.path().join("movie.bin");
    let content: Vec<u8> = (0..700_000_u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&source, &content).unwrap();
    let stamp = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    std::fs::File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let back = dir.path().join("down/movie.bin");

    let (up, down, up_id) = runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        let upload = core.upload(
            source.to_string_lossy().into_owned(),
            location,
            "media/movie.bin".into(),
            false,
        )?;
        let up = upload.wait().await?;
        let entry = core.stat(location, "media/movie.bin".into()).await?;
        assert_eq!(entry.size, Some(700_000));
        assert_eq!(
            entry.modified_ms,
            Some(1_700_000_000_000),
            "the time went with it"
        );

        let clash = core
            .upload(
                source.to_string_lossy().into_owned(),
                location,
                "media/movie.bin".into(),
                false,
            )?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(clash.kind(), ErrorKind::Conflict);
        assert_eq!(clash.detail().code, "files.exists");

        let down = core
            .download(
                location,
                "media/movie.bin".into(),
                back.to_string_lossy().into_owned(),
                false,
            )?
            .wait()
            .await?;
        let again = core
            .download(
                location,
                "media/movie.bin".into(),
                back.to_string_lossy().into_owned(),
                false,
            )?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(again.detail().code, "files.exists");
        core.download(
            location,
            "media/movie.bin".into(),
            back.to_string_lossy().into_owned(),
            true,
        )?
        .wait()
        .await?;
        core.stop().await;
        Ok((up, down, upload.id()))
    })
    .unwrap();

    assert_eq!((up.files, up.bytes), (1, 700_000));
    assert_eq!((down.files, down.bytes), (1, 700_000));
    assert_eq!(
        sim.get(&RelPath::new("media/movie.bin").unwrap()).unwrap(),
        content
    );
    assert_eq!(std::fs::read(&back).unwrap(), content);
    assert_eq!(std::fs::metadata(&back).unwrap().modified().unwrap(), stamp);
    let leftovers: Vec<_> = std::fs::read_dir(back.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "no partial file is left: {leftovers:?}");

    let progress: Vec<FileProgress> = recorder
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::FileProgress { job, progress } if job == up_id => Some(progress),
            _ => None,
        })
        .collect();
    let last = progress.last().expect("the upload reported progress");
    assert_eq!(last.bytes_done, 700_000);
    assert_eq!(last.bytes_total, Some(700_000));
    assert_eq!((last.files_done, last.files_total), (1, Some(1)));
    assert!(
        progress
            .windows(2)
            .all(|pair| pair[0].bytes_done <= pair[1].bytes_done)
    );
}

#[test]
fn a_missing_source_and_a_missing_file_are_not_found() {
    let (core, location, _sim, dir) = with_sim();
    let nowhere = dir
        .path()
        .join("nowhere.bin")
        .to_string_lossy()
        .into_owned();
    runtime::block_on(async {
        let up = core
            .upload(nowhere.clone(), location, "a".into(), false)?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(up.kind(), ErrorKind::NotFound);
        assert_eq!(up.detail().code, "files.upload.source");
        let down = core
            .download(location, "missing".into(), nowhere.clone(), false)?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(down.kind(), ErrorKind::NotFound);
        assert!(!Path::new(&nowhere).exists());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_cancelled_download_stops_and_leaves_nothing_behind() {
    let (core, location, sim, dir) = with_sim();
    sim.put(
        &RelPath::new("big.bin").unwrap(),
        vec![1_u8; 4 * 1024 * 1024],
    )
    .unwrap();
    sim.set_chunk_size(1024);
    // Latency is per call, not per chunk: a short one let a fast machine
    // finish the whole download before the cancel (seen on the Linux runner,
    // 148 ms). A long one keeps the job inside its first calls when it lands.
    sim.set_latency(Duration::from_secs(1));
    let target = dir.path().join("out/big.bin");
    let error = runtime::block_on(async {
        let job = core.download(
            location,
            "big.bin".into(),
            target.to_string_lossy().into_owned(),
            false,
        )?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        job.cancel();
        assert!(job.is_cancelled());
        Ok(job.wait().await.unwrap_err())
    })
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::Cancelled);
    assert!(!target.exists());
    if let Ok(left) = std::fs::read_dir(target.parent().unwrap()) {
        assert_eq!(left.count(), 0, "the partial file was removed");
    }
}

#[test]
fn a_folder_is_not_copied_into_itself_and_links_are_reported() {
    let (core, location, sim, _dir) = with_sim();
    sim.put(&RelPath::new("a/one.txt").unwrap(), "1").unwrap();
    sim.add_link(&RelPath::new("a/link").unwrap()).unwrap();
    runtime::block_on(async {
        let into_itself = core
            .copy(location, "a".into(), location, "a/b".into(), false)?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(into_itself.detail().code, "files.copy.into-itself");

        let report = core
            .copy(location, "a".into(), location, "copy".into(), false)?
            .wait()
            .await?;
        assert_eq!(report.files, 1);
        assert_eq!(
            report.skipped,
            [SkippedEntry {
                path: "a/link".into(),
                reason: "link".into()
            }]
        );
        assert_eq!(
            core.read_range(location, "copy/one.txt".into(), 0, 9)
                .await?,
            b"1"
        );

        // A single file that is already there is the caller's answer.
        let clash = core
            .copy(
                location,
                "a/one.txt".into(),
                location,
                "copy/one.txt".into(),
                false,
            )?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(clash.detail().code, "files.exists");
        core.copy(
            location,
            "a/one.txt".into(),
            location,
            "copy/one.txt".into(),
            true,
        )?
        .wait()
        .await?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_stopped_core_starts_no_file_job() {
    let (core, location, _sim, _dir) = with_sim();
    runtime::block_on(async {
        core.stop().await;
        Ok(())
    })
    .unwrap();
    let refused = core.delete(location, "a".into(), false).unwrap_err();
    assert_eq!(refused.detail().code, "core.stopped");
    let listed = runtime::block_on(core.list(location, String::new(), ListRequest::default()));
    assert_eq!(listed.unwrap_err().detail().code, "core.stopped");
}

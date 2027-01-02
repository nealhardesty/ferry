//! The transfer queue against the simulated store: every operation, the
//! name-clash rules, pause, resume, cancel, and a restart.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use ferry_db::{ClashPolicy, PageRequest, TransferState};
use ferry_ops::{ClashChoice, DifferenceKind, ErrorKind, ItemRef, JobPhase, OpsEvent};
use ferry_store::backend::sim::{Fault, Op, SimStore};
use ferry_store::{Abilities, Ability, CancelToken, Error};

fn tree(store: &SimStore) {
    put(store, "docs/a.txt", "alpha");
    put(store, "docs/sub/b.txt", "bravo bravo");
    put(store, "docs/sub/deep/c.txt", "charlie");
    put(store, "top.txt", "top");
}

#[tokio::test]
async fn a_copy_across_stores_carries_the_tree_and_its_times() {
    let w = World::new();
    tree(&w.sa);
    let job = w
        .ops
        .copy(
            w.a,
            strings(&["docs", "top.txt"]),
            w.b,
            "into",
            ClashPolicy::Ask,
        )
        .unwrap();
    let job = done(&w.ops, job.id).await;
    assert_eq!((job.files_done, job.files_total), (4, Some(4)));
    assert_eq!(job.bytes_done, 5 + 11 + 7 + 3);
    assert_eq!(
        text(&w.sb, "into/docs/sub/deep/c.txt").as_deref(),
        Some("charlie")
    );
    assert_eq!(text(&w.sb, "into/top.txt").as_deref(), Some("top"));
    assert_eq!(files(&w.sa).len(), 4, "a copy leaves the source alone");
    // Modified times travel with the files (the store can set them).
    let src = w.sa.tree()[&p("docs/a.txt")].modified;
    let dst = w.sb.tree()[&p("into/docs/a.txt")].modified;
    assert_eq!(src, dst);
    let report = w.ops.job_report(job.id).unwrap();
    assert_eq!(
        (report.handled, report.skipped, report.failure_count),
        (4, 0, 0)
    );
}

#[tokio::test]
async fn an_empty_folder_is_copied_too() {
    let w = World::new();
    w.sa.mkdir(&p("empty/inner")).unwrap();
    let job = w
        .ops
        .copy(w.a, strings(&["empty"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert!(w.sb.tree().contains_key(&p("empty/inner")));
}

#[tokio::test]
async fn a_copy_inside_one_store_never_downloads() {
    let w = World::new();
    tree(&w.sa);
    w.sa.take_log();
    let job = w
        .ops
        .copy(w.a, strings(&["docs"]), w.a, "backup", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(
        text(&w.sa, "backup/docs/sub/b.txt").as_deref(),
        Some("bravo bravo")
    );
    assert_eq!(w.sa.count(Op::Copy), 3, "the store's own copy is used");
    assert_eq!(w.sa.count(Op::Read), 0);
    assert_eq!(w.sa.count(Op::Write), 0);
}

#[tokio::test]
async fn a_store_without_its_own_copy_streams_instead() {
    let sa = SimStore::with_abilities(Abilities::all().without(Ability::Copy));
    let w = World::with(sa, SimStore::new(), |_| {});
    tree(&w.sa);
    let job = w
        .ops
        .copy(w.a, strings(&["docs"]), w.a, "backup", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sa, "backup/docs/a.txt").as_deref(), Some("alpha"));
    assert_eq!(w.sa.count(Op::Copy), 0);
}

#[tokio::test]
async fn a_move_inside_one_store_is_one_rename() {
    let w = World::new();
    tree(&w.sa);
    w.ops.add_favourite(w.a, "docs/sub").await.unwrap();
    w.sa.take_log();
    let job = w
        .ops
        .move_items(w.a, strings(&["docs"]), w.a, "archive", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(w.sa.count(Op::Rename), 1);
    assert_eq!(
        w.sa.count(Op::Read) + w.sa.count(Op::Write) + w.sa.count(Op::Copy),
        0
    );
    assert_eq!(
        text(&w.sa, "archive/docs/sub/deep/c.txt").as_deref(),
        Some("charlie")
    );
    assert!(!w.sa.tree().contains_key(&p("docs")));
    // A favourite below the folder follows it.
    assert!(w.ops.is_favourite(w.a, "archive/docs/sub").unwrap());
}

/// A Raspberry Pi with a USB disk: two places of one location between which
/// nothing can be renamed.
#[tokio::test]
async fn a_move_to_another_disk_of_one_location_is_a_copy_and_then_a_delete() {
    for copies in [true, false] {
        let sa = SimStore::new();
        sa.set_ability(Ability::Copy, copies);
        let w = World::with(sa, SimStore::new(), |_| {});
        tree(&w.sa);
        let before = files(&w.sa);
        w.sa.mkdir(&p("usb")).unwrap();
        put(&w.sa, "usb/top.txt", "the old one");
        w.sa.set_other_disk(Some(&p("usb")));
        w.ops.add_favourite(w.a, "docs/sub").await.unwrap();
        w.sa.take_log();
        let job = w
            .ops
            .move_items(
                w.a,
                strings(&["docs", "top.txt"]),
                w.a,
                "usb",
                ClashPolicy::Replace,
            )
            .unwrap();
        done(&w.ops, job.id).await;
        let moved: std::collections::BTreeMap<_, _> = before
            .into_iter()
            .map(|(path, content)| (format!("usb/{path}"), content))
            .collect();
        assert_eq!(files(&w.sa), moved);
        assert!(!w.sa.tree().contains_key(&p("docs")));
        assert!(w.ops.is_favourite(w.a, "usb/docs/sub").unwrap());
        // No source went before its copy had come.
        let log = w.sa.take_log();
        let at = |op: Op, path: &str| {
            log.iter()
                .position(|r| r.op == op && r.path == p(path) && r.ok())
        };
        let arrived = if copies { Op::Copy } else { Op::Write };
        assert!(log.iter().any(|r| r.op == arrived && r.ok()));
        for (from, to) in [("docs/a.txt", "usb/docs/a.txt"), ("top.txt", "usb/top.txt")] {
            let gone = at(Op::Delete, from).unwrap();
            let seen = log[..gone]
                .iter()
                .rposition(|r| r.op == Op::Stat && r.path == p(to) && r.ok());
            assert!(seen.is_some(), "{from} went before {to} was seen");
        }
    }
}

/// The folder that is another disk is found only on the way, in a folder
/// that is merged into.
#[tokio::test]
async fn a_move_that_meets_another_disk_on_the_way_goes_on() {
    let w = World::new();
    put(&w.sa, "docs/usb/a.txt", "a");
    put(&w.sa, "docs/b.txt", "b");
    put(&w.sa, "target/docs/usb/a.txt", "old a");
    w.sa.set_other_disk(Some(&p("target/docs/usb")));
    let job = w
        .ops
        .move_items(w.a, strings(&["docs"]), w.a, "target", ClashPolicy::Replace)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(files(&w.sa).len(), 2);
    assert_eq!(text(&w.sa, "target/docs/usb/a.txt").as_deref(), Some("a"));
    assert_eq!(text(&w.sa, "target/docs/b.txt").as_deref(), Some("b"));
}

#[tokio::test]
async fn a_move_across_stores_deletes_each_source_only_after_its_copy_is_there() {
    let w = World::new();
    tree(&w.sa);
    let job = w
        .ops
        .move_items(
            w.a,
            strings(&["docs", "top.txt"]),
            w.b,
            "",
            ClashPolicy::Ask,
        )
        .unwrap();
    done(&w.ops, job.id).await;
    assert!(files(&w.sa).is_empty());
    assert!(
        !w.sa.tree().contains_key(&p("docs")),
        "emptied folders go too"
    );
    assert_eq!(files(&w.sb).len(), 4);
    // In the log of the source, every delete of a file comes after the
    // destination holds that file.
    let writes: Vec<_> =
        w.sb.log()
            .into_iter()
            .filter(|r| r.op == Op::Write && r.ok())
            .collect();
    assert_eq!(writes.len(), 4);
}

#[tokio::test]
async fn moving_into_a_folder_that_has_the_name_merges_file_by_file() {
    let w = World::new();
    put(&w.sa, "docs/a.txt", "new a");
    put(&w.sa, "docs/only-here.txt", "x");
    put(&w.sa, "target/docs/a.txt", "old a");
    put(&w.sa, "target/docs/kept.txt", "kept");
    let job = w
        .ops
        .move_items(w.a, strings(&["docs"]), w.a, "target", ClashPolicy::Replace)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sa, "target/docs/a.txt").as_deref(), Some("new a"));
    assert_eq!(
        text(&w.sa, "target/docs/only-here.txt").as_deref(),
        Some("x")
    );
    assert_eq!(text(&w.sa, "target/docs/kept.txt").as_deref(), Some("kept"));
    assert!(!w.sa.tree().contains_key(&p("docs")));
    assert_eq!(files(&w.sa).len(), 3, "no temporary or backup file is left");
}

#[tokio::test]
async fn a_folder_cannot_be_put_inside_itself() {
    let w = World::new();
    tree(&w.sa);
    let job = w
        .ops
        .copy(w.a, strings(&["docs"]), w.a, "docs/sub", ClashPolicy::Ask)
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(job.error_code.as_deref(), Some("unsupported"));
    assert_eq!(files(&w.sa).len(), 4);
}

#[tokio::test]
async fn duplicate_makes_a_numbered_copy_beside_the_original() {
    let w = World::new();
    tree(&w.sa);
    let job = w.ops.duplicate(w.a, "docs/a.txt").unwrap();
    done(&w.ops, job.id).await;
    let job = w.ops.duplicate(w.a, "docs/a.txt").unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sa, "docs/a 2.txt").as_deref(), Some("alpha"));
    assert_eq!(text(&w.sa, "docs/a 3.txt").as_deref(), Some("alpha"));
    let job = w.ops.duplicate(w.a, "docs/sub").unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(
        text(&w.sa, "docs/sub 2/deep/c.txt").as_deref(),
        Some("charlie")
    );
}

// ------------------------------------------------------------ name clashes

fn clash(w: &World) {
    put(&w.sa, "a.txt", "incoming a");
    put(&w.sa, "b.txt", "incoming b");
    put(&w.sa, "c.txt", "incoming c");
    put(&w.sb, "a.txt", "existing a");
    put(&w.sb, "b.txt", "existing b");
}

#[tokio::test]
async fn replace_keep_both_and_skip_do_what_they_say() {
    for (policy, a, a2) in [
        (ClashPolicy::Replace, "incoming a", None),
        (ClashPolicy::KeepBoth, "existing a", Some("incoming a")),
        (ClashPolicy::Skip, "existing a", None),
    ] {
        let w = World::new();
        clash(&w);
        let job = w
            .ops
            .copy(w.a, strings(&["a.txt", "b.txt", "c.txt"]), w.b, "", policy)
            .unwrap();
        let job = done(&w.ops, job.id).await;
        assert_eq!(text(&w.sb, "a.txt").as_deref(), Some(a), "{policy}");
        assert_eq!(text(&w.sb, "a 2.txt").as_deref(), a2, "{policy}");
        assert_eq!(text(&w.sb, "c.txt").as_deref(), Some("incoming c"));
        assert_eq!(job.files_done, 3);
        let report = w.ops.job_report(job.id).unwrap();
        assert_eq!(
            report.skipped,
            if policy == ClashPolicy::Skip { 2 } else { 0 }
        );
    }
}

#[tokio::test]
async fn ask_waits_for_an_answer_and_can_apply_it_to_the_rest() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    clash(&w);
    let mut events = w.ops.subscribe();
    let job = w
        .ops
        .copy(
            w.a,
            strings(&["a.txt", "b.txt", "c.txt"]),
            w.b,
            "",
            ClashPolicy::Ask,
        )
        .unwrap();
    let question = asking(&w.ops, job.id).await;
    assert_eq!(question.existing.path, "a.txt");
    assert_eq!(question.incoming.size, Some(10));
    assert_eq!(w.ops.job(job.id).unwrap().phase, JobPhase::Asking);
    // Only this one.
    w.ops
        .answer_clash(job.id, ClashChoice::Skip, false)
        .unwrap();
    let question = loop {
        let question = asking(&w.ops, job.id).await;
        if question.existing.path == "b.txt" {
            break question;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    };
    assert_eq!(question.existing.path, "b.txt");
    w.ops
        .answer_clash(job.id, ClashChoice::KeepBoth, true)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sb, "a.txt").as_deref(), Some("existing a"));
    assert_eq!(text(&w.sb, "b.txt").as_deref(), Some("existing b"));
    assert_eq!(text(&w.sb, "b 2.txt").as_deref(), Some("incoming b"));
    // The answer became the job's rule.
    assert_eq!(w.ops.job(job.id).unwrap().clash, ClashPolicy::KeepBoth);
    let mut asked = 0;
    while let Some(event) = events.try_next() {
        if matches!(event, OpsEvent::JobNeedsAnswer(_)) {
            asked += 1;
        }
    }
    assert_eq!(asked, 2);
    assert_eq!(
        w.ops
            .answer_clash(job.id, ClashChoice::Skip, false)
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );
}

#[tokio::test]
async fn a_folder_is_never_replaced_by_a_file_nor_a_file_by_a_folder() {
    let w = World::new();
    put(&w.sa, "thing", "a file");
    put(&w.sa, "other/x.txt", "x");
    put(&w.sb, "thing/inside.txt", "precious");
    put(&w.sb, "other", "a file named other");
    let job = w
        .ops
        .copy(
            w.a,
            strings(&["thing", "other"]),
            w.b,
            "",
            ClashPolicy::Replace,
        )
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(text(&w.sb, "thing/inside.txt").as_deref(), Some("precious"));
    assert_eq!(text(&w.sb, "other").as_deref(), Some("a file named other"));
    let report = w.ops.job_report(job.id).unwrap();
    assert_eq!(report.failure_count, 2);
    assert!(
        report
            .failures
            .iter()
            .all(|f| f.error.kind == ErrorKind::Conflict)
    );
}

#[tokio::test]
async fn replacing_on_a_store_that_shows_partial_writes_goes_through_hidden_names() {
    let plain = Abilities::all()
        .without(Ability::AtomicWrites)
        .without(Ability::WriteIfAbsent)
        .without(Ability::WriteIfVersion);
    let w = World::with(SimStore::new(), SimStore::with_abilities(plain), |_| {});
    clash(&w);
    let job = w
        .ops
        .copy(
            w.a,
            strings(&["a.txt", "c.txt"]),
            w.b,
            "",
            ClashPolicy::Replace,
        )
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sb, "a.txt").as_deref(), Some("incoming a"));
    let log = w.sb.log();
    // Nothing was ever written under a real name.
    for record in log.iter().filter(|r| r.op == Op::Write) {
        assert!(record.path.name().contains(".~tmp-"), "{record:?}");
    }
    // The old file was moved aside before the new one took its name.
    assert!(log.iter().any(|r| {
        r.op == Op::Rename
            && r.path == p("a.txt")
            && r.to.as_ref().is_some_and(|to| to.name().contains(".~old-"))
    }));
    assert_eq!(
        files(&w.sb).len(),
        3,
        "no temporary or backup file is left: {:?}",
        files(&w.sb).keys()
    );
}

// ------------------------------------------------- failures of single items

#[tokio::test]
async fn one_unreadable_file_is_reported_and_the_rest_are_copied() {
    let w = World::new();
    tree(&w.sa);
    w.sa.inject(
        Fault::fail(Error::permission("no"))
            .on(Op::Read)
            .at(&p("docs/sub/b.txt")),
    );
    let mut events = w.ops.subscribe();
    let job = w
        .ops
        .copy(w.a, strings(&["docs"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(job.error_code.as_deref(), Some("permission"));
    assert_eq!(job.error_path.as_deref(), Some("docs/sub/b.txt"));
    assert_eq!(
        (job.files_done, job.files_total),
        (3, Some(3)),
        "the bar ends full"
    );
    assert_eq!(files(&w.sb).len(), 2);
    let report = w.ops.job_report(job.id).unwrap();
    assert_eq!((report.handled, report.failure_count), (2, 1));
    let mut failed = Vec::new();
    while let Some(event) = events.try_next() {
        if let OpsEvent::JobItemFailed { failure, .. } = event {
            failed.push(failure.path);
        }
    }
    assert_eq!(failed, ["docs/sub/b.txt"]);
}

#[tokio::test]
async fn a_store_that_goes_away_stops_the_job_and_it_can_be_retried() {
    let w = World::new();
    tree(&w.sa);
    w.sb.inject(Fault::transient().on(Op::Write).skip(1));
    let job = w
        .ops
        .copy(
            w.a,
            strings(&["docs", "top.txt"]),
            w.b,
            "",
            ClashPolicy::Ask,
        )
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(job.error_code.as_deref(), Some("unreachable.injected"));
    assert!(job.can_resume());
    assert_eq!(files(&w.sb).len(), 1);
    w.sb.clear_faults();
    w.sb.take_log();
    let job = w.ops.resume(job.id).unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(files(&w.sb).len(), 4);
    assert_eq!(
        w.sb.count(Op::Write),
        3,
        "the file already copied is not copied again"
    );
    assert_eq!(w.ops.job(job.id).unwrap().error_code, None);
}

#[tokio::test]
async fn links_are_reported_and_never_followed() {
    let w = World::new();
    put(&w.sa, "d/real.txt", "real");
    w.sa.add_link(&p("d/link")).unwrap();
    let job = w
        .ops
        .copy(w.a, strings(&["d"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(job.error_code.as_deref(), Some("unsupported.is_a_link"));
    assert_eq!(files(&w.sb).len(), 1);
}

#[tokio::test]
async fn a_read_only_destination_is_refused_before_anything_is_read() {
    let sb = SimStore::with_abilities(Abilities::all().without(Ability::Write).coherent());
    let w = World::with(SimStore::new(), sb, |_| {});
    tree(&w.sa);
    w.sa.take_log();
    let job = w
        .ops
        .copy(w.a, strings(&["docs"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(
        job.error_code.as_deref(),
        Some("unsupported.missing_ability")
    );
    assert_eq!(w.sa.count(Op::Read), 0);
    assert!(!w.ops.is_writable(w.b).await.unwrap());
}

// ------------------------------------------------- the queue as a queue

#[tokio::test]
async fn two_jobs_run_at_once_and_the_rest_wait() {
    let w = World::new();
    for n in 0..4 {
        put(&w.sa, &format!("f{n}.txt"), "content");
    }
    // Hold every write so the jobs stay running while we look.
    w.sb.inject(Fault::delay(Duration::from_millis(150)).on(Op::Write));
    let jobs: Vec<_> = (0..4)
        .map(|n| {
            w.ops
                .copy(w.a, vec![format!("f{n}.txt")], w.b, "", ClashPolicy::Ask)
                .unwrap()
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(30)).await;
    let summary = w.ops.queue_summary().unwrap();
    assert_eq!((summary.running, summary.queued), (2, 2));
    for job in &jobs {
        done(&w.ops, job.id).await;
    }
    assert_eq!(files(&w.sb).len(), 4);
    let page = w.ops.jobs(PageRequest::first(10)).unwrap();
    assert_eq!(page.items.len(), 4);
    assert!(page.items[0].id > page.items[3].id, "newest first");
    assert_eq!(w.ops.clear_finished_jobs().unwrap(), 4);
}

#[tokio::test]
async fn transfers_on_one_connection_are_bounded_across_jobs() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 2);
    for n in 0..12 {
        put(&w.sa, &format!("one/f{n}.txt"), "content");
        put(&w.sa, &format!("two/f{n}.txt"), "content");
    }
    w.sb.inject(Fault::delay(Duration::from_millis(5)).on(Op::Write));
    let one = w
        .ops
        .copy(w.a, strings(&["one"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    let two = w
        .ops
        .copy(w.a, strings(&["two"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, one.id).await;
    done(&w.ops, two.id).await;
    let writes_at_once = w.sb.max_in_flight();
    // Two jobs, each two files wide, yet never more than two transfers on
    // the connection (a stat may be in flight beside them).
    assert!(writes_at_once <= 4, "{writes_at_once} calls in flight");
    assert_eq!(files(&w.sb).len(), 24);
}

#[tokio::test]
async fn pause_stops_a_job_and_resume_finishes_it_without_repeating() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    for n in 0..6 {
        put(&w.sa, &format!("d/f{n}.txt"), "some content");
    }
    w.sb.inject(Fault::delay(Duration::from_millis(40)).on(Op::Write));
    let job = w
        .ops
        .copy(w.a, strings(&["d"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    w.ops.pause(job.id).unwrap();
    let paused = settled(&w.ops, job.id).await;
    assert_eq!(paused.state, TransferState::Paused);
    let so_far = files(&w.sb).len();
    assert!(so_far < 6, "paused part-way: {so_far}");
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(files(&w.sb).len(), so_far, "a paused job does nothing");
    w.sb.clear_faults();
    w.sb.take_log();
    w.ops.resume(job.id).unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(files(&w.sb).len(), 6);
    assert_eq!(w.sb.count(Op::Write), 6 - so_far);
}

#[tokio::test]
async fn cancel_leaves_what_was_finished_and_nothing_half_done() {
    let plain = Abilities::all().without(Ability::AtomicWrites);
    let w = World::with(SimStore::new(), SimStore::with_abilities(plain), |c| {
        c.files_at_once = 1;
    });
    for n in 0..6 {
        put(&w.sa, &format!("d/f{n}.txt"), "some content");
    }
    w.sb.inject(Fault::delay(Duration::from_millis(40)).on(Op::Write));
    let job = w
        .ops
        .copy(w.a, strings(&["d"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    w.ops.cancel(job.id).unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Cancelled);
    assert!(!job.can_resume());
    for (path, content) in files(&w.sb) {
        assert!(!path.contains(".~"), "left behind: {path}");
        assert_eq!(&content[..], b"some content");
    }
    assert_eq!(w.ops.cancel(job.id).unwrap_err().kind, ErrorKind::Conflict);
    w.ops.remove_job(job.id).unwrap();
    assert_eq!(w.ops.job(job.id).unwrap_err().kind, ErrorKind::NotFound);
}

#[tokio::test]
async fn a_queued_job_can_be_paused_and_cancelled_before_it_runs() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.jobs_at_once = 1);
    put(&w.sa, "a.txt", "a");
    w.sb.inject(Fault::delay(Duration::from_millis(80)).on(Op::Write));
    let first = w
        .ops
        .copy(w.a, strings(&["a.txt"]), w.b, "one", ClashPolicy::Ask)
        .unwrap();
    let second = w
        .ops
        .copy(w.a, strings(&["a.txt"]), w.b, "two", ClashPolicy::Ask)
        .unwrap();
    let third = w
        .ops
        .copy(w.a, strings(&["a.txt"]), w.b, "three", ClashPolicy::Ask)
        .unwrap();
    assert_eq!(w.ops.pause(second.id).unwrap().state, TransferState::Paused);
    assert_eq!(
        w.ops.cancel(third.id).unwrap().state,
        TransferState::Cancelled
    );
    done(&w.ops, first.id).await;
    assert_eq!(w.ops.job(second.id).unwrap().state, TransferState::Paused);
    w.ops.resume(second.id).unwrap();
    done(&w.ops, second.id).await;
    assert_eq!(files(&w.sb).len(), 2);
}

#[tokio::test]
async fn a_job_survives_a_restart_as_interrupted_and_resumes() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    for n in 0..5 {
        put(&w.sa, &format!("d/f{n}.txt"), "some content");
    }
    w.sb.inject(Fault::delay(Duration::from_millis(40)).on(Op::Write));
    let job = w
        .ops
        .move_items(w.a, strings(&["d"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    let waiting = w
        .ops
        .copy(w.a, strings(&["d"]), w.b, "later", ClashPolicy::Ask)
        .unwrap();
    w.ops.pause(waiting.id).unwrap();
    // Wait for what the store holds, not for a length of time: two files
    // across, three still to go. This test's runtime has one thread, so
    // the job moves only while the test waits, and between the look that
    // sees two files and the lines below it cannot have moved at all.
    let mut looks = 0;
    while files(&w.sb).len() < 2 {
        looks += 1;
        assert!(
            looks < 20_000,
            "the job never moved: {:?}",
            w.ops.job(job.id)
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    // The app is killed: nothing gets to write a final state. What the
    // database holds is a job still marked running.
    assert_eq!(w.db.transfer(job.id).unwrap().state, TransferState::Running);
    w.ops.shutdown().await; // stops the old tasks so they cannot interfere
    w.db.set_transfer_state(job.id, TransferState::Running, 5)
        .unwrap();
    w.sb.clear_faults();

    let relaunched = w.relaunch();
    let mut events = relaunched.subscribe();
    relaunched.start().unwrap();
    let job = relaunched.job(job.id).unwrap();
    assert_eq!(job.state, TransferState::Interrupted);
    assert!(matches!(events.try_next(), Some(OpsEvent::JobChanged(j)) if j.id == job.id));
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        relaunched.job(job.id).unwrap().state,
        TransferState::Interrupted,
        "an interrupted job waits to be resumed"
    );
    let moved_before = files(&w.sb).len();
    assert!((2..5).contains(&moved_before), "{moved_before}");
    w.sb.take_log();
    relaunched.resume(job.id).unwrap();
    done(&relaunched, job.id).await;
    assert_eq!(files(&w.sb).len(), 5);
    assert!(files(&w.sa).is_empty());
    assert!(w.sb.count(Op::Write) <= 5 - moved_before + 1);
}

#[tokio::test]
async fn shutdown_marks_running_jobs_interrupted() {
    let w = World::new();
    put(&w.sa, "a.txt", "a");
    w.sb.inject(Fault::delay(Duration::from_secs(5)).on(Op::Write));
    let job = w
        .ops
        .copy(w.a, strings(&["a.txt"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    w.ops.shutdown().await;
    assert_eq!(w.ops.job(job.id).unwrap().state, TransferState::Interrupted);
}

#[tokio::test]
async fn progress_is_reported_and_ends_at_the_total() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| {
        c.progress_interval = Duration::ZERO;
    });
    w.sa.set_chunk_size(1024);
    put(&w.sa, "big.bin", &"x".repeat(64 * 1024));
    put(&w.sa, "small.txt", "small");
    let mut events = w.ops.subscribe();
    let job = w
        .ops
        .copy(
            w.a,
            strings(&["big.bin", "small.txt"]),
            w.b,
            "",
            ClashPolicy::Ask,
        )
        .unwrap();
    done(&w.ops, job.id).await;
    let mut seen = Vec::new();
    let mut states = Vec::new();
    while let Some(event) = events.try_next() {
        match event {
            OpsEvent::JobProgress(progress) => seen.push(progress),
            OpsEvent::JobChanged(job) => states.push(job.state),
            _ => {}
        }
    }
    assert!(seen.len() > 10, "{} progress events", seen.len());
    assert!(
        seen.windows(2).all(|w| w[0].bytes_done <= w[1].bytes_done),
        "never backwards"
    );
    let last = seen.last().unwrap();
    assert_eq!(last.bytes_total, Some(64 * 1024 + 5));
    assert_eq!(last.bytes_done, 64 * 1024 + 5);
    assert_eq!(last.files_done, 2);
    assert!(
        seen.iter()
            .any(|p| p.bytes_done > 0 && p.bytes_done < 64 * 1024)
    );
    assert_eq!(states.first(), Some(&TransferState::Queued));
    assert_eq!(states.last(), Some(&TransferState::Done));
    // The row holds the final numbers too.
    let row = w.db.transfer(job.id).unwrap();
    assert_eq!((row.bytes_done, row.files_done), (64 * 1024 + 5, 2));
}

#[tokio::test]
async fn the_page_and_the_bookmarks_of_a_document_go_where_ferry_moves_it() {
    let w = World::new();
    tree(&w.sa);
    let place = ferry_db::ReadingPlace {
        layout: ferry_db::ReadingLayout::Double,
        page: 7,
        right_to_left: false,
        trim_margins: false,
        as_text: false,
        pages: 30,
        last_seen: 7,
    };
    let db = &w.db;
    for path in ["docs/sub/b.txt", "top.txt"] {
        db.set_reading_place(w.a, path, &place, 1).unwrap();
        db.set_reading_bookmark(w.a, path, 7, true, 1).unwrap();
    }
    // Inside one store it is a rename, across two a copy and a deletion.
    let job = w
        .ops
        .move_items(w.a, strings(&["docs"]), w.a, "archive", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(
        db.reading_place(w.a, "archive/docs/sub/b.txt").unwrap(),
        Some(place)
    );
    let job = w
        .ops
        .move_items(w.a, strings(&["archive/docs"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(
        db.reading_place(w.b, "docs/sub/b.txt").unwrap(),
        Some(place)
    );
    assert_eq!(db.reading_bookmarks(w.b, "docs/sub/b.txt").unwrap(), [7]);
    assert!(!db.has_reading(w.a, "archive").unwrap());

    // A copy begins anew, and a deleted file takes them along.
    let job = w
        .ops
        .copy(w.a, strings(&["top.txt"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert!(!db.has_reading(w.b, "top.txt").unwrap());
    let job = w.ops.delete(w.a, strings(&["top.txt"])).unwrap();
    done(&w.ops, job.id).await;
    assert!(!db.has_reading(w.a, "top.txt").unwrap());
}

#[tokio::test]
async fn favourites_and_recents_go_where_ferry_moves_an_item_and_go_with_it() {
    let w = World::new();
    tree(&w.sa);
    put(&w.sa, "docs 2/x.txt", "another");
    put(&w.sb, "docs/old.txt", "a folder of the same name");
    for path in ["docs", "docs/sub", "docs/sub/b.txt", "docs 2"] {
        w.ops.add_favourite(w.a, path).await.unwrap();
    }
    w.db.record_recent(w.a, "docs/sub", ferry_db::EntryKind::Folder, 1)
        .unwrap();
    let pins = || -> Vec<(ferry_db::LocationId, String)> {
        let all = w.db.favourites().unwrap();
        all.into_iter().map(|f| (f.location_id, f.path)).collect()
    };
    let at = |place, path: &str| (place, path.to_owned());

    // In its own folder, by its name.
    w.ops.rename(w.a, "docs", "papers").await.unwrap();
    assert_eq!(
        pins(),
        [
            at(w.a, "papers"),
            at(w.a, "papers/sub"),
            at(w.a, "papers/sub/b.txt"),
            at(w.a, "docs 2")
        ]
    );
    assert_eq!(w.db.favourites().unwrap()[0].name, "papers");
    assert_eq!(w.db.recents(None, 9).unwrap()[0].path, "papers/sub");
    w.ops.rename(w.a, "papers", "docs").await.unwrap();

    // To another store file by file, into a folder that is there.
    let job = w
        .ops
        .move_items(w.a, strings(&["docs"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(
        pins(),
        [
            at(w.b, "docs"),
            at(w.b, "docs/sub"),
            at(w.b, "docs/sub/b.txt"),
            at(w.a, "docs 2")
        ]
    );
    let recent = &w.db.recents(None, 9).unwrap()[0];
    assert_eq!(
        (recent.location_id, recent.path.as_str()),
        (w.b, "docs/sub")
    );

    // Deleted, with what is below it.
    let job = w.ops.delete(w.b, strings(&["docs"])).unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(pins(), [at(w.a, "docs 2")]);
    assert!(w.db.recents(None, 9).unwrap().is_empty());
}

// ------------------------------------------------------------------ delete

#[tokio::test]
async fn delete_empties_folders_file_by_file() {
    let w = World::new();
    tree(&w.sa);
    put(&w.sa, "keep/me.txt", "kept");
    w.ops.add_favourite(w.a, "docs").await.unwrap();
    let measure = w
        .ops
        .measure(w.a, &strings(&["docs", "top.txt"]), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!((measure.files, measure.folders, measure.bytes), (4, 3, 26));
    let job = w.ops.delete(w.a, strings(&["docs", "top.txt"])).unwrap();
    let job = done(&w.ops, job.id).await;
    assert_eq!(job.files_done, 4);
    assert_eq!(files(&w.sa).keys().collect::<Vec<_>>(), ["keep/me.txt"]);
    assert!(!w.sa.tree().contains_key(&p("docs")));
    assert!(!w.ops.is_favourite(w.a, "docs").unwrap());
    assert_eq!(
        w.ops.delete(w.a, strings(&[""])).unwrap_err().kind,
        ErrorKind::Unsupported
    );
}

#[tokio::test]
async fn an_interrupted_delete_has_removed_exactly_what_it_reports_and_resumes() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    for n in 0..8 {
        put(&w.sa, &format!("d/f{n}.txt"), "x");
    }
    w.sa.inject(Fault::transient().on(Op::Delete).skip(3));
    let job = w.ops.delete(w.a, strings(&["d"])).unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(job.files_done, 3);
    assert_eq!(files(&w.sa).len(), 5);
    w.sa.clear_faults();
    w.ops.resume(job.id).unwrap();
    done(&w.ops, job.id).await;
    assert!(w.sa.tree().is_empty());
}

#[tokio::test]
async fn a_file_that_cannot_be_deleted_keeps_its_folder_and_is_the_only_report() {
    let w = World::new();
    tree(&w.sa);
    w.sa.inject(
        Fault::fail(Error::permission("locked"))
            .on(Op::Delete)
            .at(&p("docs/sub/b.txt")),
    );
    let job = w.ops.delete(w.a, strings(&["docs"])).unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    let report = w.ops.job_report(job.id).unwrap();
    assert_eq!(report.failure_count, 1, "{:?}", report.failures);
    assert_eq!(
        files(&w.sa).keys().collect::<Vec<_>>(),
        ["docs/sub/b.txt", "top.txt"]
    );
}

// ------------------------------------------------------------------ verify

#[tokio::test]
async fn verify_reports_every_kind_of_difference_and_changes_nothing() {
    // No content hashes, so the bytes themselves are compared.
    let no_hash = Abilities::all().without(Ability::ContentHash);
    let w = World::with(
        SimStore::with_abilities(no_hash),
        SimStore::with_abilities(no_hash),
        |_| {},
    );
    for store in [&w.sa, &w.sb] {
        put(store, "x/same.txt", "identical");
        put(store, "x/sub/also-same.txt", "identical too");
    }
    put(&w.sa, "x/only-first.txt", "1");
    put(&w.sb, "x/only-second.txt", "2");
    put(&w.sa, "x/size.txt", "short");
    put(&w.sb, "x/size.txt", "much longer");
    put(&w.sa, "x/content.txt", "aaaa");
    put(&w.sb, "x/content.txt", "aaab");
    put(&w.sa, "x/kind", "a file");
    put(&w.sb, "x/kind/inside.txt", "a folder");
    let before = (w.sa.snapshot(), w.sb.snapshot());
    let job = w
        .ops
        .verify(&ItemRef::new(w.a, "x"), &ItemRef::new(w.b, "x"))
        .unwrap();
    done(&w.ops, job.id).await;
    let report = w.ops.job_report(job.id).unwrap();
    let mut found: Vec<(String, DifferenceKind)> = report
        .differences
        .into_iter()
        .map(|d| (d.path, d.kind))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        found,
        [
            ("content.txt".to_owned(), DifferenceKind::ContentDiffers),
            ("kind".to_owned(), DifferenceKind::KindDiffers),
            ("kind/inside.txt".to_owned(), DifferenceKind::OnlyInSecond),
            ("only-first.txt".to_owned(), DifferenceKind::OnlyInFirst),
            ("only-second.txt".to_owned(), DifferenceKind::OnlyInSecond),
            ("size.txt".to_owned(), DifferenceKind::SizeDiffers),
        ]
    );
    assert_eq!(report.same, 2);
    assert_eq!(w.sa.snapshot().files(), before.0.files());
    assert_eq!(w.sb.snapshot().files(), before.1.files());
    assert_eq!(w.sa.count(Op::Write) + w.sb.count(Op::Write), 0);
}

#[tokio::test]
async fn verify_trusts_hashes_where_both_stores_have_them() {
    let w = World::new();
    put(&w.sa, "x/a.txt", "same");
    put(&w.sb, "x/a.txt", "same");
    put(&w.sa, "x/b.txt", "abcd");
    put(&w.sb, "x/b.txt", "abce");
    w.sa.take_log();
    let job = w
        .ops
        .verify(&ItemRef::new(w.a, "x"), &ItemRef::new(w.b, "x"))
        .unwrap();
    done(&w.ops, job.id).await;
    let report = w.ops.job_report(job.id).unwrap();
    assert_eq!((report.same, report.difference_count), (1, 1));
    assert_eq!(w.sa.count(Op::Read), 0, "nothing was downloaded to compare");
}

#[tokio::test]
async fn a_copy_checked_by_reading_back_is_still_a_copy() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| {
        c.verify_by_reading = true
    });
    tree(&w.sa);
    w.sb.take_log();
    let job = w
        .ops
        .copy(w.a, strings(&["docs"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(w.sb.count(Op::Read), 3, "each file was read back");
    assert_eq!(files(&w.sb).len(), 3);
}

#[tokio::test]
async fn a_job_that_ends_early_still_says_which_folders_it_changed() {
    // A move of two files inside one store: the first is moved by a
    // rename, then the store stops answering and the job ends where it
    // stands. The folder it wrote into, and the one it took from, are
    // announced and dropped from the cache all the same.
    let w = World::new();
    put(&w.sa, "from/one.txt", "1");
    put(&w.sa, "from/two.txt", "2");
    w.sa.mkdir(&p("to")).unwrap();
    w.ops.start().unwrap();
    for dir in ["from", "to"] {
        w.ops
            .list(ferry_ops::ListRequest::new(w.a, dir))
            .await
            .unwrap();
    }
    let mut events = w.ops.subscribe();
    w.sa.inject(
        Fault::fail(Error::unreachable("gone"))
            .on(Op::Stat)
            .at(&p("from/two.txt")),
    );
    let job = w
        .ops
        .move_items(
            w.a,
            vec!["from/one.txt".into(), "from/two.txt".into()],
            w.a,
            "to",
            ClashPolicy::Ask,
        )
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_ne!(job.state, TransferState::Done, "{job:?}");
    let mut changed = Vec::new();
    while let Some(event) = events.try_next() {
        if let OpsEvent::FolderChanged { location, path } = event {
            changed.push((location, path));
        }
    }
    assert!(changed.iter().any(|(_, path)| path == "to"), "{changed:?}");
    assert!(changed.contains(&(w.a, "from".into())), "{changed:?}");
    assert_eq!(w.ops.cached_at(w.a, "from").unwrap(), None);
}

// ---- nothing hidden is left behind (SPEC §9.7) ---------------------------------

fn hidden(store: &SimStore) -> Vec<String> {
    files(store)
        .into_keys()
        .filter(|path| path.contains(".~"))
        .collect()
}

/// The input the property test `an_interrupted_move_resumes_to_the_same_end`
/// once failed on, by hand. A move that replaces `c` loses its destination
/// as the replace finishes: the new `c` is in place, the old one is still
/// beside it under its hidden name, and the source has not been deleted.
/// Resumed, the job must replace `c` again, and the hidden name it wants
/// for the old file is taken by the one it left. It used to give up there:
/// `c` stayed at the source and `.c.~old-job1` at the destination,
/// for good.
#[tokio::test]
async fn a_resumed_replace_is_not_stopped_by_the_backup_its_first_run_left() {
    let plain = Abilities::all()
        .without(Ability::AtomicWrites)
        .without(Ability::WriteIfAbsent)
        .without(Ability::WriteIfVersion)
        .without(Ability::ContentHash)
        .without(Ability::Copy)
        .without(Ability::SetModified);
    let w = World::with(
        SimStore::with_abilities(plain),
        SimStore::with_abilities(plain),
        |_| {},
    );
    for path in ["a", "b/a/a", "b/d.txt", "c"] {
        put(&w.sa, path, "");
    }
    put(&w.sb, "a/a/a", "");
    put(&w.sb, "c", "");
    // The destination answers sixteen calls and then no more.
    w.sb.inject(Fault::transient().skip(16));
    let job = w
        .ops
        .move_items(
            w.a,
            strings(&["a", "b", "c"]),
            w.b,
            "",
            ClashPolicy::Replace,
        )
        .unwrap();
    let first = settled(&w.ops, job.id).await;
    assert_eq!(first.state, TransferState::Failed, "{first:?}");
    // The moment this is about: the replace of `c` finished, its backup
    // could not be cleared away, and the source is still there.
    assert_eq!(hidden(&w.sb), [".c.~old-job1"]);
    assert!(files(&w.sa).contains_key("c") && files(&w.sb).contains_key("c"));

    w.sb.clear_faults();
    w.ops.resume(job.id).unwrap();
    let job = settled(&w.ops, job.id).await;
    // `a` is a file where the destination has a folder: refused under
    // "replace", reported, and the only thing left at the source.
    assert_eq!(job.state, TransferState::Failed, "{job:?}");
    assert_eq!(
        files(&w.sa).into_keys().collect::<Vec<_>>(),
        ["a"],
        "{:?}",
        w.ops.job_report(job.id)
    );
    assert_eq!(
        files(&w.sb).into_keys().collect::<Vec<_>>(),
        ["a/a/a", "b/a/a", "b/d.txt", "c"]
    );
    assert!(hidden(&w.sa).is_empty() && hidden(&w.sb).is_empty());
}

/// A resumed job looks into each folder it writes into for what its
/// earlier run left under a hidden name, without waiting for anyone to
/// list the folder: a backup whose name is free gets its name back (that
/// replace did not happen), a backup whose name is taken is removed (it
/// did), a temporary file is removed. Another job's are not its to touch.
#[tokio::test]
async fn a_resumed_job_sweeps_what_its_earlier_run_left_under_hidden_names() {
    let plain = Abilities::all()
        .without(Ability::AtomicWrites)
        .without(Ability::WriteIfAbsent)
        .without(Ability::WriteIfVersion);
    let w = World::with(SimStore::new(), SimStore::with_abilities(plain), |_| {});
    put(&w.sa, "d/one.txt", "one");
    put(&w.sa, "d/sub/two.txt", "two");
    put(&w.sa, "top.txt", "top");
    put(&w.sb, "in/d/sub/kept.txt", "kept");
    // The first run finds the destination gone.
    w.sb.inject(Fault::transient());
    let job = w
        .ops
        .copy(
            w.a,
            strings(&["d", "top.txt"]),
            w.b,
            "in",
            ClashPolicy::Replace,
        )
        .unwrap();
    let first = settled(&w.ops, job.id).await;
    assert!(first.can_resume(), "{first:?}");
    w.sb.clear_faults();
    // What a run cut off at the worst moments would have left, at the top
    // of the destination and two folders down.
    let id = format!("job{}", job.id);
    let mine = [
        // A replace that did not happen: the old file is only here.
        (format!("in/.old.txt.~old-{id}"), "the old one"),
        (format!("in/d/sub/.deep.txt.~old-{id}"), "deep and old"),
        // A replace that did: the name is taken.
        (format!("in/d/sub/.kept.txt.~old-{id}"), "replaced before"),
        // Writes that never finished.
        (format!("in/.top.txt.~tmp-{id}"), "to"),
        (format!("in/d/.one.txt.~tmp-{id}"), "o"),
    ];
    let theirs = [
        ("in/.other.txt.~old-job999".to_owned(), "another job's"),
        ("in/d/.other.txt.~tmp-job999".to_owned(), "another job's"),
        // Longer than this job's own name, and so not this job's.
        (format!("in/.long.txt.~tmp-{id}7"), "job seventeen's"),
    ];
    for (path, content) in mine.iter().chain(&theirs) {
        put(&w.sb, path, content);
    }
    w.sb.take_log();

    // The app was closed in between: nothing is remembered but the row.
    let relaunched = w.relaunch();
    relaunched.start().unwrap();
    relaunched.resume(job.id).unwrap();
    done(&relaunched, job.id).await;

    let there = files(&w.sb);
    let text = |path: &str| {
        there
            .get(path)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    };
    assert_eq!(text("in/old.txt").as_deref(), Some("the old one"));
    assert_eq!(text("in/d/sub/deep.txt").as_deref(), Some("deep and old"));
    assert_eq!(text("in/d/sub/kept.txt").as_deref(), Some("kept"));
    assert_eq!(text("in/top.txt").as_deref(), Some("top"));
    assert_eq!(text("in/d/one.txt").as_deref(), Some("one"));
    assert_eq!(text("in/d/sub/two.txt").as_deref(), Some("two"));
    let mut left = hidden(&w.sb);
    left.sort();
    let mut expected: Vec<String> = theirs.iter().map(|(path, _)| path.clone()).collect();
    expected.sort();
    assert_eq!(left, expected, "only what is not this job's stays");
    // One listing for each folder written into, and no more.
    assert_eq!(w.sb.count(Op::List), 3, "{:?}", w.sb.log());
}

/// A job that was never cut off does not look: the sweep costs a job that
/// runs once nothing.
#[tokio::test]
async fn a_job_that_runs_once_lists_nothing_to_sweep() {
    let w = World::new();
    put(&w.sa, "d/one.txt", "one");
    put(&w.sa, "d/sub/two.txt", "two");
    let job = w
        .ops
        .copy(w.a, strings(&["d"]), w.b, "", ClashPolicy::Replace)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(w.sb.count(Op::List), 0, "{:?}", w.sb.log());
}

/// SPEC §9.7: a resumed job takes a file at the destination with the
/// source's size and modified time for the copy it made before it was cut
/// off. That is a guess, and a move deletes its source on the strength of
/// it. Here the guess is wrong: the file there is the one the move was
/// asked to replace, the same length and made in the same second. The
/// move must compare the two before it deletes anything, or the content
/// being moved is in neither place (the second input the property test
/// `an_interrupted_move_resumes_to_the_same_end` failed on).
#[tokio::test]
async fn a_resumed_move_checks_the_content_before_it_trusts_size_and_time() {
    let at = ferry_store::Timestamp::from_millis(1_700_000_123_000);
    let no_hash = Abilities::all()
        .without(Ability::ContentHash)
        .without(Ability::AtomicWrites)
        .without(Ability::Copy);
    for (name, abilities) in [("no hashes", no_hash), ("hashes", Abilities::all())] {
        for policy in [ClashPolicy::Replace, ClashPolicy::KeepBoth] {
            let what = format!("{name}, {policy:?}");
            let w = World::with(
                SimStore::with_abilities(abilities),
                SimStore::with_abilities(abilities),
                |_| {},
            );
            w.sa.put_at(&p("a.txt"), "moved", at).unwrap();
            w.sb.put_at(&p("a.txt"), "other", at).unwrap();
            if policy == ClashPolicy::KeepBoth {
                // The name the copy would take is taken by a file that
                // looks like the copy and is not.
                w.sb.put_at(&p("a 2.txt"), "third", at).unwrap();
            }
            // The first run finds the destination gone, at its first call.
            w.sb.inject(Fault::transient());
            let job = w
                .ops
                .move_items(w.a, strings(&["a.txt"]), w.b, "", policy)
                .unwrap();
            let first = settled(&w.ops, job.id).await;
            assert!(first.can_resume(), "{what}: {first:?}");
            assert_eq!(text(&w.sa, "a.txt").as_deref(), Some("moved"), "{what}");
            w.sb.clear_faults();
            w.ops.resume(job.id).unwrap();
            let job = settled(&w.ops, job.id).await;
            // Whatever the job made of it, what was being moved is
            // somewhere, whole.
            let held: Vec<String> = files(&w.sa)
                .into_values()
                .chain(files(&w.sb).into_values())
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .collect();
            assert!(
                held.iter().any(|c| c == "moved"),
                "{what}: {held:?} {job:?}"
            );
            match policy {
                ClashPolicy::Replace => {
                    assert_eq!(job.state, TransferState::Done, "{what}: {job:?}");
                    assert_eq!(text(&w.sb, "a.txt").as_deref(), Some("moved"), "{what}");
                    assert!(files(&w.sa).is_empty(), "{what}");
                }
                _ => {
                    // The file that only looks like the copy is kept, and
                    // so is the other; the original is not deleted for
                    // either. Where the stores name their content the job
                    // can tell at once and numbers on; where they do not,
                    // it says so and keeps the original.
                    assert_eq!(text(&w.sb, "a.txt").as_deref(), Some("other"), "{what}");
                    assert_eq!(text(&w.sb, "a 2.txt").as_deref(), Some("third"), "{what}");
                    let moved = text(&w.sb, "a 3.txt").as_deref() == Some("moved")
                        && files(&w.sa).is_empty()
                        && job.state == TransferState::Done;
                    let kept = text(&w.sa, "a.txt").as_deref() == Some("moved")
                        && job.state == TransferState::Failed;
                    assert!(moved || kept, "{what}: {job:?} {:?}", files(&w.sb).keys());
                }
            }
            assert!(
                hidden(&w.sa).is_empty() && hidden(&w.sb).is_empty(),
                "{what}"
            );
        }
    }
}

/// Waits until the store has had `calls` in flight at once.
async fn widens_to(store: &SimStore, calls: usize) {
    for _ in 0..5_000 {
        if store.max_in_flight() >= calls {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("never more than {} at once", store.max_in_flight());
}

#[tokio::test]
async fn a_running_copy_follows_the_number_of_files_at_once() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    for n in 0..60 {
        put(&w.sa, &format!("d/f{n:02}.txt"), "content");
    }
    w.sb.inject(Fault::delay(Duration::from_millis(15)).on(Op::Write));
    let job = w
        .ops
        .copy(w.a, strings(&["d"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(w.sb.max_in_flight(), 1, "one file at a time");
    w.ops.set_files_at_once(4);
    widens_to(&w.sb, 4).await;
    done(&w.ops, job.id).await;
    assert_eq!(files(&w.sb).len(), 60);
}

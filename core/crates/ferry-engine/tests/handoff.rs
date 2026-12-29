//! Files the system transfers by itself (ARCHITECTURE §9.4): which files
//! may be handed over, and what it takes for one that arrived to count.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{World, p, put, text, user_files};
use ferry_db::{RunResult, Side, SnapshotChange, SyncMode};
use ferry_engine::trigger::Environment;
use ferry_engine::{Handoff, HandoffClaim, Settled};
use ferry_store::Store;
use ferry_store::backend::sim::SimStore;

/// A two-way sync in step, with one file on each side.
async fn settled() -> World {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "docs/a.txt", "alpha");
    put(w.target(), "docs/b.txt", "beta");
    w.first_run().await;
    assert_eq!(user_files(&w.hub), user_files(w.target()));
    w
}

fn claim(handoff: &Handoff) -> HandoffClaim {
    HandoffClaim {
        pair: handoff.pair,
        key: handoff.key.clone(),
        to: handoff.to,
        source: handoff.source.path.clone(),
        dest: handoff.dest.clone(),
        size: handoff.source.size.unwrap(),
        modified: handoff
            .source
            .modified
            .map(ferry_store::Timestamp::as_millis),
        version: handoff
            .source
            .version
            .as_ref()
            .map(|v| v.as_str().to_owned()),
        arrived: None,
    }
}

/// Settles a claim, writing the snapshot row as the caller would.
async fn settle(w: &World, claim: &HandoffClaim) -> Settled {
    let db = w.db.clone();
    let pair = claim.pair;
    w.engine
        .settle_handoff(claim, move |row: SnapshotChange| {
            db.apply_snapshot_changes(pair, &[row])?;
            Ok(true)
        })
        .await
        .unwrap()
}

async fn handoffs(w: &World) -> Vec<Handoff> {
    w.engine
        .handoffs(w.sync, &Environment::default())
        .await
        .unwrap()
}

#[tokio::test]
async fn only_new_files_of_a_plan_nobody_must_approve_are_handed_over() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "docs/a.txt", "alpha");
    // A first run is a run's to make, whether or not it would stop to
    // ask (SPEC §6.10): here it would not, and still nothing is handed
    // over before the snapshot is trusted.
    assert!(
        w.engine
            .preview(w.sync, &Environment::default())
            .await
            .unwrap()[0]
            .plan
            .as_ref()
            .unwrap()
            .guards
            .is_empty()
    );
    assert!(handoffs(&w).await.is_empty());
    w.first_run().await;
    assert!(handoffs(&w).await.is_empty(), "in step");

    put(&w.hub, "docs/new.txt", "new on the hub");
    put(w.target(), "there/new.txt", "new on the target");
    // An edit replaces a file, and a deletion removes one: not this way.
    put(&w.hub, "docs/a.txt", "alpha, edited");
    let found = handoffs(&w).await;
    let mut said: Vec<(String, Side)> = found
        .iter()
        .map(|h| (h.dest.as_str().to_owned(), h.to))
        .collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        said,
        [
            ("docs/new.txt".to_owned(), Side::Target),
            ("there/new.txt".to_owned(), Side::Hub)
        ]
    );
    // Asking changed nothing.
    assert!(text(w.target(), "docs/new.txt").is_none());
    assert_eq!(text(w.target(), "docs/a.txt").as_deref(), Some("alpha"));
}

#[tokio::test]
async fn an_upload_that_arrived_is_recorded_and_the_next_run_has_nothing_to_do() {
    let w = settled().await;
    put(&w.hub, "docs/new.txt", "new on the hub");
    let found = handoffs(&w).await;
    assert_eq!(found.len(), 1);
    let claim = claim(&found[0]);

    // Not there yet.
    assert_eq!(settle(&w, &claim).await, Settled::Not("not_arrived"));
    // The system's part.
    put(w.target(), "docs/new.txt", "new on the hub");
    assert_eq!(settle(&w, &claim).await, Settled::Recorded(true));
    assert!(
        w.db.load_snapshot(claim.pair)
            .unwrap()
            .iter()
            .any(|row| row.path == "docs/new.txt")
    );
    assert!(handoffs(&w).await.is_empty());
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Done), "{report:?}");
    assert_eq!(report.pairs[0].done, 0, "nothing left to copy: {report:?}");
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

#[tokio::test]
async fn what_arrived_short_or_from_a_file_since_changed_is_not_recorded_and_nothing_is_lost() {
    let w = settled().await;
    put(&w.hub, "docs/new.txt", "the first words");
    let claim = claim(&handoffs(&w).await[0]);
    let rows = w.db.load_snapshot(claim.pair).unwrap().len();

    // Short.
    put(w.target(), "docs/new.txt", "the first");
    assert_eq!(settle(&w, &claim).await, Settled::Not("size_mismatch"));

    // Whole, but the source was edited while the system had the file.
    put(w.target(), "docs/new.txt", "the first words");
    put(&w.hub, "docs/new.txt", "the second, longer words");
    assert_eq!(settle(&w, &claim).await, Settled::Not("source_changed"));
    // Gone altogether.
    w.hub.remove(&p("docs/new.txt"));
    assert_eq!(settle(&w, &claim).await, Settled::Not("source_changed"));
    assert_eq!(w.db.load_snapshot(claim.pair).unwrap().len(), rows);

    // Nothing was recorded, so the next run meets two files it knows
    // nothing about and treats them as it treats any: both survive.
    put(&w.hub, "docs/new.txt", "the second, longer words");
    let report = w.run_yes().await;
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    let everything: Vec<String> = user_files(&w.hub)
        .into_values()
        .chain(user_files(w.target()).into_values())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    assert!(everything.iter().any(|t| t == "the first words"));
    assert!(everything.iter().any(|t| t == "the second, longer words"));
}

#[tokio::test]
async fn a_download_is_put_in_place_by_the_engine_and_replaces_nothing() {
    let w = settled().await;
    put(w.target(), "there/new.bin", "from the server");
    put(w.target(), "there/other.bin", "another");
    let found = handoffs(&w).await;
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|h| h.to == Side::Hub));
    let of = |path: &str| claim(found.iter().find(|h| h.dest.as_str() == path).unwrap());

    // Where the system left the bytes.
    let holding = SimStore::new();
    put(&holding, "t1.download", "from the server");
    put(&holding, "t2.download", "another");
    let held: Arc<dyn Store> = Arc::new(holding.clone());

    let mut first = of("there/new.bin");
    // Named, but not there.
    first.arrived = Some((held.clone(), p("missing.download")));
    assert_eq!(settle(&w, &first).await, Settled::Not("not_arrived"));
    first.arrived = Some((held.clone(), p("t2.download")));
    assert_eq!(settle(&w, &first).await, Settled::Not("size_mismatch"));
    assert!(text(&w.hub, "there/new.bin").is_none());

    first.arrived = Some((held.clone(), p("t1.download")));
    assert_eq!(settle(&w, &first).await, Settled::Recorded(true));
    assert_eq!(
        text(&w.hub, "there/new.bin").as_deref(),
        Some("from the server")
    );
    // With the source's time, as a copy has.
    let source = w.target().tree()[&p("there/new.bin")].modified;
    assert_eq!(w.hub.tree()[&p("there/new.bin")].modified, source);

    // Someone put a file where the second was to go.
    put(&w.hub, "there/other.bin", "mine, made meanwhile");
    let mut second = of("there/other.bin");
    second.arrived = Some((held, p("t2.download")));
    assert_eq!(settle(&w, &second).await, Settled::Not("destination_taken"));
    assert_eq!(
        text(&w.hub, "there/other.bin").as_deref(),
        Some("mine, made meanwhile")
    );

    // The run after: the first needs nothing; the second is two files
    // nobody has seen together, and both are kept.
    let report = w.run_yes().await;
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    let on_hub: Vec<String> = user_files(&w.hub)
        .into_values()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    assert!(on_hub.iter().any(|t| t == "mine, made meanwhile"));
    assert!(on_hub.iter().any(|t| t == "another"));
}

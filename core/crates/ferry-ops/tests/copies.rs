//! Where working copies are (SPEC §9.3): what a person changed and did not
//! save is never where the system may clear it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};

use common::{World, put};
use ferry_ops::{Config, Ops, WorkingCopy};

/// The app as it was, with everything in one folder of the caches, and with
/// a copy that was changed, one that was not, and one of a vault's file.
async fn before() -> (World, [WorkingCopy; 3]) {
    let w = World::with(Default::default(), Default::default(), |config| {
        config.work_dir = config.scratch_dir.clone();
    });
    w.stores.keep_names_private(w.b);
    for name in ["changed", "seen"] {
        put(&w.sa, name, name);
    }
    put(&w.sb, "secret", "secret");
    let mut copies = Vec::new();
    for (place, name) in [(w.a, "changed"), (w.a, "seen"), (w.b, "secret")] {
        copies.push(w.ops.open_file(place, name).finish().await.unwrap());
    }
    std::fs::write(&copies[0].local_path, "my own words").unwrap();
    let copies = copies.try_into().unwrap();
    (w, copies)
}

fn config(w: &World) -> Config {
    Config {
        work_dir: w.dir.path().join("lasting"),
        ..Config::new(w.dir.path())
    }
}

fn started(w: &World) -> Ops {
    let ops = Ops::new(w.db.clone(), w.stores.clone(), config(w));
    ops.start().unwrap();
    ops
}

async fn all_is_there(w: &World, ops: &Ops, copies: &[WorkingCopy; 3]) {
    let lasting = w.dir.path().join("lasting");
    let [changed, seen, secret] = copies;
    let now = ops.working_copy(&changed.id).await.unwrap();
    assert!(
        now.edited && now.local_path.starts_with(&lasting),
        "{now:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&now.local_path).unwrap(),
        "my own words"
    );
    let now = ops.working_copy(&seen.id).await.unwrap();
    assert!(
        !now.edited && now.local_path.starts_with(&lasting),
        "{now:?}"
    );
    // Nothing of a vault is kept longer than before.
    let now = ops.working_copy(&secret.id).await.unwrap();
    assert_eq!(now.local_path, secret.local_path);
    assert_eq!(ops.working_copies().await.len(), 3);
}

#[tokio::test]
async fn copies_move_from_the_caches_at_the_first_start() {
    let (w, copies) = before().await;
    let ops = started(&w);
    all_is_there(&w, &ops, &copies).await;
    // The caches are cleared: what was changed is still there.
    std::fs::remove_dir_all(&ops.config().scratch_dir).unwrap();
    assert!(ops.working_copy(&copies[0].id).await.unwrap().edited);
    // A new one begins in the right place, a vault's in the other.
    put(&w.sa, "new", "new");
    let new = ops.open_file(w.a, "new").finish().await.unwrap();
    assert!(new.local_path.starts_with(&ops.config().work_dir));
    let secret = ops.open_file(w.b, "secret").finish().await.unwrap();
    assert!(secret.local_path.starts_with(&ops.config().scratch_dir));
    ops.discard_working_copy(&secret.id).await.unwrap();
    ops.discard_working_copy(&new.id).await.unwrap();
    assert_eq!(ops.working_copies().await.len(), 2);
}

/// A start that ended after any of the steps, and one that cannot move.
#[tokio::test]
async fn a_start_cut_short_loses_no_copy() {
    for moved in 0..=2 {
        let (w, copies) = before().await;
        let lasting = w.dir.path().join("lasting");
        std::fs::create_dir(&lasting).unwrap();
        for copy in &copies[..moved] {
            let from: &Path = copy.local_path.parent().unwrap();
            std::fs::rename(from, lasting.join(&copy.id)).unwrap();
        }
        all_is_there(&w, &started(&w), &copies).await;
        all_is_there(&w, &started(&w), &copies).await;
    }
    let (w, copies) = before().await;
    let blocked: PathBuf = w.dir.path().join("lasting");
    std::fs::write(&blocked, "a file is in the way").unwrap();
    let ops = started(&w);
    assert!(ops.working_copy(&copies[0].id).await.unwrap().edited);
    // Opened again it is that one, and not a new one from the server.
    let again = ops.open_file(w.a, "changed").finish().await.unwrap();
    assert!(again.edited);
}

/// The app was an older one again for a while: a copy of the same file is in
/// both places. The one a person changed stays.
#[tokio::test]
async fn a_changed_copy_wins_over_one_that_was_only_looked_at() {
    let (w, copies) = before().await;
    let lasting = w.dir.path().join("lasting").join(&copies[0].id);
    let ops = Ops::new(w.db.clone(), w.stores.clone(), {
        let mut config = config(&w);
        config.scratch_dir = w.dir.path().join("nothing");
        config
    });
    ops.open_file(w.a, "changed").finish().await.unwrap();
    assert!(lasting.exists());
    all_is_there(&w, &started(&w), &copies).await;
}

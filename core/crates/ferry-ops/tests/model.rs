//! Property tests: random trees, random operations, checked against a
//! model that is nothing but a map from path to content.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;

use common::*;
use ferry_db::{ClashPolicy, TransferState};
use ferry_store::Bytes;
use ferry_store::backend::sim::{Fault, SimStore};
use ferry_store::{Abilities, Ability};
use proptest::prelude::*;

type Model = BTreeMap<String, Bytes>;

/// A small tree: up to three levels, a handful of names, so that
/// collisions between the two sides are common.
fn tree() -> impl Strategy<Value = Model> {
    let name = prop::sample::select(vec!["a", "b", "c", "d.txt", "e.txt"]);
    let path = prop::collection::vec(name, 1..4).prop_map(|parts| parts.join("/"));
    let content = prop::collection::vec(any::<u8>(), 0..40).prop_map(Bytes::from);
    prop::collection::vec((path, content), 0..12).prop_map(|files| {
        let mut model = Model::new();
        for (path, content) in files {
            // A path is a file or a folder, never both.
            let clashes = model.keys().any(|have: &String| {
                have.starts_with(&format!("{path}/"))
                    || path.starts_with(&format!("{have}/"))
                    || *have == path
            });
            if !clashes {
                model.insert(path, content);
            }
        }
        model
    })
}

fn abilities() -> impl Strategy<Value = Abilities> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(atomic, copy, hash, set)| {
            let mut abilities = Abilities::all();
            abilities.set(Ability::AtomicWrites, atomic);
            abilities.set(Ability::WriteIfAbsent, atomic);
            abilities.set(Ability::WriteIfVersion, atomic);
            abilities.set(Ability::Copy, copy);
            abilities.set(Ability::ContentHash, hash);
            abilities.set(Ability::SetModified, set);
            abilities
        },
    )
}

fn fill(store: &SimStore, model: &Model) {
    for (path, content) in model {
        store.put(&p(path), content.clone()).unwrap();
    }
}

/// The top-level names of a tree: what a person would select.
fn tops(model: &Model) -> Vec<String> {
    let mut tops: Vec<String> = model
        .keys()
        .map(|path| path.split('/').next().unwrap().to_owned())
        .collect();
    tops.dedup();
    tops
}

fn policy() -> impl Strategy<Value = ClashPolicy> {
    prop::sample::select(vec![
        ClashPolicy::Replace,
        ClashPolicy::Skip,
        ClashPolicy::KeepBoth,
    ])
}

/// What a copy of `src` into the root of `dst` should leave in `dst`.
///
/// Folders merge. A file meeting a file follows the rule. A file meeting a
/// folder, or a folder meeting a file, is never a replacement: "replace"
/// refuses it (`refused` collects the source files that therefore stay and
/// are reported), "skip" skips it, and "keep both" gives the newcomer a
/// numbered name. The names here are drawn from a set that holds no
/// numbered name, so the number is always 2.
fn expect_copy(src: &Model, dst: &Model, policy: ClashPolicy, refused: &mut Vec<String>) -> Model {
    let mut out = dst.clone();
    let is_folder = |path: &str| dst.keys().any(|have| have.starts_with(&format!("{path}/")));
    let join = |parent: &str, name: &str| {
        if parent.is_empty() {
            name.to_owned()
        } else {
            format!("{parent}/{name}")
        }
    };
    'files: for (path, content) in src {
        let parts: Vec<&str> = path.split('/').collect();
        let (name, folders) = parts.split_last().unwrap();
        let mut parent = String::new();
        // Below a folder this copy made under a numbered name, nothing of
        // the destination's is in the way.
        let mut fresh = false;
        for folder in folders {
            let wanted = join(&parent, folder);
            if !fresh && dst.contains_key(&wanted) {
                match policy {
                    ClashPolicy::Skip => continue 'files,
                    ClashPolicy::KeepBoth => {
                        parent = join(&parent, &ferry_ops::names::numbered_name(folder, true, 2));
                        fresh = true;
                    }
                    _ => {
                        refused.push(path.clone());
                        continue 'files;
                    }
                }
            } else {
                parent = wanted;
            }
        }
        let wanted = join(&parent, name);
        let numbered = join(&parent, &ferry_ops::names::numbered_name(name, false, 2));
        if !fresh && is_folder(&wanted) {
            match policy {
                ClashPolicy::Skip => {}
                ClashPolicy::KeepBoth => {
                    out.insert(numbered, content.clone());
                }
                _ => refused.push(path.clone()),
            }
            continue;
        }
        match (!fresh && dst.contains_key(&wanted), policy) {
            (false, _) | (true, ClashPolicy::Replace) => {
                out.insert(wanted, content.clone());
            }
            (true, ClashPolicy::KeepBoth) => {
                out.insert(numbered, content.clone());
            }
            (true, _) => {}
        }
    }
    out
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(future)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn a_copy_matches_the_model(
        src in tree(), dst in tree(), policy in policy(), a in abilities(), b in abilities()
    ) {
        run(async {
            let w = World::with(SimStore::with_abilities(a), SimStore::with_abilities(b), |_| {});
            fill(&w.sa, &src);
            fill(&w.sb, &dst);
            let mut refused = Vec::new();
            let expected = expect_copy(&src, &dst, policy, &mut refused);
            if src.is_empty() {
                return Ok(());
            }
            let job = w.ops.copy(w.a, tops(&src), w.b, "", policy).unwrap();
            let job = settled(&w.ops, job.id).await;
            prop_assert_eq!(files(&w.sb), expected);
            prop_assert_eq!(files(&w.sa), src, "a copy never changes its source");
            let wanted = if refused.is_empty() { TransferState::Done } else { TransferState::Failed };
            prop_assert_eq!(job.state, wanted, "{:?}", w.ops.job_report(job.id));
            Ok(())
        })?;
    }

    #[test]
    fn a_move_matches_the_model_and_conserves_every_file(
        src in tree(), dst in tree(), policy in policy(), a in abilities(), b in abilities()
    ) {
        run(async {
            let w = World::with(SimStore::with_abilities(a), SimStore::with_abilities(b), |_| {});
            fill(&w.sa, &src);
            fill(&w.sb, &dst);
            let mut refused = Vec::new();
            let expected = expect_copy(&src, &dst, policy, &mut refused);
            if src.is_empty() {
                return Ok(());
            }
            let job = w.ops.move_items(w.a, tops(&src), w.b, "", policy).unwrap();
            settled(&w.ops, job.id).await;
            prop_assert_eq!(files(&w.sb), expected.clone());
            // What stays at the source is exactly what did not arrive:
            // refused files, and files skipped because the name was taken.
            let left = files(&w.sa);
            for (path, content) in &src {
                let arrived = expected.values().any(|there| there == content)
                    && (policy != ClashPolicy::Skip || !dst.contains_key(path) || dst[path] == *content);
                prop_assert!(
                    left.contains_key(path) || arrived,
                    "{} is in neither place", path
                );
                if refused.contains(path) {
                    prop_assert_eq!(left.get(path), Some(content), "a refused file stays");
                }
            }
            // And nothing at the source changed content.
            for (path, content) in &left {
                prop_assert_eq!(src.get(path), Some(content));
            }
            Ok(())
        })?;
    }

    #[test]
    fn a_move_within_one_store_matches_the_model(src in tree(), dst in tree(), policy in policy(), a in abilities()) {
        run(async {
            let w = World::with(SimStore::with_abilities(a), SimStore::new(), |_| {});
            // Source under `from/`, destination under `to/`, one store.
            for (path, content) in &src {
                w.sa.put(&p(&format!("from/{path}")), content.clone()).unwrap();
            }
            for (path, content) in &dst {
                w.sa.put(&p(&format!("to/{path}")), content.clone()).unwrap();
            }
            w.sa.mkdir(&p("to")).unwrap();
            let mut refused = Vec::new();
            let expected = expect_copy(&src, &dst, policy, &mut refused);
            if src.is_empty() {
                return Ok(());
            }
            let selection: Vec<String> = tops(&src).into_iter().map(|top| format!("from/{top}")).collect();
            let job = w.ops.move_items(w.a, selection, w.a, "to", policy).unwrap();
            settled(&w.ops, job.id).await;
            let all = files(&w.sa);
            let there: Model = all
                .iter()
                .filter_map(|(path, content)| Some((path.strip_prefix("to/")?.to_owned(), content.clone())))
                .collect();
            prop_assert_eq!(there, expected);
            // Every source content is still somewhere, unless it replaced
            // or was itself what the rule said to drop.
            for (path, content) in &src {
                let somewhere = all.values().any(|have| have == content);
                prop_assert!(somewhere, "from/{} was lost", path);
            }
            prop_assert!(all.keys().all(|path| !path.contains(".ferry-")));
            Ok(())
        })?;
    }

    #[test]
    fn a_delete_removes_the_selection_and_nothing_else(tree in tree(), pick in any::<prop::sample::Index>()) {
        run(async {
            let w = World::new();
            fill(&w.sa, &tree);
            let tops = tops(&tree);
            if tops.is_empty() {
                return Ok(());
            }
            let chosen = tops[pick.index(tops.len())].clone();
            let job = w.ops.delete(w.a, vec![chosen.clone()]).unwrap();
            let job = settled(&w.ops, job.id).await;
            prop_assert_eq!(job.state, TransferState::Done);
            let expected: Model = tree
                .iter()
                .filter(|(path, _)| **path != chosen && !path.starts_with(&format!("{chosen}/")))
                .map(|(path, content)| (path.clone(), content.clone()))
                .collect();
            prop_assert_eq!(files(&w.sa), expected);
            prop_assert!(!w.sa.tree().contains_key(&p(&chosen)));
            Ok(())
        })?;
    }

    /// The store fails at a random call, for good. Then it comes back and
    /// the job is resumed. The end is the same as if nothing had happened.
    #[test]
    fn an_interrupted_move_resumes_to_the_same_end(
        src in tree(), dst in tree(), a in abilities(), b in abilities(),
        cut in 0u64..60, on_source in any::<bool>(),
    ) {
        run(async {
            let policy = ClashPolicy::Replace;
            let w = World::with(SimStore::with_abilities(a), SimStore::with_abilities(b), |_| {});
            fill(&w.sa, &src);
            fill(&w.sb, &dst);
            let mut refused = Vec::new();
            let expected = expect_copy(&src, &dst, policy, &mut refused);
            if src.is_empty() {
                return Ok(());
            }
            let before: Vec<Bytes> = src.values().cloned().collect();
            (if on_source { &w.sa } else { &w.sb }).inject(Fault::transient().skip(cut));
            let job = w.ops.move_items(w.a, tops(&src), w.b, "", policy).unwrap();
            let mut job = settled(&w.ops, job.id).await;
            // Cut off: every source content is still somewhere.
            let held: Vec<Bytes> = files(&w.sa).into_values().chain(files(&w.sb).into_values()).collect();
            for content in &before {
                prop_assert!(held.contains(content), "content lost at the interruption");
            }
            w.sa.clear_faults();
            w.sb.clear_faults();
            for _ in 0..3 {
                if job.state == TransferState::Done || !job.can_resume() || !refused.is_empty() && job.state == TransferState::Failed && job.error_code.as_deref().is_some_and(|c| c.starts_with("conflict")) {
                    break;
                }
                w.ops.resume(job.id).unwrap();
                job = settled(&w.ops, job.id).await;
            }
            // Nothing of the job's own is left under a hidden name, on
            // either side, once it has ended with both stores answering:
            // no backup, no temporary file (SPEC §9.7).
            prop_assert_eq!(files(&w.sb), expected);
            for (path, content) in files(&w.sa) {
                prop_assert!(refused.contains(&path), "{} stayed behind", path);
                prop_assert_eq!(src.get(&path), Some(&content));
            }
            Ok(())
        })?;
    }
}

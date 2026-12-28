//! The rules of [`SmbServer`] (SPEC §8.11), against shares that are
//! simulated stores: no SMB server is needed. What only a real server can
//! show (one session, shares opened once, a refused tree connect) is in
//! `tests/smb.rs` and runs under `make test-stores`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;

use super::server::Shares;
use super::session::share_key;
use super::{SmbServer, SmbShare};
use crate::ability::Ability;
use crate::backend::sim::{Fault, Op, SimStore};
use crate::entry::Timestamp;
use crate::error::{Error, ErrorKind, NameViolation, Reason, Result};
use crate::path::RelPath;
use crate::store::{Store, StoreExt};

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// A server made of simulated shares.
#[derive(Debug, Default)]
struct Fake {
    listed: Vec<SmbShare>,
    stores: HashMap<String, SimStore>,
    /// What listing the shares answers instead of the list.
    list_refused: Mutex<Option<Error>>,
    sign_ins: AtomicUsize,
}

impl Fake {
    fn with(mut self, name: &str) -> Self {
        self.listed.push(SmbShare::new(name, ""));
        self.stores.insert(share_key(name), SimStore::new());
        self
    }

    /// A share that answers everything with `error`.
    fn refusing(mut self, name: &str, error: Error) -> Self {
        let store = SimStore::new();
        store.inject(Fault::fail(error));
        self.listed.push(SmbShare::new(name, ""));
        self.stores.insert(share_key(name), store);
        self
    }

    fn sim(&self, name: &str) -> &SimStore {
        &self.stores[&share_key(name)]
    }
}

#[async_trait]
impl Shares for Fake {
    async fn signed_in(&self) -> Result<()> {
        self.sign_ins.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn offered(&self) -> Result<Vec<SmbShare>> {
        match self.list_refused.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(self.listed.clone()),
        }
    }

    fn open(&self, share: &str) -> Arc<dyn Store> {
        match self.stores.get(&share_key(share)) {
            Some(store) => Arc::new(store.clone()),
            None => {
                // What a server says of a share it does not have.
                let missing = SimStore::new();
                missing.inject(Fault::fail(Error::not_found("no such share")));
                Arc::new(missing)
            }
        }
    }
}

fn server(fake: Fake) -> (SmbServer, Arc<Fake>) {
    let fake = Arc::new(fake);
    (SmbServer::over(Arc::clone(&fake) as Arc<dyn Shares>), fake)
}

fn two_shares() -> (SmbServer, Arc<Fake>) {
    server(Fake::default().with("media").with("docs"))
}

fn assert_share_level(error: &Error) {
    assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
    assert_eq!(error.reason(), Some(Reason::ShareLevel), "{error}");
    assert!(!error.is_retryable(), "{error}");
}

// --- what is listed ---------------------------------------------------------

#[tokio::test]
async fn the_top_lists_the_shares_this_account_can_open_and_no_others() {
    let (server, _) = server(
        Fake::default()
            .with("media")
            .refusing("locked", Error::permission("access denied"))
            .with("docs")
            .refusing("gone", Error::not_found("no such share"))
            .with("C$")
            .refusing("ADMIN$", Error::permission("access denied")),
    );
    let mut top = server.list_all(&RelPath::root()).await.unwrap();
    top.sort_by(|a, b| a.path.cmp(&b.path));
    let names: Vec<&str> = top.iter().map(|entry| entry.name()).collect();
    assert_eq!(names, ["C$", "docs", "media"]);
    for entry in &top {
        assert!(entry.is_folder(), "{entry:?}");
        assert!(entry.share, "{entry:?}");
        assert_eq!(entry.path.depth(), 1);
        // A share is not a file system object: it has no size, no time
        // and no identity of its own.
        assert_eq!((entry.size, entry.modified), (None, None));
        assert!(entry.store_id.is_none());
        // A share the server hides is seen when hidden files are.
        assert_eq!(entry.hidden, entry.name() == "C$");
    }
    // The top itself is a folder like any location's.
    let root = server.stat(&RelPath::root()).await.unwrap();
    assert!(root.is_folder() && !root.share);
}

#[tokio::test]
async fn a_share_that_cannot_be_asked_fails_the_list_rather_than_vanishing() {
    let (server, _) = server(
        Fake::default()
            .with("media")
            .refusing("docs", Error::unreachable("the connection dropped")),
    );
    // "Not for this account" leaves a share out. "Could not ask" must not:
    // a list with a share missing would read as "the share is gone".
    let failed = server.list_all(&RelPath::root()).await.unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Unreachable);
}

#[tokio::test]
async fn a_refused_share_is_not_knocked_on_at_every_look_but_naming_it_asks() {
    let (server, fake) = server(
        Fake::default()
            .with("media")
            .refusing("locked", Error::permission("access denied")),
    );
    for _ in 0..3 {
        let top = server.list_all(&RelPath::root()).await.unwrap();
        assert_eq!(top.len(), 1);
    }
    assert_eq!(fake.sim("locked").count(Op::Stat), 1);
    // Named in a path it is asked, and says what the server says.
    let refused = server.list_all(&p("locked")).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Permission);
    assert_eq!(refused.path(), Some(&p("locked")));
    let refused = server.stat(&p("locked/a.txt")).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Permission);
    assert_eq!(refused.path(), Some(&p("locked/a.txt")));
    // A share that is not there is not found, as any missing folder.
    let missing = server.stat(&p("nowhere/a.txt")).await.unwrap_err();
    assert!(missing.is_not_found(), "{missing}");
    assert!(server.try_stat(&p("nowhere")).await.unwrap().is_none());
}

#[tokio::test]
async fn a_server_that_will_not_list_its_shares_says_so_and_still_serves_them() {
    let (server, fake) = two_shares();
    *fake.list_refused.lock().unwrap() = Some(Error::permission("access denied"));
    let refused = server.list_all(&RelPath::root()).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Permission);
    assert_eq!(refused.reason(), Some(Reason::SharesNotListed));
    // A share named in a path does not need the list.
    server
        .write_bytes(&p("media/a.txt"), Bytes::from_static(b"a"))
        .await
        .unwrap();
    assert_eq!(server.list_all(&p("media")).await.unwrap().len(), 1);
    // Any other failure of the list is passed on as it is.
    *fake.list_refused.lock().unwrap() = Some(Error::unreachable("dropped"));
    let dropped = server.list_all(&RelPath::root()).await.unwrap_err();
    assert_eq!(
        (dropped.kind(), dropped.reason()),
        (ErrorKind::Unreachable, None)
    );
}

// --- paths ------------------------------------------------------------------

#[tokio::test]
async fn a_path_begins_with_its_share_going_in_and_coming_out() {
    let (server, fake) = two_shares();
    let written = server
        .write_bytes(&p("media/films/a.mkv"), Bytes::from_static(b"film"))
        .await
        .unwrap();
    assert_eq!(written.path, p("media/films/a.mkv"));
    // It went into that share, under the path without the share.
    assert_eq!(fake.sim("media").get(&p("films/a.mkv")).unwrap(), "film");
    assert!(fake.sim("docs").files().is_empty());

    let listed = server.list_all(&p("media/films")).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].path, p("media/films/a.mkv"));
    assert!(!listed[0].share);
    let in_share = server.list_all(&p("media")).await.unwrap();
    assert_eq!(in_share[0].path, p("media/films"));
    assert!(!in_share[0].share, "only the top level holds shares");

    assert_eq!(
        server.stat(&p("media/films/a.mkv")).await.unwrap().path,
        p("media/films/a.mkv")
    );
    assert_eq!(
        server.read_all(&p("media/films/a.mkv")).await.unwrap(),
        "film"
    );
    let stamped = server
        .set_modified(&p("media/films/a.mkv"), Timestamp::from_millis(5_000))
        .await
        .unwrap();
    assert_eq!(stamped.path, p("media/films/a.mkv"));
    server.create_dir(&p("docs/new/deeper")).await.unwrap();
    assert!(fake.sim("docs").tree().contains_key(&p("new/deeper")));
    server.delete(&p("docs/new/deeper")).await.unwrap();

    // An error names the path as the caller knows it.
    let missing = server.stat(&p("media/films/none")).await.unwrap_err();
    assert!(missing.is_not_found());
    assert_eq!(missing.path(), Some(&p("media/films/none")));

    // The whole server can be walked.
    let mut all: Vec<String> = server
        .walk_all(&RelPath::root())
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.path.as_str().to_owned())
        .collect();
    all.sort();
    assert_eq!(
        all,
        [
            "docs",
            "docs/new",
            "media",
            "media/films",
            "media/films/a.mkv"
        ]
    );
}

#[tokio::test]
async fn share_names_are_compared_without_regard_to_case() {
    let (server, fake) = two_shares();
    server
        .write_bytes(&p("MEDIA/a.txt"), Bytes::from_static(b"a"))
        .await
        .unwrap();
    assert_eq!(fake.sim("media").get(&p("a.txt")).unwrap(), "a");
    // The path comes back as the caller spelled it.
    assert_eq!(
        server.stat(&p("Media/a.txt")).await.unwrap().path,
        p("Media/a.txt")
    );
    // Two spellings of one share are one share: a rename, not a move
    // between shares.
    server
        .rename(&p("media/a.txt"), &p("MEDIA/b.txt"))
        .await
        .unwrap();
    assert_eq!(fake.sim("media").count(Op::Rename), 1);
    assert_eq!(fake.sim("media").count(Op::Read), 0);
}

#[tokio::test]
async fn a_share_name_smb_cannot_carry_is_refused_before_anything_is_asked() {
    let (server, fake) = two_shares();
    let refused = server.stat(&p("what?/a.txt")).await.unwrap_err();
    assert_eq!(
        refused.reason(),
        Some(Reason::Name(NameViolation::ForbiddenCharacter))
    );
    assert_eq!(fake.sim("media").calls() + fake.sim("docs").calls(), 0);
}

// --- the top holds shares and nothing else ---------------------------------

#[tokio::test]
async fn nothing_is_made_renamed_or_deleted_at_the_top() {
    let (server, fake) = two_shares();
    server
        .write_bytes(&p("media/a.txt"), Bytes::from_static(b"a"))
        .await
        .unwrap();
    let before = (fake.sim("media").files(), fake.sim("docs").files());

    let made = server.create_dir(&p("new")).await.unwrap_err();
    assert_share_level(&made);
    assert_eq!(
        made.message(),
        "A share cannot be made here; make folders inside a share."
    );
    assert_eq!(made.path(), Some(&p("new")));
    assert_share_level(
        &server
            .write_bytes(&p("a.txt"), Bytes::from_static(b"x"))
            .await
            .unwrap_err(),
    );
    assert_share_level(&server.delete(&p("media")).await.unwrap_err());
    assert_share_level(&server.delete(&RelPath::root()).await.unwrap_err());
    // A share is not renamed, not moved into another share, and nothing
    // is moved or copied to the top to become one.
    assert_share_level(&server.rename(&p("media"), &p("films")).await.unwrap_err());
    assert_share_level(
        &server
            .rename(&p("media"), &p("docs/media"))
            .await
            .unwrap_err(),
    );
    assert_share_level(
        &server
            .rename(&p("media/a.txt"), &p("a.txt"))
            .await
            .unwrap_err(),
    );
    assert_share_level(
        &server
            .copy(&p("media/a.txt"), &p("a.txt"))
            .await
            .unwrap_err(),
    );
    assert_share_level(
        &server
            .set_modified(&p("media"), Timestamp::from_millis(1))
            .await
            .unwrap_err(),
    );

    // Asking for a folder that is there is not an error (as for any
    // store): the top and a share both are.
    server.create_dir(&RelPath::root()).await.unwrap();
    server.create_dir(&p("media")).await.unwrap();

    assert_eq!(
        (fake.sim("media").files(), fake.sim("docs").files()),
        before
    );
    assert!(fake.sim("docs").tree().is_empty());
}

// --- between two shares -----------------------------------------------------

#[tokio::test]
async fn inside_one_share_a_rename_and_a_copy_are_the_shares_own() {
    let (server, fake) = two_shares();
    let made = server
        .write_bytes(&p("media/a.txt"), Bytes::from_static(b"a"))
        .await
        .unwrap();
    let moved = server
        .rename(&p("media/a.txt"), &p("media/sub/b.txt"))
        .await
        .unwrap();
    assert_eq!(moved.path, p("media/sub/b.txt"));
    // One step, so the identity survives: this is what a sync follows.
    assert_eq!(moved.store_id, made.store_id);
    let copied = server
        .copy(&p("media/sub/b.txt"), &p("media/c.txt"))
        .await
        .unwrap();
    assert_eq!(copied.path, p("media/c.txt"));
    let sim = fake.sim("media");
    assert_eq!((sim.count(Op::Rename), sim.count(Op::Copy)), (1, 1));
    assert_eq!(sim.count(Op::Read), 0, "no bytes left the share");
}

#[tokio::test]
async fn a_copy_between_shares_is_read_from_one_and_written_to_the_other() {
    let (server, fake) = two_shares();
    let when = Timestamp::from_millis(1_700_000_000_000);
    fake.sim("media")
        .put_at(&p("a.txt"), Bytes::from_static(b"across"), when)
        .unwrap();
    let copied = server
        .copy(&p("media/a.txt"), &p("docs/in/a.txt"))
        .await
        .unwrap();
    assert_eq!(copied.path, p("docs/in/a.txt"));
    assert_eq!(copied.size, Some(6));
    assert_eq!(copied.modified, Some(when), "the file's time goes with it");
    assert_eq!(fake.sim("docs").get(&p("in/a.txt")).unwrap(), "across");
    assert_eq!(fake.sim("media").get(&p("a.txt")).unwrap(), "across");

    // A copy never replaces: the name is taken, and what has it stays.
    fake.sim("docs").put(&p("taken.txt"), "mine").unwrap();
    let clash = server
        .copy(&p("media/a.txt"), &p("docs/taken.txt"))
        .await
        .unwrap_err();
    assert_eq!(clash.reason(), Some(Reason::AlreadyExists));
    assert_eq!(fake.sim("docs").get(&p("taken.txt")).unwrap(), "mine");

    // As inside a share: a folder is not copied in one step.
    fake.sim("media").mkdir(&p("folder")).unwrap();
    let folder = server
        .copy(&p("media/folder"), &p("docs/folder"))
        .await
        .unwrap_err();
    assert_eq!(folder.reason(), Some(Reason::IsAFolder));
    let missing = server
        .copy(&p("media/none"), &p("docs/none"))
        .await
        .unwrap_err();
    assert!(missing.is_not_found());
    assert_eq!(missing.path(), Some(&p("media/none")));
}

#[tokio::test]
async fn a_copy_that_fails_half_way_leaves_nothing_half_made() {
    let (server, fake) = two_shares();
    fake.sim("media").put(&p("a.txt"), "0123456789").unwrap();
    fake.sim("docs").set_ability(Ability::AtomicWrites, false);
    fake.sim("docs").inject(
        Fault::transient()
            .on(Op::Write)
            .once()
            .when(crate::backend::sim::When::Mid(4)),
    );
    let failed = server
        .copy(&p("media/a.txt"), &p("docs/a.txt"))
        .await
        .unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Unreachable);
    assert!(fake.sim("docs").files().is_empty(), "the stub was removed");
    assert_eq!(fake.sim("media").get(&p("a.txt")).unwrap(), "0123456789");
}

#[tokio::test]
async fn a_move_between_shares_is_a_copy_and_then_a_delete() {
    let (server, fake) = two_shares();
    fake.sim("media").put(&p("a.txt"), "one").unwrap();
    let moved = server
        .rename(&p("media/a.txt"), &p("docs/b.txt"))
        .await
        .unwrap();
    assert_eq!(moved.path, p("docs/b.txt"));
    assert_eq!(fake.sim("docs").get(&p("b.txt")).unwrap(), "one");
    assert!(fake.sim("media").files().is_empty());

    // A folder goes with everything in it, empty folders too.
    let media = fake.sim("media");
    media.put(&p("album/1.jpg"), "1").unwrap();
    media.put(&p("album/raw/2.dng"), "22").unwrap();
    media.mkdir(&p("album/empty")).unwrap();
    let moved = server
        .rename(&p("media/album"), &p("docs/pictures/album"))
        .await
        .unwrap();
    assert_eq!(moved.path, p("docs/pictures/album"));
    assert!(moved.is_folder());
    assert!(media.tree().is_empty(), "{:?}", media.tree());
    let docs = fake.sim("docs");
    assert_eq!(docs.get(&p("pictures/album/1.jpg")).unwrap(), "1");
    assert_eq!(docs.get(&p("pictures/album/raw/2.dng")).unwrap(), "22");
    assert!(docs.tree().contains_key(&p("pictures/album/empty")));

    // A move never replaces what is at the destination.
    media.put(&p("b.txt"), "other").unwrap();
    let clash = server
        .rename(&p("media/b.txt"), &p("docs/b.txt"))
        .await
        .unwrap_err();
    assert_eq!(clash.reason(), Some(Reason::AlreadyExists));
    assert_eq!(media.get(&p("b.txt")).unwrap(), "other");
    assert_eq!(docs.get(&p("b.txt")).unwrap(), "one");
    let missing = server
        .rename(&p("media/none"), &p("docs/none"))
        .await
        .unwrap_err();
    assert!(missing.is_not_found());
}

/// The timeout layer gives a rename one allowance. A move between shares
/// is many reads and writes, so under the layers it is cut off however
/// well it is going; above them each step has its own allowance.
#[tokio::test(start_paused = true)]
async fn under_the_layers_a_long_move_between_shares_is_done_above_them() {
    use crate::layer::{self, LayerConfig};
    use std::time::Duration;

    let config = LayerConfig::default().with_timeout(Duration::from_secs(1));
    let album = |fake: &Fake| {
        for n in 0..6 {
            fake.sim("media")
                .put(&p(&format!("album/{n}.jpg")), "picture")
                .unwrap();
        }
        // Every request to either share takes a third of the allowance.
        for name in ["media", "docs"] {
            fake.sim(name)
                .inject(Fault::delay(Duration::from_millis(300)));
        }
    };

    // Under the layers alone: the move is one rename, and it is cut off.
    let (server, fake) = two_shares();
    album(&fake);
    let under = layer::stack(Arc::new(server), &config);
    let cut = under
        .rename(&p("media/album"), &p("docs/album"))
        .await
        .unwrap_err();
    assert_eq!(cut.kind(), ErrorKind::Unreachable, "{cut}");
    assert_eq!(fake.sim("media").files().len(), 6, "the source is whole");

    // Above them: the same move, as slow, arrives.
    let (server, fake) = two_shares();
    fake.sim("media")
        .put(&p("film.mkv"), "a long film")
        .unwrap();
    album(&fake);
    let above = SmbServer::above_layers(layer::stack(Arc::new(server), &config));
    let moved = above
        .rename(&p("media/album"), &p("docs/album"))
        .await
        .unwrap();
    assert_eq!(moved.path, p("docs/album"));
    assert!(moved.is_folder());
    let copied = above
        .copy(&p("media/film.mkv"), &p("docs/film.mkv"))
        .await
        .unwrap();
    assert_eq!(copied.path, p("docs/film.mkv"));
    assert_eq!(fake.sim("docs").files().len(), 7);
    assert_eq!(fake.sim("media").files().len(), 1, "only the film stays");

    // Inside one share, and at the top, it is the server's own answer.
    let inside = above
        .rename(&p("docs/film.mkv"), &p("docs/film2.mkv"))
        .await
        .unwrap();
    assert_eq!(inside.path, p("docs/film2.mkv"));
    assert_share_level(
        &above
            .rename(&p("media"), &p("docs/media"))
            .await
            .unwrap_err(),
    );
    let folder = above
        .copy(&p("docs/album"), &p("media/album"))
        .await
        .unwrap_err();
    assert_eq!(folder.reason(), Some(Reason::IsAFolder));
}

#[tokio::test]
async fn a_move_that_fails_half_way_loses_nothing_and_leaves_no_litter() {
    let (server, fake) = two_shares();
    let media = fake.sim("media");
    media.put(&p("album/1.jpg"), "1").unwrap();
    media.put(&p("album/2.jpg"), "2").unwrap();
    media.put(&p("album/raw/3.dng"), "3").unwrap();
    let before = media.tree();
    // The third file cannot be written.
    fake.sim("docs").inject(
        Fault::fail(Error::quota("the disk is full"))
            .on(Op::Write)
            .at(&p("album/raw/3.dng")),
    );
    let failed = server
        .rename(&p("media/album"), &p("docs/album"))
        .await
        .unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Quota);
    // The source is whole, and what was copied before the failure is
    // taken away again.
    assert_eq!(media.tree(), before);
    assert!(
        fake.sim("docs").tree().is_empty(),
        "{:?}",
        fake.sim("docs").tree()
    );
}

#[tokio::test]
async fn a_source_that_cannot_be_deleted_keeps_its_copy_too() {
    let (server, fake) = two_shares();
    let media = fake.sim("media");
    media.put(&p("album/1.jpg"), "1").unwrap();
    media.put(&p("album/2.jpg"), "2").unwrap();
    media.inject(
        Fault::fail(Error::permission("read-only"))
            .on(Op::Delete)
            .at(&p("album/2.jpg")),
    );
    let failed = server
        .rename(&p("media/album"), &p("docs/album"))
        .await
        .unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Permission);
    // Everything is at the destination; the file that would not go is
    // still at the source, with its folder. Nothing exists nowhere.
    let docs = fake.sim("docs");
    assert_eq!(docs.get(&p("album/1.jpg")).unwrap(), "1");
    assert_eq!(docs.get(&p("album/2.jpg")).unwrap(), "2");
    assert_eq!(media.get(&p("album/2.jpg")).unwrap(), "2");
    assert!(media.get(&p("album/1.jpg")).is_none());
}

#[tokio::test]
async fn a_link_in_a_folder_stops_the_move_before_anything_is_copied() {
    let (server, fake) = two_shares();
    let media = fake.sim("media");
    media.put(&p("album/1.jpg"), "1").unwrap();
    media.add_link(&p("album/elsewhere")).unwrap();
    let before = media.tree();
    let refused = server
        .rename(&p("media/album"), &p("docs/album"))
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Unsupported);
    assert_eq!(media.tree(), before);
    assert!(fake.sim("docs").tree().is_empty());
}

// --- what it declares -------------------------------------------------------

#[tokio::test]
async fn the_whole_declares_what_is_true_of_every_share() {
    let (server, fake) = two_shares();
    let abilities = server.abilities();
    // Space belongs to a share, so the whole has none to report.
    assert!(!abilities.has(Ability::Usage));
    let usage = server.usage().await.unwrap_err();
    assert_eq!(usage.reason(), Some(Reason::MissingAbility));
    // Case-blind is the safe answer where shares may differ.
    assert!(!abilities.has(Ability::CaseSensitive));
    for ability in [
        Ability::Write,
        Ability::Rename,
        Ability::Copy,
        Ability::StableIds,
        Ability::EmptyFolders,
        Ability::RangeReads,
    ] {
        assert!(abilities.has(ability), "{ability:?}");
    }
    assert_eq!(
        server.changes(None).await.unwrap_err().reason(),
        Some(Reason::MissingAbility)
    );
    // The probe signs in and writes nothing anywhere.
    let report = server.probe().await.unwrap();
    assert_eq!(report.abilities, abilities);
    assert_eq!(fake.sign_ins.load(Ordering::SeqCst), 1);
    assert_eq!(fake.sim("media").calls() + fake.sim("docs").calls(), 0);
    assert_eq!(server.thumbnail(&RelPath::root(), 64).await.unwrap(), None);
}

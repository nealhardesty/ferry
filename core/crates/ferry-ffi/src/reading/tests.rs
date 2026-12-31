//! Where a document was left, over the boundary (SPEC §22.10).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::core::testing::{device_draft, started};
use crate::vaults::{VaultCipher, VaultCreateRequest};

fn at(page: u32, layout: ReadingLayout) -> ReadingPlace {
    ReadingPlace {
        layout,
        page,
        right_to_left: false,
        trim_margins: true,
        as_text: false,
        pages: 50,
        last_seen: page,
    }
}

#[test]
fn a_new_document_takes_the_layout_last_chosen_and_an_old_one_keeps_its_own() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let root = dir.path().join("books");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.pdf"), b"a").unwrap();
        let books = core
            .add_location(device_draft("Books", &root, false))
            .await
            .unwrap()
            .id;
        let new = core.reading_place(books, "a.pdf".into()).await.unwrap();
        assert_eq!((new.layout, new.page), (ReadingLayout::Continuous, 0));

        let read = at(12, ReadingLayout::Double);
        core.set_reading_place(books, "a.pdf".into(), read, true)
            .await
            .unwrap();
        assert_eq!(
            core.reading_place(books, "a.pdf".into()).await.unwrap(),
            read
        );
        let other = core.reading_place(books, "b.pdf".into()).await.unwrap();
        assert_eq!((other.layout, other.page), (ReadingLayout::Double, 0));

        // Turning a page of one that stands otherwise chooses nothing.
        core.set_reading_place(books, "b.pdf".into(), at(1, ReadingLayout::Single), false)
            .await
            .unwrap();
        let third = core.reading_place(books, "c.pdf".into()).await.unwrap();
        assert_eq!(third.layout, ReadingLayout::Double);

        assert_eq!(
            core.set_reading_bookmark(books, "a.pdf".into(), 7, true)
                .await
                .unwrap(),
            [7]
        );
        let under_way = core.reading_under_way(10).await.unwrap();
        let paths: Vec<_> = under_way.iter().map(|one| one.path.as_str()).collect();
        assert_eq!(paths, ["b.pdf", "a.pdf"]);
        assert_eq!((under_way[1].page, under_way[1].pages), (12, 50));
        core.remove_reading_under_way(books, "b.pdf".into())
            .await
            .unwrap();
        assert_eq!(core.reading_under_way(10).await.unwrap().len(), 1);
        core.rename(books, "a.pdf".into(), "z.pdf".into())
            .await
            .unwrap();
        assert_eq!(
            core.reading_place(books, "z.pdf".into()).await.unwrap(),
            read
        );
        assert_eq!(
            core.reading_bookmarks(books, "z.pdf".into()).await.unwrap(),
            [7]
        );
        // Only what is where it was: the app clears its cache by this.
        let kept = async || {
            let found = core.reading_documents().await.unwrap();
            let mut paths: Vec<_> = found.into_iter().map(|one| one.path).collect();
            paths.sort();
            paths
        };
        assert_eq!(kept().await, ["b.pdf", "z.pdf"]);
        core.forget_reading_place(books, "b.pdf".into())
            .await
            .unwrap();
        assert_eq!(kept().await, ["z.pdf"]);
        core.remove_location(books).await.unwrap();
        assert!(kept().await.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_document_in_a_vault_is_remembered_until_the_lock_and_never_on_the_device() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let storage = core
            .add_location(device_draft("Enc", &dir.path().join("enc"), true))
            .await
            .unwrap()
            .id;
        let vault = core
            .create_vault_with_cost(
                VaultCreateRequest {
                    location_id: storage,
                    name: "V".into(),
                    password: "pw".into(),
                    cipher: VaultCipher::AesGcm,
                    keep_password: false,
                    unattended: false,
                    lock_after_secs: None,
                },
                16,
            )
            .await
            .unwrap();
        let inside = vault.vault.location_id.unwrap();
        let read = at(30, ReadingLayout::Single);
        let path = || "secret-will.pdf".to_owned();
        core.set_reading_place(inside, path(), read, true)
            .await
            .unwrap();
        assert_eq!(core.reading_place(inside, path()).await.unwrap(), read);
        for _ in 0..5 {
            core.reading_pace(inside, path(), 60_000, 1).await.unwrap();
        }
        assert_eq!(
            core.reading_pace(inside, path(), 0, 0).await.unwrap(),
            Some(60_000)
        );
        assert!(core.reading_under_way(10).await.unwrap().is_empty());
        assert!(core.reading_documents().await.unwrap().is_empty());
        // It follows a rename in there, and is dropped with a deletion.
        shared_follow(&core, inside);
        // The choice made in there is not seen outside either.
        let outside = core.reading_place(storage, "x.pdf".into()).await.unwrap();
        assert_eq!(outside.layout, ReadingLayout::Continuous);
        let refused = core
            .set_reading_bookmark(inside, path(), 1, true)
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "browse.vault.not-kept");

        assert!(core.lock_vault(vault.vault.id).unwrap());
        // A page turned as it locked comes too late.
        core.set_reading_place(inside, path(), read, false)
            .await
            .unwrap();
        assert_eq!(core.reading_place(inside, path()).await.unwrap().page, 0);
        let pace = core.reading_pace(inside, path(), 60_000, 1).await.unwrap();
        assert_eq!(pace, None);

        // Not in the database's files, by its bytes.
        for entry in walk(dir.path()) {
            let bytes = std::fs::read(&entry).unwrap();
            assert!(
                !bytes.windows(11).any(|w| w == b"secret-will"),
                "{} names it",
                entry.display()
            );
        }
        Ok(())
    })
    .unwrap();
}

fn walk(top: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![top.to_owned()];
    while let Some(folder) = stack.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path)
            } else {
                found.push(path)
            }
        }
    }
    found
}

fn shared_follow(core: &Core, inside: i64) {
    let kept = &core.shared.vault_reading;
    let read = at(4, ReadingLayout::Double);
    let held = Held {
        place: read,
        pace: ReadingPace {
            ms: 60_000,
            pages: 1,
        },
    };
    for path in ["Notes/a.pdf", "Notes 2/a.pdf"] {
        kept.put(inside, path, read, || true);
        kept.add_pace(inside, path, 60_000, 1);
    }
    kept.follow((inside, "Notes"), (inside, "Old"));
    assert_eq!(kept.get(inside, "Old/a.pdf"), Some(held));
    assert_eq!(kept.get(inside, "Notes/a.pdf"), None);
    assert_eq!(kept.get(inside, "Notes 2/a.pdf"), Some(held));
    kept.forget(inside, "Old");
    assert_eq!(kept.get(inside, "Old/a.pdf"), None);
    // Out of the vault nothing is carried.
    kept.follow((inside, "Notes 2/a.pdf"), (inside + 1, "a.pdf"));
    assert_eq!(kept.get(inside + 1, "a.pdf"), None);
    assert_eq!(kept.get(inside, "Notes 2/a.pdf"), None);
}

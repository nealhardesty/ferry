//! The thumbnail seam, with an app that answers from a counter.

use std::sync::Arc;
use std::sync::Mutex;

use super::*;
use crate::core::testing::{device_draft, started};

#[derive(Default)]
struct Maker {
    asked: Mutex<Vec<ThumbnailRequest>>,
}

#[async_trait::async_trait]
impl ThumbnailMaker for Maker {
    async fn make(&self, request: ThumbnailRequest) -> Result<Option<ThumbnailImage>, FerryError> {
        self.asked.lock().unwrap().push(request.clone());
        if request.path.ends_with(".txt") {
            return Ok(None);
        }
        Ok(Some(ThumbnailImage {
            bytes: Some(vec![7; 32]),
            file: None,
            extension: "jpg".into(),
        }))
    }
}

#[test]
fn a_thumbnail_is_made_by_the_app_once_and_then_comes_from_the_cache() {
    let (core, dir) = started();
    let folder = dir.path().join("pics");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), b"not really").unwrap();
    let maker = Arc::new(Maker::default());
    crate::runtime::block_on(async {
        let location = core
            .add_location(device_draft("Pics", &folder, false))
            .await?
            .id;
        let ask = |path: &str, modified| {
            core.thumbnail(
                location,
                path.to_owned(),
                false,
                Some(10),
                Some(modified),
                None,
                0,
            )
        };
        assert_eq!(ask("a.jpg", 1).await?, None, "no maker yet");
        core.set_thumbnail_maker(maker.clone());
        let first = ask("a.jpg", 1).await?.expect("made");
        let cached = first.path.as_ref().expect("a device file's is on disk");
        assert_eq!(std::fs::read(cached).unwrap(), vec![7; 32]);
        assert_eq!(ask("a.jpg", 1).await?, Some(first));
        assert_eq!(
            maker.asked.lock().unwrap().len(),
            1,
            "the second came from the cache"
        );
        // A changed file gets a new one.
        ask("a.jpg", 2).await?.expect("made again");
        let asked = maker.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[0].pixels, 256);
        assert!(!asked[0].memory_only);
        assert!(
            asked[0]
                .local_path
                .as_ref()
                .unwrap()
                .ends_with("pics/a.jpg")
        );
        assert_eq!(ask("notes.txt", 1).await?, None);
        assert!(core.thumbnail_cache_bytes()? > 0);
        core.clear_thumbnails()?;
        assert_eq!(core.thumbnail_cache_bytes()?, 0);
        Ok(())
    })
    .unwrap();
}

// ------------------------------------------------ files not on this device

use ferry_store::backend::sim::{Op, SimStore};

use crate::thumb_source::tests::{photo, preview};
use crate::vaults::{VaultCipher, VaultCreateRequest};

/// An app that draws from whatever it is handed, and remembers what that
/// was.
#[derive(Default)]
struct Drawer {
    asked: Mutex<Vec<(ThumbnailRequest, Option<Vec<u8>>)>>,
    /// Answer with the path it was handed, as a careless app might.
    hand_back: bool,
}

#[async_trait::async_trait]
impl ThumbnailMaker for Drawer {
    async fn make(&self, request: ThumbnailRequest) -> Result<Option<ThumbnailImage>, FerryError> {
        let file = request
            .local_path
            .as_ref()
            .map(|path| std::fs::read(path).expect("the source is there while the app draws"));
        self.asked
            .lock()
            .unwrap()
            .push((request.clone(), file.clone()));
        if self.hand_back {
            return Ok(Some(ThumbnailImage {
                bytes: None,
                file: request.local_path,
                extension: "jpg".into(),
            }));
        }
        let Some(source) = file.or(request.source_bytes) else {
            return Ok(None);
        };
        Ok(Some(ThumbnailImage {
            bytes: Some(source[..source.len().min(64)].to_vec()),
            file: None,
            extension: "jpg".into(),
        }))
    }
}

/// A location on a server: a connection in the database, and the
/// simulated store in place of the network.
fn remote(core: &Core, sim: &Arc<SimStore>) -> i64 {
    let db = core.database();
    let connection = db
        .create_connection(
            &ferry_db::ConnectionSpec::new(ferry_db::ConnectionKind::WebDav, "NAS"),
            1,
        )
        .unwrap();
    let location = db
        .create_location(&ferry_db::LocationSpec::remote("NAS", connection.id, ""), 1)
        .unwrap()
        .id
        .0;
    core.shared.registry.attach(location, sim.clone());
    location
}

fn at(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn scratch_is_empty(dir: &std::path::Path) -> bool {
    let scratch = dir.join("Library/Caches/thumb-src");
    !scratch.exists() || std::fs::read_dir(scratch).unwrap().next().is_none()
}

#[test]
fn a_picture_on_a_server_gets_a_thumbnail_from_a_bounded_fetch() {
    let (core, dir) = started();
    let sim = Arc::new(SimStore::new());
    let inside = preview(true);
    let big = photo(true, 6, &inside, 9_000_000);
    let small = photo(false, 1, &inside, 20_000);
    sim.put(&at("big.jpg"), big.clone()).unwrap();
    sim.put(&at("small.JPG"), small.clone()).unwrap();
    sim.put(&at("drawing.png"), vec![3_u8; 70_000]).unwrap();
    sim.put(
        &at("bare.jpg"),
        [vec![0xFF, 0xD8], vec![9_u8; 9_000_000]].concat(),
    )
    .unwrap();
    sim.put(&at("film.mp4"), vec![1_u8; 50_000]).unwrap();
    sim.put(&at("empty.png"), Vec::new()).unwrap();
    let drawer = Arc::new(Drawer::default());
    crate::runtime::block_on(async {
        let location = remote(&core, &sim);
        core.set_thumbnail_maker(drawer.clone());
        let ask = |path: &str, large: bool, size: Option<u64>| {
            core.thumbnail(location, path.to_owned(), large, size, Some(1), None, 0)
        };
        let last = || drawer.asked.lock().unwrap().last().cloned().unwrap();

        // A 9 MB photograph: one read, of its head, finds the preview the
        // camera stored, turned the way the picture is.
        sim.take_log();
        let made = ask("big.jpg", false, Some(big.len() as u64))
            .await?
            .expect("made");
        assert!(made.path.is_some(), "not a vault's: it is cached on disk");
        let reads = sim.count(Op::Read);
        assert_eq!(reads, 1, "{:?}", sim.log());
        let (request, source) = last();
        let source = source.expect("handed over as a file");
        assert_eq!(source.len(), inside.len() + 36, "the preview, not the 9 MB");
        assert_eq!(crate::thumb_source::orientation(&source), Some(6));
        assert!(request.local_path.unwrap().ends_with(".jpg"));
        assert_eq!(request.source_bytes, None);
        assert!(!request.memory_only);
        assert!(
            scratch_is_empty(dir.path()),
            "the source is gone once drawn"
        );
        // Again: from the cache, with no fetch.
        ask("big.jpg", false, Some(big.len() as u64))
            .await?
            .expect("cached");
        assert_eq!(sim.count(Op::Read), reads);

        // The large size is not served by a 160-pixel preview, and 9 MB is
        // not downloaded for it: the app is handed nothing.
        assert_eq!(ask("big.jpg", true, Some(big.len() as u64)).await?, None);
        let (request, source) = last();
        assert_eq!(
            (request.local_path, source, request.pixels),
            (None, None, 1024)
        );
        assert_eq!(sim.count(Op::Read), reads, "nothing was fetched for it");

        // A small picture comes whole, whatever its type; the size is
        // asked of the store when the row had none.
        ask("small.JPG", false, None).await?.expect("made");
        assert_eq!(last().1, Some(small.clone()));
        ask("drawing.png", true, Some(70_000)).await?.expect("made");
        let (request, source) = last();
        assert_eq!(source, Some(vec![3_u8; 70_000]));
        assert!(request.local_path.unwrap().ends_with(".png"));

        // Too large, with no preview inside: its head is read and no more.
        let before = sim.count(Op::Read);
        assert_eq!(ask("bare.jpg", false, Some(9_000_002)).await?, None);
        assert_eq!(sim.count(Op::Read), before + 1);
        // Not a picture, or empty: nothing is read at all.
        let before = sim.count(Op::Read);
        assert_eq!(ask("film.mp4", false, Some(50_000)).await?, None);
        assert_eq!(ask("empty.png", false, Some(0)).await?, None);
        assert_eq!(sim.count(Op::Read), before);
        assert!(scratch_is_empty(dir.path()));
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_server_that_cannot_be_reached_fails_the_thumbnail_and_is_asked_again() {
    let (core, dir) = started();
    let sim = Arc::new(SimStore::new());
    sim.put(&at("a.png"), vec![3_u8; 1_000]).unwrap();
    crate::runtime::block_on(async {
        let location = remote(&core, &sim);
        let ask = || {
            core.thumbnail(
                location,
                "a.png".into(),
                false,
                Some(1_000),
                Some(1),
                None,
                0,
            )
        };

        // An app that answers with the temporary source itself has made
        // nothing: the file is the core's, and is removed.
        let careless = Arc::new(Drawer {
            hand_back: true,
            ..Drawer::default()
        });
        core.set_thumbnail_maker(careless.clone());
        assert_eq!(ask().await?, None);
        assert!(scratch_is_empty(dir.path()));
        core.clear_thumbnails()?;

        let drawer = Arc::new(Drawer::default());
        core.set_thumbnail_maker(drawer.clone());
        sim.fail_after(
            0,
            ferry_store::Error::new(ferry_store::ErrorKind::Unreachable, "gone"),
        );
        let failed = ask().await.unwrap_err();
        assert_eq!(failed.kind(), ErrorKind::Unreachable);
        assert!(
            drawer.asked.lock().unwrap().is_empty(),
            "the app was not asked"
        );
        assert!(scratch_is_empty(dir.path()));
        // Back again: the failure was not remembered.
        sim.clear_faults();
        assert!(ask().await?.is_some());
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_picture_inside_a_vault_is_handed_over_in_memory_and_nothing_is_written() {
    let (core, dir) = started();
    let marker = b"PLAINTEXT-MARKER-0123456789-PLAINTEXT".repeat(40);
    let drawer = Arc::new(Drawer::default());
    crate::runtime::block_on(async {
        let storage = core
            .add_location(device_draft("Enc", &dir.path().join("enc"), true))
            .await?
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
            .await?;
        let inside = vault.vault.location_id.unwrap();
        core.new_file(inside, String::new(), "secret.png".into(), marker.clone())
            .await?;
        core.set_thumbnail_maker(drawer.clone());
        let ask = || {
            core.thumbnail(
                inside,
                "secret.png".into(),
                false,
                Some(marker.len() as u64),
                Some(1),
                None,
                0,
            )
        };
        let made = ask().await?.expect("made");
        assert_eq!(made.path, None, "a vault's thumbnail is never a file");
        assert_eq!(made.bytes.as_deref(), Some(&marker[..64]));
        let (request, file) = drawer.asked.lock().unwrap()[0].clone();
        assert!(request.memory_only);
        assert_eq!((request.local_path, file), (None, None));
        assert_eq!(request.source_bytes, Some(marker.clone()));

        // Nothing decrypted is anywhere on disk: not a source, not a cache.
        fn holds(dir: &std::path::Path, needle: &[u8]) -> bool {
            std::fs::read_dir(dir).unwrap().flatten().any(|entry| {
                let path = entry.path();
                if path.is_dir() {
                    holds(&path, needle)
                } else {
                    std::fs::read(&path)
                        .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
                }
            })
        }
        assert!(!holds(dir.path(), b"PLAINTEXT-MARKER"));
        assert!(scratch_is_empty(dir.path()));

        // Locked, there is no thumbnail to be had, cached or otherwise.
        core.lock_vault(vault.vault.id)?;
        assert_eq!(ask().await.unwrap_err().kind(), ErrorKind::Locked);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

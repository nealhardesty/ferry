//! The thumbnail seam, with an app that answers from a counter.

use std::sync::Arc;
use std::sync::Mutex;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::core::{DeviceEnvironment, NetworkKind};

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
    // Pictures are fetched on Wi-Fi only unless a test says otherwise.
    on(core, NetworkKind::Wifi);
    location
}

fn on(core: &Core, network: NetworkKind) {
    core.report_environment(DeviceEnvironment {
        network,
        ..DeviceEnvironment::default()
    });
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

/// The first bytes of a JPEG, and enough after them to tell two apart.
fn jpeg(mark: u8, len: usize) -> Vec<u8> {
    let mut picture = vec![0xFF, 0xD8, 0xFF, 0xE0, mark];
    picture.resize(len.max(5), mark);
    picture
}

#[test]
fn a_store_that_draws_its_own_pictures_answers_and_the_app_is_not_asked() {
    let (core, dir) = started();
    let sim = Arc::new(SimStore::new());
    sim.put(&at("holiday.jpg"), vec![5_u8; 3_000_000]).unwrap();
    sim.put(&at("film.mp4"), vec![1_u8; 50_000]).unwrap();
    sim.put(&at("plain.png"), vec![3_u8; 2_000]).unwrap();
    sim.set_thumbnail(&at("holiday.jpg"), jpeg(1, 900));
    // A video has no bounded fetch at all, and still has the store's picture.
    sim.set_thumbnail(&at("film.mp4"), jpeg(2, 700));
    let drawer = Arc::new(Drawer::default());
    crate::runtime::block_on(async {
        let location = remote(&core, &sim);
        core.set_thumbnail_maker(drawer.clone());
        assert!(core.store_has_thumbnails(location).await?);
        let ask = |path: &str, size: u64| {
            core.thumbnail(
                location,
                path.to_owned(),
                false,
                Some(size),
                Some(1),
                None,
                0,
            )
        };
        sim.take_log();
        let made = ask("holiday.jpg", 3_000_000).await?.expect("the store's");
        let cached = made.path.expect("not a vault's: kept on disk");
        assert!(cached.ends_with(".jpg"), "{cached}");
        assert_eq!(std::fs::read(&cached).unwrap(), jpeg(1, 900));
        let film = ask("film.mp4", 50_000).await?.expect("the store's");
        assert_eq!(std::fs::read(film.path.unwrap()).unwrap(), jpeg(2, 700));
        assert_eq!(sim.count(Op::Read), 0, "no byte of either file was read");
        assert!(
            drawer.asked.lock().unwrap().is_empty(),
            "the app made neither"
        );
        // Again: from the cache.
        ask("holiday.jpg", 3_000_000).await?.expect("cached");

        // The store has none for this one: the bounded fetch and the app,
        // as for any other server.
        ask("plain.png", 2_000).await?.expect("the app's");
        assert_eq!(drawer.asked.lock().unwrap().len(), 1);
        assert_eq!(sim.count(Op::Read), 1);
        assert!(scratch_is_empty(dir.path()));

        // Asked directly: the picture, or `None`, and nothing is kept.
        let direct = core
            .store_thumbnail(location, "holiday.jpg".into(), true)
            .await?
            .expect("the store's");
        assert_eq!(
            (direct.bytes, direct.extension.as_str()),
            (jpeg(1, 900), "jpg")
        );
        assert_eq!(
            core.store_thumbnail(location, "plain.png".into(), false)
                .await?,
            None
        );
        let missing = core
            .store_thumbnail(location, "gone.jpg".into(), false)
            .await
            .unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_store_that_keeps_no_pictures_says_so_and_answers_none() {
    let (core, dir) = started();
    let folder = dir.path().join("pics");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), jpeg(1, 100)).unwrap();
    let sim = Arc::new(SimStore::new());
    sim.put(&at("a.jpg"), jpeg(1, 100)).unwrap();
    crate::runtime::block_on(async {
        let device = core
            .add_location(device_draft("Pics", &folder, false))
            .await?
            .id;
        let server = remote(&core, &sim);
        for location in [device, server] {
            assert!(!core.store_has_thumbnails(location).await?);
            assert_eq!(
                core.store_thumbnail(location, "a.jpg".into(), false)
                    .await?,
                None
            );
        }
        assert_eq!(
            core.store_has_thumbnails(9_999).await.unwrap_err().kind(),
            ErrorKind::NotFound
        );
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_vault_never_has_the_pictures_of_the_store_under_it() {
    let (core, _dir) = started();
    let sim = Arc::new(SimStore::new());
    let drawer = Arc::new(Drawer::default());
    crate::runtime::block_on(async {
        let storage = remote(&core, &sim);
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
        let secret = vec![4_u8; 1_500];
        core.new_file(inside, String::new(), "secret.png".into(), secret.clone())
            .await?;
        // The store under the vault now offers a picture of everything it
        // holds, and of the vault's own path for good measure.
        use ferry_store::StoreExt as _;
        for entry in sim.walk_all(&RelPath::root()).await? {
            sim.set_thumbnail(&entry.path, jpeg(9, 400));
        }
        sim.put(&at("secret.png"), jpeg(9, 400)).unwrap();
        sim.set_thumbnail(&at("secret.png"), jpeg(9, 400));
        assert!(
            core.store_has_thumbnails(storage).await?,
            "the store has them"
        );

        // Not through the vault: not by ability, not when asked directly,
        // and not as the answer to `thumbnail`.
        assert!(!core.store_has_thumbnails(inside).await?);
        assert_eq!(
            core.store_thumbnail(inside, "secret.png".into(), false)
                .await?,
            None
        );
        core.set_thumbnail_maker(drawer.clone());
        let ask = || {
            core.thumbnail(
                inside,
                "secret.png".into(),
                false,
                Some(secret.len() as u64),
                Some(1),
                None,
                0,
            )
        };
        let made = ask().await?.expect("made by the app");
        assert_eq!(made.path, None);
        assert_ne!(made.bytes.as_deref(), Some(&jpeg(9, 400)[..]));
        let (request, _) = drawer.asked.lock().unwrap()[0].clone();
        assert!(request.memory_only);
        assert_eq!(
            request.source_bytes,
            Some(secret.clone()),
            "drawn from what the vault decrypted"
        );

        // Locked: every thumbnail call is refused, the direct ones too.
        core.lock_vault(vault.vault.id)?;
        assert_eq!(ask().await.unwrap_err().kind(), ErrorKind::Locked);
        assert_eq!(
            core.store_thumbnail(inside, "secret.png".into(), false)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::Locked
        );
        assert_eq!(
            core.store_has_thumbnails(inside).await.unwrap_err().kind(),
            ErrorKind::Locked
        );

        // And while the app is locked nothing is served from any store.
        core.report_app_lock(true);
        assert_eq!(
            core.store_thumbnail(storage, "secret.png".into(), false)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::Locked
        );
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

/// Every way a thumbnail is fetched (the store's own picture, the preview
/// in a photograph, a whole small picture), for every choice of the
/// setting on every kind of network, and then the change that lets it go.
#[test]
fn remote_thumbnails_are_fetched_only_where_the_setting_allows() {
    let (core, dir) = started();
    let folder = dir.path().join("pics");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), jpeg(1, 100)).unwrap();
    let sim = Arc::new(SimStore::new());
    let big = photo(true, 1, &preview(true), 9_000_000);
    sim.put(&at("drawn.mp4"), vec![1_u8; 50_000]).unwrap();
    sim.set_thumbnail(&at("drawn.mp4"), jpeg(2, 700));
    sim.put(&at("photo.jpg"), big.clone()).unwrap();
    sim.put(&at("small.png"), vec![3_u8; 2_000]).unwrap();
    let sizes = [
        ("drawn.mp4", 50_000),
        ("photo.jpg", big.len() as u64),
        ("small.png", 2_000),
    ];
    let drawer = Arc::new(Drawer::default());
    crate::runtime::block_on(async {
        let device = core
            .add_location(device_draft("Pics", &folder, false))
            .await?
            .id;
        let location = remote(&core, &sim);
        core.set_thumbnail_maker(drawer.clone());
        let ask = |path: &str, size: u64| {
            let (core, path) = (Arc::clone(&core), path.to_owned());
            crate::runtime::handle().unwrap().spawn(async move {
                core.thumbnail(location, path, false, Some(size), Some(1), None, 0)
                    .await
            })
        };
        let choose = |value: &str| core.set_setting_text("thumbnails.remote".into(), value.into());
        use NetworkKind::{Cellular, Other, Unknown, Wifi, Wired};
        for (setting, network, fetched) in [
            ("wifi", Wifi, true),
            ("wifi", Wired, true),
            ("wifi", Cellular, false),
            ("wifi", Other, false),
            ("wifi", Unknown, false),
            ("always", Wifi, true),
            ("always", Cellular, true),
            ("always", Unknown, true),
            ("never", Wifi, false),
            ("never", Cellular, false),
        ] {
            let case = format!("{setting} on {network:?}");
            core.clear_thumbnails()?;
            choose(setting).await?;
            on(&core, network);
            sim.take_log();
            let rows: Vec<_> = sizes.iter().map(|(path, size)| ask(path, *size)).collect();
            // A file on the device has its picture whatever is chosen.
            let local = core
                .thumbnail(device, "a.jpg".into(), false, Some(100), Some(1), None, 0)
                .await?;
            assert!(local.is_some(), "{case}");
            if !fetched {
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                assert!(rows.iter().all(|row| !row.is_finished()), "{case}");
                assert!(sim.log().is_empty(), "{case}: {:?}", sim.log());
                let direct = core
                    .store_thumbnail(location, "drawn.mp4".into(), false)
                    .await
                    .unwrap_err();
                assert_eq!(direct.detail().code, "thumbnails.held", "{case}");
                // The same rows, still waiting, get their pictures when
                // Wi-Fi is back or the setting changes.
                if setting == "never" {
                    choose("always").await?;
                } else {
                    on(&core, Wifi);
                }
            }
            for row in rows {
                assert!(row.await.unwrap()?.is_some(), "{case}");
            }
            // And cached, they are shown under any choice.
            choose("never").await?;
            sim.take_log();
            for (path, size) in sizes {
                assert!(ask(path, size).await.unwrap()?.is_some(), "{case}");
            }
            assert!(sim.log().is_empty(), "{case}");
        }
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_row_that_waits_for_wifi_ends_when_the_core_stops() {
    let (core, _dir) = started();
    let sim = Arc::new(SimStore::new());
    sim.put(&at("small.png"), vec![3_u8; 2_000]).unwrap();
    crate::runtime::block_on(async {
        let location = remote(&core, &sim);
        core.set_thumbnail_maker(Arc::new(Drawer::default()));
        on(&core, NetworkKind::Cellular);
        let row = tokio::spawn({
            let core = Arc::clone(&core);
            async move {
                core.thumbnail(
                    location,
                    "small.png".into(),
                    false,
                    Some(2_000),
                    Some(1),
                    None,
                    0,
                )
                .await
            }
        });
        // Long enough for the row to have begun on a busy computer: one that
        // begins after the stop is told `core.stopped` instead.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert!(!row.is_finished());
        core.stop().await;
        let ended = row.await.unwrap().unwrap_err();
        assert_eq!(ended.kind(), ErrorKind::Cancelled);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_vault_uses_the_network_when_what_it_is_kept_on_does() {
    let (core, dir) = started();
    let folder = dir.path().join("pics");
    std::fs::create_dir_all(&folder).unwrap();
    let sim = Arc::new(SimStore::new());
    crate::runtime::block_on(async {
        let device = core
            .add_location(device_draft("Pics", &folder, false))
            .await?
            .id;
        let server = remote(&core, &sim);
        let db = core.database();
        let inside = |kept_on: i64| {
            let vault = db
                .create_vault(&ferry_db::VaultSpec::new(LocationId(kept_on), "Letters"), 1)
                .unwrap();
            db.create_location(&ferry_db::LocationSpec::vault("Letters", vault.id), 1)
                .unwrap()
                .id
        };
        let uses = |location| core.shared.uses_network(location);
        assert!(!uses(LocationId(device)));
        assert!(uses(LocationId(server)));
        assert!(!uses(inside(device)));
        let outer = inside(server);
        assert!(uses(outer));
        assert!(uses(inside(outer.0)), "a vault in a vault on a server");
        assert!(uses(LocationId(9_999)), "a doubt counts as the network");
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_row_that_scrolled_away_ends_its_wait_and_fetches_nothing_later() {
    let (core, _dir) = started();
    let sim = Arc::new(SimStore::new());
    sim.put(&at("small.png"), vec![3_u8; 2_000]).unwrap();
    crate::runtime::block_on(async {
        let location = remote(&core, &sim);
        core.set_thumbnail_maker(Arc::new(Drawer::default()));
        on(&core, NetworkKind::Cellular);
        let make = || {
            core.thumbnail_wait(
                location,
                "small.png".into(),
                false,
                Some(2_000),
                Some(1),
                None,
                0,
            )
        };
        let wait = make()?;
        let row = tokio::spawn({
            let wait = Arc::clone(&wait);
            async move { wait.answer().await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(!row.is_finished());
        wait.cancel();
        assert_eq!(row.await.unwrap().unwrap_err().kind(), ErrorKind::Cancelled);
        // Given up before it was asked: the same.
        let early = make()?;
        early.cancel();
        assert_eq!(
            early.answer().await.unwrap_err().kind(),
            ErrorKind::Cancelled
        );
        sim.take_log();
        on(&core, NetworkKind::Wifi);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        assert!(sim.log().is_empty(), "{:?}", sim.log());
        assert!(make()?.answer().await?.is_some());
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

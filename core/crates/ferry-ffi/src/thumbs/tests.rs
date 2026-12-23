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

//! Following the app's own folders when the system moves them, and the
//! handle to a folder the user picked (SPEC §8.1, SPEC §19.6).
//!
//! **An app's container moves.** iOS gives an app a new container path
//! after an update or a restore, so the absolute path of "On My iPhone",
//! and of a vault kept in it, is only good until then. A device
//! location's path is stored absolute, because for a folder the user
//! picked elsewhere nothing else is true. So the core remembers where its
//! own folders were when it last started, and when they are somewhere
//! else it rewrites the path of every device location that was inside
//! them, before anything opens one. The folder is the same folder, with
//! the same stable ID (SPEC §6.19), and every sync carries on.
//!
//! **A picked folder is reached through a bookmark** the platform issued
//! (a security-scoped bookmark on iOS). The core stores it and never
//! reads it. The app resolves it at launch, and when the platform says it
//! has gone stale, or resolves it to a new path, hands the new one back.

use std::path::Path;
use std::sync::Arc;

use ferry_db::{LocationId, LocationKind, Through};

use crate::convert::now_ms;
use crate::core::{Core, CoreConfig};
use crate::error::FerryError;
use crate::events::{Definition, Event};
use crate::locations::LocationRecord;
use crate::runtime;

/// Where each of the app's folders was at the last start.
const KEYS: [&str; 2] = ["core.documents_dir", "core.support_dir"];

/// `path` moved from under `old` to under `new`, when it was under `old`.
fn moved(path: &str, old: &str, new: &str) -> Option<String> {
    let (old, new) = (old.trim_end_matches('/'), new.trim_end_matches('/'));
    if old.is_empty() || old == new {
        return None;
    }
    let rest = path.strip_prefix(old)?;
    (rest.is_empty() || rest.starts_with('/')).then(|| format!("{new}{rest}"))
}

/// Rewrites device locations that were inside the app's folders when
/// those folders have moved since the last start. Returns how many.
///
/// A location is only moved to a folder that exists: if the new place
/// does not hold it, it is left as it was and will say it is missing,
/// which is true.
pub(crate) fn follow_the_container(
    db: &ferry_db::Db,
    config: &CoreConfig,
) -> Result<u32, FerryError> {
    let now = [config.documents_dir.as_str(), config.support_dir.as_str()];
    let mut count = 0;
    for (key, current) in KEYS.iter().zip(now) {
        let before = db.meta(key)?;
        if let Some(before) = before.as_deref().filter(|before| *before != current) {
            for location in db.locations()? {
                if location.kind != LocationKind::Device {
                    continue;
                }
                let Some(path) = moved(&location.root_path, before, current) else {
                    continue;
                };
                if !Path::new(&path).is_dir() {
                    continue;
                }
                let mut spec = location.spec.clone();
                spec.root_path = path;
                db.update_location(location.id, &spec, now_ms())?;
                count += 1;
            }
        }
        if before.as_deref() != Some(current) {
            db.set_meta(key, current)?;
        }
    }
    Ok(count)
}

#[uniffi::export]
impl Core {
    /// The platform's handle to a picked folder, as the app gave it: for
    /// the app to resolve at launch before the location is used. `None`
    /// for a location that has none.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn location_bookmark(&self, id: i64) -> Result<Option<Vec<u8>>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            Ok(shared.db.location(LocationId(id))?.bookmark.clone())
        })
        .await
    }

    /// Replaces a location's bookmark after the app resolved it and was
    /// told it is stale, and its path when the bookmark now resolves
    /// somewhere else. The location's open store is dropped, so the next
    /// use opens the folder where it is now.
    ///
    /// `path`, when given, replaces the path of a **device** location
    /// only; it is refused for any other kind.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unsupported`, code `location.path.not-device`.
    pub async fn update_location_bookmark(
        &self,
        id: i64,
        bookmark: Option<Vec<u8>>,
        path: Option<String>,
    ) -> Result<LocationRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let existing = shared.db.location(LocationId(id))?;
            let mut spec = existing.spec.clone();
            spec.bookmark = bookmark;
            let mut folders = Vec::new();
            let mut moving = None;
            if let Some(path) = path.filter(|path| *path != existing.root_path) {
                if existing.kind != LocationKind::Device {
                    return Err(FerryError::new(
                        crate::error::ErrorKind::Unsupported,
                        "location.path.not-device",
                    )
                    .with_message("only a folder on this device is found by a bookmark"));
                }
                // Its sync folders are folders of it: they move with it
                // (SPEC §6.21).
                for folder in shared.db.sub_locations(existing.id)? {
                    if let Some(at) = &folder.parent_path {
                        let moved = Path::new(&path).join(at).to_string_lossy().into_owned();
                        folders.push((folder.id, moved));
                    }
                }
                spec.root_path = path;
                moving = Some(shared.still_through(Through::Location(existing.id)).await?);
            }
            let updated = match moving {
                None => {
                    let updated = shared.db.update_location(existing.id, &spec, now_ms())?;
                    shared.registry.rebuild_location(id);
                    updated
                }
                // Another path may be the same folder, moved, or another
                // one (SPEC §6.19).
                Some(still) => {
                    shared.lead_elsewhere(still, Through::Location(existing.id), || {
                        Ok(shared
                            .db
                            .redirect_location(existing.id, &spec, &folders, now_ms())?)
                    })?
                }
            };
            shared.bus.emit(Event::DefinitionsChanged {
                what: Definition::Locations,
            });
            Ok(LocationRecord::from(&updated))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Tuning;
    use crate::core::testing::device_draft;
    use crate::files::ListRequest;
    use crate::services::Services;

    fn config(root: &Path) -> CoreConfig {
        let sub = |name: &str| root.join(name).to_string_lossy().into_owned();
        CoreConfig {
            documents_dir: sub("Documents"),
            support_dir: sub("Library/Application Support"),
            caches_dir: sub("Library/Caches"),
            temp_dir: sub("tmp"),
        }
    }

    async fn start(root: &Path) -> Arc<Core> {
        Core::start_with(config(root), Services::in_memory(), Tuning::default())
            .await
            .unwrap()
    }

    #[test]
    fn a_path_moves_only_when_it_was_inside() {
        assert_eq!(
            moved("/a/Documents", "/a/Documents", "/b/Documents").as_deref(),
            Some("/b/Documents")
        );
        assert_eq!(
            moved("/a/Documents/x/y", "/a/Documents/", "/b/Documents").as_deref(),
            Some("/b/Documents/x/y")
        );
        assert_eq!(
            moved("/a/Documents-old/x", "/a/Documents", "/b/Documents"),
            None
        );
        assert_eq!(moved("/elsewhere/x", "/a/Documents", "/b/Documents"), None);
        assert_eq!(
            moved("/a/Documents/x", "/a/Documents", "/a/Documents"),
            None
        );
        assert_eq!(moved("/a/x", "", "/b"), None);
    }

    /// Until 0.13.0 a working copy lay in the caches, which the system may
    /// clear (SPEC §9.3).
    #[test]
    fn working_copies_leave_the_caches_at_the_first_start() {
        let dir = tempfile::tempdir().unwrap();
        runtime::block_on(async {
            let core = start(dir.path()).await;
            let folder = dir.path().join("Documents");
            let id = core
                .add_location(device_draft("Files", &folder, true))
                .await?
                .id;
            core.stop().await;
            let old = dir.path().join("Library/Caches/ops/working/0a");
            std::fs::create_dir_all(&old).unwrap();
            std::fs::write(old.join("a.txt"), "my own words").unwrap();
            let about = format!(
                r#"{{"location":{id},"path":"a.txt","name":"a.txt","opened_at":0,"local_size":1,"local_modified":1}}"#
            );
            std::fs::write(old.join(".ferry-copy.json"), about).unwrap();

            let core = start(dir.path()).await;
            let copies = core.working_copies().await;
            assert_eq!(copies.len(), 1);
            assert!(copies[0].edited);
            let lasting = dir.path().join("Library/Application Support/Working/0a");
            assert_eq!(Path::new(&copies[0].local_path), lasting.join("a.txt"));
            assert!(!old.exists());
            core.stop().await;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn locations_in_the_apps_folders_follow_the_container_when_it_moves() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (
            dir.path().join("Container-1"),
            dir.path().join("Container-2"),
        );
        let outside = dir.path().join("picked-elsewhere");
        let (mine, vault_home, other) = runtime::block_on(async {
            let core = start(&old).await;
            let mine = core
                .add_location(device_draft("On My iPhone", &old.join("Documents"), true))
                .await?;
            let inner = core
                .add_location(device_draft(
                    "Vaults",
                    &old.join("Documents/vaults/a"),
                    true,
                ))
                .await?;
            let other = core
                .add_location(device_draft("Picked", &outside, true))
                .await?;
            core.write_small(mine.id, "note.txt".into(), b"here".to_vec(), true)
                .await?;
            core.stop().await;
            Ok::<_, FerryError>((mine, inner, other))
        })
        .unwrap();

        // An update: the system gives the app a new container.
        std::fs::rename(&old, &new).unwrap();
        runtime::block_on(async {
            let core = start(&new).await;
            let now = core.location(mine.id).await?;
            assert_eq!(now.path, new.join("Documents").to_string_lossy());
            assert_eq!(
                core.location(vault_home.id).await?.path,
                new.join("Documents/vaults/a").to_string_lossy()
            );
            // A folder picked somewhere else is where it was.
            assert_eq!(core.location(other.id).await?.path, other.path);
            assert_eq!(
                core.read_range(mine.id, "note.txt".into(), 0, 10).await?,
                b"here"
            );
            let listed = core
                .list(mine.id, String::new(), ListRequest::default())
                .await?;
            assert!(listed.entries.iter().any(|entry| entry.name == "note.txt"));
            core.stop().await;
            // Started again in the same place, nothing moves.
            let core = start(&new).await;
            assert_eq!(core.location(mine.id).await?.path, now.path);
            Ok::<_, FerryError>(())
        })
        .unwrap();
    }

    #[test]
    fn a_stale_bookmark_is_replaced_and_the_folder_found_where_it_is_now() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        runtime::block_on(async {
            let core = start(&dir.path().join("app")).await;
            let mut draft = device_draft("Picked", &first, true);
            draft.bookmark = Some(vec![1, 2, 3]);
            let added = core.add_location(draft).await?;
            assert!(added.has_bookmark);
            assert_eq!(core.location_bookmark(added.id).await?, Some(vec![1, 2, 3]));
            core.write_small(added.id, "a.txt".into(), b"a".to_vec(), true)
                .await?;
            // The user moved the folder; the platform resolves the
            // bookmark to the new place and says it is stale.
            std::fs::rename(&first, &second).unwrap();
            let updated = core
                .update_location_bookmark(
                    added.id,
                    Some(vec![9, 9]),
                    Some(second.to_string_lossy().into_owned()),
                )
                .await?;
            assert_eq!(updated.path, second.to_string_lossy());
            assert_eq!(core.location_bookmark(added.id).await?, Some(vec![9, 9]));
            assert_eq!(core.read_range(added.id, "a.txt".into(), 0, 5).await?, b"a");
            Ok::<_, FerryError>(())
        })
        .unwrap();
    }
}

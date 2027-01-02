//! File operations done by hand, and what Browse needs to show files
//! (SPEC §9, §16, §17).
//!
//! This is the *manual* half of the core. The sync engine is the automatic
//! half; the two share stores and the database and no code
//! (ARCHITECTURE §4), so a change to manual copying cannot change what a
//! sync does. This crate depends only on `ferry-store` and `ferry-db`.
//!
//! # Rules this crate keeps
//!
//! * **A file under its real name is always whole.** Where a store would
//!   show a half-written file, the bytes go to a hidden temporary name and
//!   are renamed into place (SPEC §6.6).
//! * **An existing file is never gone before its replacement is in
//!   place.** Replacing moves the old file aside, puts the new one in, and
//!   only then deletes the old.
//! * **A move deletes each source file only after its copy is verified**
//!   (SPEC §9.2). Interrupted anywhere, the file is in at least one place.
//! * **Nothing is replaced unasked.** A name that is taken is settled by
//!   the job's rule: ask, replace, keep both, or skip.
//! * **Copying across stores streams in 1 MB pieces**, so memory use does
//!   not grow with file size (SPEC §9.1).
//! * **An edit is saved against the version that was opened** (SPEC §9.3).
//!   If the file changed underneath, nothing is overwritten.
//! * **An archive cannot write outside the folder it is extracted into**,
//!   whatever its entries are called.
//! * Deleting by hand is permanent. Sync deletions always go to the sync's
//!   trash, and those are `ferry-engine`.
//!
//! # Setting up
//!
//! ```
//! # async fn demo() -> ferry_ops::OpsResult<()> {
//! use std::sync::Arc;
//! use ferry_db::{ClashPolicy, Db, LocationSpec};
//! use ferry_ops::{Config, ListRequest, Ops, OpsEvent, StoreMap};
//! use ferry_store::backend::sim::SimStore;
//! use ferry_store::{RelPath, Store, StoreExt};
//!
//! // `ferry-ffi` owns these three: the database, the way to open a store
//! // for a location, and the app's folders.
//! let db = Db::open_in_memory()?;
//! let photos = db.create_location(&LocationSpec::device("Photos", "/photos"), 0)?.id;
//! let backup = db.create_location(&LocationSpec::device("Backup", "/backup"), 0)?.id;
//! let stores = Arc::new(StoreMap::new());
//! let source: Arc<dyn Store> = Arc::new(SimStore::new());
//! source.write_bytes(&RelPath::new("2026/beach.jpg")?, "…".into()).await?;
//! stores.insert(photos, source);
//! stores.insert(backup, Arc::new(SimStore::new()));
//! # let data = std::env::temp_dir().join("ferry-ops-doc");
//! let ops = Ops::new(db, stores, Config::new(data));
//!
//! let mut events = ops.subscribe();
//! ops.start()?; // picks the queue up where the last launch left it
//!
//! // Browse: a folder, sorted as it remembers, from the cache when cached.
//! let listing = ops.list(ListRequest::new(photos, "2026")).await?;
//! assert_eq!(listing.items[0].name, "beach.jpg");
//!
//! // Operations: a job in the queue, watched through the events.
//! let job = ops.copy(photos, vec!["2026".into()], backup, "", ClashPolicy::Ask)?;
//! while let Some(event) = events.next().await {
//!     if let OpsEvent::JobChanged(changed) = event
//!         && changed.id == job.id
//!         && changed.state.is_finished()
//!     {
//!         break;
//!     }
//! }
//! assert_eq!(ops.stat(backup, "2026/beach.jpg").await?.size, Some(3));
//! # Ok(())
//! # }
//! # tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(demo()).unwrap();
//! ```
//!
//! # The calls behind each row of ARCHITECTURE §9.2
//!
//! Every call is asynchronous or returns at once; none blocks on a store.
//! Records are plain values. File content crosses only as a path, except
//! the small reads marked below (ARCHITECTURE §9.1).
//!
//! | Browse | Call |
//! |---|---|
//! | List | [`Ops::list`] with a [`ListRequest`]: sorted, paged, hidden files in or out, answered from the cache and checked in the background ([`OpsEvent::ListingRefreshed`]). [`Ops::open_listing`] streams a large folder's rows as they arrive |
//! | Merged list for a sync target | The same call with [`ListRequest::overlay`]: `ferry-ffi` asks the engine for the folder's [`Overlay`] and passes it in. Placeholders come back as rows whose [`Item::source`] says where opening goes |
//! | Stat | [`Ops::stat`]; [`Ops::measure`] for what is below a folder; [`Ops::checksum`] |
//! | Search | [`Ops::search`] returns a [`SearchStream`] of batches; dropping it cancels |
//! | Read to a file | [`Ops::open_file`] returns an [`OpenTask`]; progress is [`OpsEvent::OpenProgress`]. Small files: [`Ops::read_small`]. Saving back: [`Ops::save_working_copy`], [`Ops::write_small`] |
//! | Thumbnail | [`Ops::thumbnail`]; dropping the call cancels it. The app and the stores make the pictures through a [`ThumbnailProvider`] |
//! | Recents | [`Ops::note_recent`], [`Ops::recents`], [`Ops::remove_recent`], [`Ops::clear_recents`] |
//! | Favourites | [`Ops::add_favourite`], [`Ops::favourites`], [`Ops::remove_favourite`], [`Ops::reorder_favourites`] |
//! | Folder view settings | [`Ops::view`], [`Ops::folder_view`], [`Ops::set_folder_view`], [`Ops::set_show_hidden`] |
//! | A zip as a folder | [`Ops::list_archive`], [`Ops::open_archive_entry`] |
//!
//! | Operations | Call |
//! |---|---|
//! | Copy, move | [`Ops::copy`], [`Ops::move_items`], [`Ops::duplicate`] |
//! | Rename, new folder, new file | [`Ops::rename`], [`Ops::new_folder`], [`Ops::new_file`]: immediate, not queued (SPEC §9.1) |
//! | Delete | [`Ops::delete`], after a confirmation that states [`Ops::measure`]'s count |
//! | Compress, extract | [`Ops::compress`], [`Ops::extract`] |
//! | Verify | [`Ops::verify`]; the differences are in [`Ops::job_report`] |
//! | List jobs | [`Ops::jobs`], [`Ops::job`], [`Ops::queue_summary`], [`Ops::job_report`] |
//! | Pause, resume, cancel | [`Ops::pause`], [`Ops::resume`], [`Ops::cancel`]; a name clash is answered with [`Ops::answer_clash`] |
//!
//! Lifecycle: [`Ops::start`] after launch, [`Ops::shutdown`] before the
//! app is suspended, [`Ops::subscribe`] for the one stream of
//! [`OpsEvent`]s, [`Ops::set_files_at_once`] when the network changes.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod archive;
mod browse;
mod env;
mod error;
mod event;
mod immediate;
pub mod names;
mod open;
mod ops;
mod queue;
mod save;
mod search;
mod thumbs;
mod transfer;
mod types;

pub use archive::ArchiveListing;
pub use browse::{
    ListMode, ListRequest, Listing, ListingStream, Overlay, OverlayEntry, Placeholder,
    ResolvedView, SortSpec,
};
pub use env::{Clock, StoreMap, Stores, system_clock};
pub use error::{OpsError, OpsResult};
pub use event::{EventStream, OpsEvent};
pub use open::{OpenTask, SaveMode, SaveOutcome, SmallFile, WorkingCopy};
pub use ops::{CHUNK, Config, NEW_FILE_LIMIT, Ops, SMALL_READ_LIMIT};
pub use queue::{
    ClashChoice, ClashQuestion, DEVICE_FILES, Difference, DifferenceKind, Held, ItemFailure, Job,
    JobPhase, JobProgress, JobReport, Measure, MobileDataQuestion, NAMES_NOT_KEPT, QueueSummary,
};
pub use save::{SAVE_PIECE_LIMIT, SaveStream};
pub use search::{SearchBatch, SearchHit, SearchRequest, SearchStream};
pub use thumbs::{ThumbData, ThumbRequest, ThumbSize, Thumbnail, ThumbnailProvider};
pub use types::{FileStamp, Item, ItemKind, ItemRef, Mark};

// The types of the two crates below that appear in this crate's signatures,
// so a caller needs one import.
pub use ferry_db::{
    ClashPolicy, Favourite, FolderView, IconSize, LocationId, Page, PageRequest, Recent, SortKey,
    TransferId, TransferKind, TransferState, ViewKind,
};
pub use ferry_store::{CancelToken, ErrorKind};

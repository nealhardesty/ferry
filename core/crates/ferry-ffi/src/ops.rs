//! The manual half of the core, from `ferry-ops`: the transfer queue and
//! what Browse needs (ARCHITECTURE §9.2, "Browse" and "Operations";
//! SPEC §9, SPEC §17).
//!
//! `ferry-ops` does the work. This file is the seam: the way it opens a
//! location's store (through the core's registry, so a vault is a
//! location here too), its events on the core's one event stream, and
//! each call as plain records.
//!
//! Two sets of file calls exist, on purpose. The ones in `files.rs` act at
//! once on a path and are what the command-line tool uses. The ones here
//! go through the queue, which remembers jobs across a restart, runs two
//! at a time, pauses, resumes and asks about name clashes: they are what
//! the apps' Browse screens and Transfers sheet use.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use ferry_db::{LocationId, TransferId};
use ferry_ops::{ItemRef, OpsError, OpsEvent, Stores};
use ferry_store::{CancelToken, RelPath, Store};
use serde::Serialize;
use tokio::sync::Mutex;

use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::runtime;

/// Writes an enum that mirrors one of another crate, variant for variant,
/// with the conversions both ways.
macro_rules! mirror {
    ($(#[$meta:meta])* $name:ident = $from:path { $($(#[$vmeta:meta])* $variant:ident),* $(,)? }) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize, uniffi::Enum,
        )]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$vmeta])* $variant),* }

        impl From<$from> for $name {
            fn from(value: $from) -> Self {
                use $from as Theirs;
                match value { $(Theirs::$variant => Self::$variant),* }
            }
        }

        impl From<$name> for $from {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => Self::$variant),* }
            }
        }
    };
}
pub(crate) use mirror;

mirror!(
    /// What a job does.
    TransferKind = ferry_db::TransferKind {
        /// Copies a selection.
        Copy,
        /// Moves a selection: each file is deleted only after its copy is
        /// verified (SPEC §9.2).
        Move,
        /// Deletes a selection. There is no trash here.
        Delete,
        /// Makes a zip of a selection.
        Compress,
        /// Extracts a zip, or part of one.
        Extract,
        /// Compares two files or folders by content.
        Verify,
        /// A download handed to the system (ARCHITECTURE §9.4). Not used
        /// by the queue yet.
        Download,
        /// An upload handed to the system. Not used by the queue yet.
        Upload,
    }
);

mirror!(
    /// Where a job is in its life.
    TransferState = ferry_db::TransferState {
        /// Waiting for its turn.
        Queued,
        /// Working.
        Running,
        /// Paused by the user.
        Paused,
        /// The app ended while it ran. Resume it to carry on.
        Interrupted,
        /// Finished.
        Done,
        /// Stopped by a failure. `error_code` says which.
        Failed,
        /// Cancelled by the user.
        Cancelled,
    }
);

mirror!(
    /// What a job does when a name is already taken (SPEC §9.1).
    ClashPolicy = ferry_db::ClashPolicy {
        /// Stop and ask, with [`Event::TransferNeedsAnswer`].
        Ask,
        /// Replace what is there. The old file is gone only once the new
        /// one is in place.
        Replace,
        /// Keep both, the new one under a numbered name.
        KeepBoth,
        /// Leave what is there and skip the new one.
        Skip,
    }
);

mirror!(
    /// An answer to one name clash.
    ClashChoice = ferry_ops::ClashChoice {
        /// Replace what is there.
        Replace,
        /// Keep both.
        KeepBoth,
        /// Skip this one.
        Skip,
    }
);

mirror!(
    /// What a running job is doing.
    TransferPhase = ferry_ops::JobPhase {
        /// Not running.
        Idle,
        /// Walking the selection to learn what there is to do.
        Preparing,
        /// Copying, deleting or comparing.
        Working,
        /// Waiting for an answer to a name clash.
        Asking,
    }
);

mirror!(
    /// What a folder is sorted by.
    BrowseSortKey = ferry_db::SortKey {
        /// By name, numbers in their natural order.
        Name,
        /// By modified time.
        Date,
        /// By size.
        Size,
        /// By kind (the extension), then name.
        Kind,
    }
);

mirror!(
    /// How a folder is shown (SPEC §17.4).
    ViewKind = ferry_db::ViewKind {
        /// Rows.
        List,
        /// A grid of icons or thumbnails.
        Icons,
        /// An outline that opens in place.
        Tree,
        /// One picture at a time.
        Slideshow,
    }
);

mirror!(
    /// How large the icons are.
    IconSize = ferry_db::IconSize {
        /// Small.
        Small,
        /// Medium.
        Medium,
        /// Large.
        Large,
    }
);

mirror!(
    /// What an item is.
    ItemKind = ferry_ops::ItemKind {
        /// A file.
        File,
        /// A folder.
        Folder,
        /// A symbolic link. Shown, never followed.
        Link,
        /// Anything else.
        Other,
    }
);

mirror!(
    /// How two things differ, in a verify's report.
    DifferenceKind = ferry_ops::DifferenceKind {
        /// Only the first has it.
        OnlyInFirst,
        /// Only the second has it.
        OnlyInSecond,
        /// A file in one, a folder in the other.
        KindDiffers,
        /// The sizes differ.
        SizeDiffers,
        /// The same size, different content.
        ContentDiffers,
        /// One of the two could not be read, so nothing is known.
        Unreadable,
    }
);

/// The badge on a row inside a sync target (SPEC §17.2). Filled in once
/// the engine supplies a folder's overlay; `None` everywhere until then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ItemMark {
    /// The same on both sides.
    Synced,
    /// Changed here, not yet sent.
    WaitingToUpload,
    /// Changed there, not yet fetched.
    WaitingToDownload,
    /// In conflict.
    Conflict,
    /// A placeholder: in the hub, not on this device.
    NotOnThisDevice,
    /// Kept on this device and left out of the sync.
    KeptNotSyncing,
    /// Skipped by a filter or a rule.
    Skipped,
    /// A mark this build does not know.
    Other,
}

impl From<ferry_ops::Mark> for ItemMark {
    fn from(mark: ferry_ops::Mark) -> Self {
        use ferry_ops::Mark;
        match mark {
            Mark::Synced => Self::Synced,
            Mark::WaitingToUpload => Self::WaitingToUpload,
            Mark::WaitingToDownload => Self::WaitingToDownload,
            Mark::Conflict => Self::Conflict,
            Mark::NotOnThisDevice => Self::NotOnThisDevice,
            Mark::KeptNotSyncing => Self::KeptNotSyncing,
            Mark::Skipped => Self::Skipped,
            _ => Self::Other,
        }
    }
}

/// A file or folder, by where it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, uniffi::Record)]
pub struct ItemPlace {
    /// The location.
    pub location_id: i64,
    /// The path inside it.
    pub path: String,
}

impl From<ItemRef> for ItemPlace {
    fn from(place: ItemRef) -> Self {
        Self {
            location_id: place.location.0,
            path: place.path,
        }
    }
}

impl From<ItemPlace> for ItemRef {
    fn from(place: ItemPlace) -> Self {
        Self::new(LocationId(place.location_id), place.path)
    }
}

/// One row of a folder as Browse shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BrowseItem {
    /// The location.
    pub location_id: i64,
    /// The path inside it.
    pub path: String,
    /// The name.
    pub name: String,
    /// What it is.
    pub kind: ItemKind,
    /// The size in bytes. `None` for folders.
    pub size: Option<u64>,
    /// Modified, in Unix milliseconds.
    pub modified_ms: Option<i64>,
    /// A tag that changes when the content does.
    pub version: Option<String>,
    /// An identity that survives renames.
    pub store_id: Option<String>,
    /// Hidden: marked so by the store, or a dot-file.
    pub hidden: bool,
    /// Read-only.
    pub read_only: bool,
    /// The extension, lower case, without the dot. Empty for folders.
    pub extension: String,
    /// The sync badge, inside a sync target.
    pub mark: Option<ItemMark>,
    /// For a placeholder: where opening it reads from.
    pub source: Option<ItemPlace>,
    /// It is one of the favourites. Filled by [`Core::browse`] and for
    /// every hit of [`Core::search`]; a row from anywhere else (a clash
    /// question) leaves it `false`, and [`Core::is_favourite`] answers
    /// for those.
    #[uniffi(default = false)]
    #[serde(default)]
    pub is_favourite: bool,
    /// It is one of Ferry's own files in a folder a sync uses: a side's
    /// `.sync-trash`, or anything inside the trash (SPEC §17.5). An app
    /// leaves such a row out of a folder's list whatever the hidden-files
    /// switch says, and the file calls refuse to change it (code
    /// `files.ferry-own`). Filled by [`Core::browse`] and for every hit of
    /// [`Core::search`], by the same rule; `false` once the sync is
    /// removed, when they are files like any others.
    #[uniffi(default = false)]
    #[serde(default)]
    pub is_ferry_internal: bool,
    /// Something is under this name that cannot be read: a vault's file
    /// that was cut short by something other than Ferry (SPEC §10.4). Its
    /// kind is `Other`. An app shows it as damaged and offers to delete
    /// it; it cannot be opened, copied or moved out.
    #[uniffi(default = false)]
    #[serde(default)]
    pub is_damaged: bool,
    /// This folder is a share of a server: a row at the top of an SMB
    /// connection to all of a server's shares (SPEC §8.11). It is opened
    /// like any folder. It cannot be renamed, moved or deleted, and
    /// nothing can be made beside it (code
    /// `store.unsupported.share_level`), so an app draws it as a share
    /// and offers none of those. Filled by [`Core::browse`].
    #[uniffi(default = false)]
    #[serde(default)]
    pub is_share: bool,
    /// For a row of a folder iCloud keeps (SPEC §8.2): where its content
    /// is, and whether it has gone up. `None` everywhere else, and when
    /// iCloud could not say. A file that is `NotDownloaded` is a whole
    /// file with its true size: opening, copying or syncing it downloads
    /// it first, [`Core::cloud_download`] asks for it ahead of time, and
    /// [`Core::cloud_evict`] gives the space back. Filled by
    /// [`Core::browse`] only.
    #[uniffi(default = None)]
    #[serde(default)]
    pub cloud: Option<crate::cloud::CloudState>,
}

impl From<ferry_ops::Item> for BrowseItem {
    fn from(item: ferry_ops::Item) -> Self {
        Self {
            location_id: item.location.0,
            path: item.path,
            name: item.name,
            kind: item.kind.into(),
            size: item.size,
            modified_ms: item.modified,
            version: item.version,
            store_id: item.store_id,
            hidden: item.hidden,
            read_only: item.read_only,
            extension: item.extension,
            mark: item.mark.map(Into::into),
            source: item.source.map(Into::into),
            is_favourite: false,
            is_ferry_internal: false,
            is_damaged: item.damaged,
            is_share: false,
            cloud: None,
        }
    }
}

/// An order for a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BrowseSort {
    /// What to sort by.
    pub key: BrowseSortKey,
    /// Largest, newest or last first.
    pub descending: bool,
    /// Folders before files.
    pub folders_first: bool,
}

impl From<ferry_ops::SortSpec> for BrowseSort {
    fn from(sort: ferry_ops::SortSpec) -> Self {
        Self {
            key: sort.key.into(),
            descending: sort.descending,
            folders_first: sort.folders_first,
        }
    }
}

impl From<BrowseSort> for ferry_ops::SortSpec {
    fn from(sort: BrowseSort) -> Self {
        Self {
            key: sort.key.into(),
            descending: sort.descending,
            folders_first: sort.folders_first,
        }
    }
}

/// Where a listing may come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum BrowseMode {
    /// From the cache at once when the folder is cached, and checked
    /// against the store in the background:
    /// [`Event::ListingRefreshed`] says when to ask again.
    #[default]
    CacheThenRefresh,
    /// From the store, now. Pull-to-refresh.
    Refresh,
    /// From the cache or not at all. For a store that cannot be reached.
    CacheOnly,
}

/// How to list a folder for Browse.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BrowseRequest {
    /// The location.
    pub location_id: i64,
    /// The folder. Empty for the root.
    pub path: String,
    /// An order for this request. `None`: the one the folder remembers.
    #[uniffi(default = None)]
    pub sort: Option<BrowseSort>,
    /// Hidden files in or out. `None`: as the location remembers.
    #[uniffi(default = None)]
    pub show_hidden: Option<bool>,
    /// Cache or store.
    pub mode: BrowseMode,
    /// The first row wanted.
    #[uniffi(default = 0)]
    pub offset: u32,
    /// The most rows wanted.
    #[uniffi(default = 200)]
    pub limit: u32,
}

/// The view a folder resolves to: its own settings over the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FolderViewResolved {
    /// List, icons, tree or slideshow.
    pub view: ViewKind,
    /// The order.
    pub sort: BrowseSort,
    /// The icon size.
    pub icon_size: IconSize,
    /// Whether hidden files show.
    pub show_hidden: bool,
}

impl From<ferry_ops::ResolvedView> for FolderViewResolved {
    fn from(view: ferry_ops::ResolvedView) -> Self {
        Self {
            view: view.view.into(),
            sort: view.sort.into(),
            icon_size: view.icon_size.into(),
            show_hidden: view.show_hidden,
        }
    }
}

/// What one folder remembers about how it is shown. `None` in a field
/// means "as the default says" (SPEC §17.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, uniffi::Record)]
pub struct FolderViewSettings {
    /// List, icons, tree or slideshow.
    pub view: Option<ViewKind>,
    /// What to sort by.
    pub sort_key: Option<BrowseSortKey>,
    /// Largest, newest or last first.
    pub sort_descending: Option<bool>,
    /// Folders before files.
    pub folders_first: Option<bool>,
    /// The icon size.
    pub icon_size: Option<IconSize>,
    /// Whether hidden files show.
    pub show_hidden: Option<bool>,
}

/// One page of a folder, for Browse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BrowsePage {
    /// The location.
    pub location_id: i64,
    /// The folder.
    pub path: String,
    /// The rows of this page.
    pub items: Vec<BrowseItem>,
    /// How many rows the folder has, hidden ones left out if they are.
    pub total: u32,
    /// The first row of this page.
    pub offset: u32,
    /// The `offset` of the next page. `None` on the last.
    pub next_offset: Option<u32>,
    /// How many rows are hidden and were left out.
    pub hidden_count: u32,
    /// How many of `hidden_count` are Ferry's own files for a sync of
    /// this folder (SPEC §17.5): its `.sync-trash`, or,
    /// inside the trash, every one. A person never sees those, with
    /// hidden files shown or not, so "N hidden" on a screen is
    /// `hidden_count - hidden_ferry_own`. With hidden files shown both
    /// are 0, and the rows come marked `is_ferry_internal`.
    #[uniffi(default = 0)]
    pub hidden_ferry_own: u32,
    /// When the folder was listed from the store, in Unix milliseconds.
    pub listed_ms: i64,
    /// This came from the cache.
    pub from_cache: bool,
    /// The store is being asked now; [`Event::ListingRefreshed`] follows.
    pub refreshing: bool,
    /// Why the last check against the store failed, when it did. The rows
    /// are still the cached ones.
    pub refresh_error: Option<FerryError>,
    /// How the folder is shown.
    pub view: FolderViewResolved,
}

/// A place opened lately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RecentPlace {
    /// The location.
    pub location_id: i64,
    /// The path.
    pub path: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// When it was opened, in Unix milliseconds.
    pub opened_ms: i64,
}

/// A favourite, in the sidebar's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FavouritePlace {
    /// Names it to `remove` and `reorder`.
    pub id: i64,
    /// The location.
    pub location_id: i64,
    /// The path.
    pub path: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// Its name as shown.
    pub name: String,
}

/// What is below a selection: the count a delete confirmation states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SelectionSize {
    /// Files.
    pub files: u64,
    /// Folders.
    pub folders: u64,
    /// Bytes.
    pub bytes: u64,
}

/// A question a job is waiting on: this name is taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ClashQuestion {
    /// The job that asks.
    pub transfer_id: i64,
    /// What is arriving.
    pub incoming: BrowseItem,
    /// What is already there.
    pub existing: BrowseItem,
}

impl From<ferry_ops::ClashQuestion> for ClashQuestion {
    fn from(question: ferry_ops::ClashQuestion) -> Self {
        Self {
            transfer_id: question.job.0,
            incoming: question.incoming.into(),
            existing: question.existing.into(),
        }
    }
}

/// One job in the queue (SPEC §9.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TransferRecord {
    /// Its number.
    pub id: i64,
    /// What it does.
    pub kind: TransferKind,
    /// Where it is in its life.
    pub state: TransferState,
    /// What it is doing, while running.
    pub phase: TransferPhase,
    /// Where it reads from.
    pub source_location_id: Option<i64>,
    /// What was selected.
    pub source_paths: Vec<String>,
    /// Where it writes to.
    pub dest_location_id: Option<i64>,
    /// The folder, or the file, it writes to.
    pub dest_path: Option<String>,
    /// What it does when a name is taken.
    pub clash: ClashPolicy,
    /// Bytes moved.
    pub bytes_done: u64,
    /// Bytes to move, once known.
    pub bytes_total: Option<u64>,
    /// Files finished.
    pub files_done: u64,
    /// Files to do, once known.
    pub files_total: Option<u64>,
    /// The file being worked on.
    pub current: Option<String>,
    /// The clash it is waiting on, in the `Asking` phase.
    pub question: Option<ClashQuestion>,
    /// What it would send and receive over mobile data, when it waits, in
    /// the `Asking` phase, to be told that it may
    /// ([`Core::ask_before_large_transfers`]).
    #[uniffi(default = None)]
    pub mobile_data: Option<MobileDataQuestion>,
    /// Why it failed: a stable code.
    pub error_code: Option<String>,
    /// The path it failed at.
    pub error_path: Option<String>,
    /// When it was queued, in Unix milliseconds.
    pub created_ms: i64,
    /// When it first ran.
    pub started_ms: Option<i64>,
    /// When it finished.
    pub finished_ms: Option<i64>,
    /// Whether [`Core::resume_transfer`] would carry it on.
    pub can_resume: bool,
}

impl From<ferry_ops::Job> for TransferRecord {
    fn from(job: ferry_ops::Job) -> Self {
        Self {
            can_resume: job.can_resume(),
            id: job.id.0,
            kind: job.kind.into(),
            state: job.state.into(),
            phase: job.phase.into(),
            source_location_id: job.source.map(|id| id.0),
            source_paths: job.source_paths,
            dest_location_id: job.dest.map(|id| id.0),
            dest_path: job.dest_path,
            clash: job.clash.into(),
            bytes_done: job.bytes_done,
            bytes_total: job.bytes_total,
            files_done: job.files_done,
            files_total: job.files_total,
            current: job.current,
            question: job.question.map(Into::into),
            mobile_data: job.mobile_data.map(Into::into),
            error_code: job.error_code,
            error_path: job.error_path,
            created_ms: job.created_at,
            started_ms: job.started_at,
            finished_ms: job.finished_at,
        }
    }
}

/// A large transfer on mobile data, asked about before anything of it is
/// sent or received (SPEC §9.7). Continue is [`Core::use_mobile_data`],
/// Cancel is [`Core::cancel_transfer`]. The question goes away by itself,
/// with [`Event::TransferChanged`], when Wi-Fi is back or the setting
/// changes so that it need not be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct MobileDataQuestion {
    /// The job.
    pub transfer_id: i64,
    /// Bytes to send and receive. From one server to another counts twice:
    /// it passes through the device.
    pub bytes: u64,
    /// Files.
    pub files: u64,
    /// Files whose size the server does not say. With any, say "at least"
    /// `bytes`; when `bytes` is 0, say that the size is not known.
    pub unknown_files: u64,
    /// The job was stopped before and skips what it copied in full: say
    /// "at most" `bytes`.
    pub resumed: bool,
}

impl From<ferry_ops::MobileDataQuestion> for MobileDataQuestion {
    fn from(question: ferry_ops::MobileDataQuestion) -> Self {
        Self {
            transfer_id: question.job.0,
            bytes: question.bytes,
            files: question.files,
            unknown_files: question.unknown_files,
            resumed: question.resumed,
        }
    }
}

/// How far one job has got. Carried by [`Event::TransferProgress`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TransferProgress {
    /// The job.
    pub transfer_id: i64,
    /// What it is doing.
    pub phase: TransferPhase,
    /// Bytes moved.
    pub bytes_done: u64,
    /// Bytes to move, once known.
    pub bytes_total: Option<u64>,
    /// Files finished.
    pub files_done: u64,
    /// Files to do, once known.
    pub files_total: Option<u64>,
    /// The file being worked on.
    pub current: Option<String>,
}

/// The whole queue in one line, for the Transfers button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct QueueSummary {
    /// Jobs running.
    pub running: u32,
    /// Jobs waiting for their turn.
    pub queued: u32,
    /// Jobs paused, interrupted or waiting for an answer.
    pub held: u32,
    /// Bytes moved by the jobs that are not finished.
    pub bytes_done: u64,
    /// Bytes they will move, when every one knows.
    pub bytes_total: Option<u64>,
    /// Files finished.
    pub files_done: u64,
    /// Files to do, when every one knows.
    pub files_total: Option<u64>,
}

impl From<ferry_ops::QueueSummary> for QueueSummary {
    fn from(summary: ferry_ops::QueueSummary) -> Self {
        Self {
            running: summary.running,
            queued: summary.queued,
            held: summary.held,
            bytes_done: summary.bytes_done,
            bytes_total: summary.bytes_total,
            files_done: summary.files_done,
            files_total: summary.files_total,
        }
    }
}

/// One item a job could not do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TransferFailure {
    /// The item.
    pub path: String,
    /// Why.
    pub error: FerryError,
}

/// One difference a verify found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TransferDifference {
    /// The path, relative to the two things compared.
    pub path: String,
    /// How they differ.
    pub kind: DifferenceKind,
}

/// What a job did, item by item. Kept in memory for the last fifty jobs:
/// after a restart a job still shows its first error and its counts, not
/// this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TransferReport {
    /// Items done.
    pub handled: u64,
    /// Items skipped.
    pub skipped: u64,
    /// How many failed. The list below holds the first of them.
    pub failure_count: u64,
    /// The failures.
    pub failures: Vec<TransferFailure>,
    /// How many differences a verify found.
    pub difference_count: u64,
    /// The differences.
    pub differences: Vec<TransferDifference>,
    /// How many items a verify found the same.
    pub same: u64,
    /// What the job made: the zip, the extracted folder, the duplicate.
    pub created: Option<ItemPlace>,
}

/// One page of the queue, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TransferPage {
    /// The jobs.
    pub transfers: Vec<TransferRecord>,
    /// Pass as `after` for the next page. `None` on the last.
    pub next: Option<i64>,
}

/// A hit of a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SearchHit {
    /// What was found: a row as [`Core::browse`] would give it for the
    /// folder it is in, with the same sync mark, `is_favourite`,
    /// `is_ferry_internal` and `is_damaged` (SPEC §17.5). A hit that is
    /// one of Ferry's own files is marked, not left out: the app leaves
    /// it out of what it shows, by the same test it uses for a folder.
    pub item: BrowseItem,
    /// Found in the cache, not yet confirmed against the store. A hit
    /// that turns out stale is named in a later batch's `retracted`.
    pub from_cache: bool,
}

/// What a search found since the last batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SearchBatch {
    /// New hits.
    pub hits: Vec<SearchHit>,
    /// Paths of earlier hits that are no longer there: take them out.
    pub retracted: Vec<String>,
    /// The search has finished.
    pub done: bool,
    /// A folder that could not be searched, when there was one.
    pub error: Option<FerryError>,
}

/// A search in progress (SPEC §17.3). Ask for batches until one says
/// `done`; cancel it, or drop it, to stop.
#[derive(uniffi::Object)]
pub struct SearchRun {
    /// `None` once the search was cancelled: dropping the stream is what
    /// stops the walk.
    stream: Mutex<Option<ferry_ops::SearchStream>>,
    cancelled: tokio_util::sync::CancellationToken,
    /// For the marks on each hit. A search outlives nothing: when the
    /// core has gone its hits come bare.
    shared: Weak<Shared>,
}

impl std::fmt::Debug for SearchRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SearchRun")
    }
}

#[uniffi::export]
impl SearchRun {
    /// The next batch of hits, as soon as there is one. `None` once the
    /// search is over.
    pub async fn next_batch(self: Arc<Self>) -> Option<SearchBatch> {
        let run = Arc::clone(&self);
        let batch = runtime::run(async move {
            let mut stream = run.stream.lock().await;
            let next = match stream.as_mut() {
                None => None,
                Some(search) => tokio::select! {
                    // In this order: a cancelled search brings nothing more.
                    biased;
                    () = run.cancelled.cancelled() => None,
                    batch = search.next_batch() => batch,
                },
            };
            if next.is_none() {
                *stream = None;
            }
            Ok(next)
        })
        .await
        .ok()
        .flatten()?;
        let mut hits: Vec<SearchHit> = batch
            .hits
            .into_iter()
            .map(|hit| SearchHit {
                item: hit.item.into(),
                from_cache: hit.from_cache,
            })
            .collect();
        if let Some(shared) = self.shared.upgrade() {
            shared.decorate_hits(&mut hits);
        }
        Some(SearchBatch {
            hits,
            retracted: batch.retracted,
            done: batch.done,
            error: batch.error.map(Into::into),
        })
    }

    /// Stops the search. The batch being waited for ends it.
    pub fn cancel(&self) {
        self.cancelled.cancel();
    }
}

impl From<OpsError> for FerryError {
    /// The codes are the store's (`store.conflict.already_exists`): most
    /// of these errors are a store's, passed through, and the ones the
    /// queue makes itself use the same form.
    fn from(error: OpsError) -> Self {
        let kind = crate::convert::kind_of(error.kind);
        let code = crate::codes::stable(format!("store.{}", error.code));
        let mut out = FerryError::new(kind, &code)
            .with_retryable(error.retryable)
            .with_message(error.message);
        if let Some(path) = error.path {
            out = out.with_path(path);
        }
        out
    }
}

/// How `ferry-ops` opens a location: through the core's registry, with
/// its layers, its cached connection and, for a vault, its keys.
pub(crate) struct CoreStores(pub(crate) Weak<Shared>);

#[ferry_store::async_trait]
impl Stores for CoreStores {
    async fn store(&self, location: LocationId) -> ferry_store::Result<Arc<dyn Store>> {
        let Some(shared) = self.0.upgrade() else {
            return Err(ferry_store::Error::new(
                ferry_store::ErrorKind::Cancelled,
                "the core has stopped",
            ));
        };
        // The queue speaks the store's errors. The kind survives; a
        // locked vault stays `Locked`, which the queue treats as waiting,
        // not failed.
        shared
            .store(location.0)
            .await
            .map_err(|error| store_error(&error))
    }

    /// A device folder's files are real files: they open in place.
    fn local_path(&self, location: LocationId, path: &RelPath) -> Option<PathBuf> {
        let shared = self.0.upgrade()?;
        let found = shared.db.location(location).ok()?;
        // A file iCloud keeps may not be on the device, and is read only
        // under coordination: it is fetched through its store like a
        // server's, never opened in place (SPEC §8.2).
        (found.kind == ferry_db::LocationKind::Device && !shared.is_cloud_location(location.0))
            .then(|| PathBuf::from(&found.root_path).join(path.as_str()))
    }

    /// A server, or a vault that is kept on one. A location that cannot be
    /// looked up counts as one, so that a doubt never spends mobile data.
    fn uses_network(&self, location: LocationId) -> bool {
        self.0
            .upgrade()
            .is_none_or(|shared| shared.uses_network(location))
    }

    /// The inside of a vault: a job on it stores no path (SPEC §10.5).
    /// A location that cannot be looked up is treated as one, so that a
    /// doubt never writes a name down.
    fn keeps_names_private(&self, location: LocationId) -> bool {
        let Some(shared) = self.0.upgrade() else {
            return true;
        };
        shared
            .db
            .location(location)
            .map_or(true, |found| found.kind == ferry_db::LocationKind::Vault)
    }

    /// A vault's listings are kept here, in memory, and not by
    /// `ferry-ops`: they go the moment the queue says the folder changed,
    /// so a list asked for as the job ends shows what the job did.
    fn folder_changed(&self, location: LocationId, path: &str, below: bool) {
        if let Some(shared) = self.0.upgrade() {
            shared.listings.forget_folder(location.0, path, below);
        }
    }

    fn item_moved(&self, from: (LocationId, &str), to: (LocationId, &str), favourites: bool) {
        if let Some(shared) = self.0.upgrade() {
            shared
                .vault_reading
                .follow((from.0.0, from.1), (to.0.0, to.1));
            if favourites {
                shared.favourites_changed();
            }
        }
    }

    fn item_deleted(&self, location: LocationId, path: &str, favourites: bool) {
        if let Some(shared) = self.0.upgrade() {
            shared.vault_reading.forget(location.0, path);
            if favourites {
                shared.favourites_changed();
            }
        }
    }
}

/// One of the core's errors as a store's, for the crates that speak
/// those. The kind survives.
pub(crate) fn store_error(error: &FerryError) -> ferry_store::Error {
    let detail = error.detail();
    let untrusted = detail.code == crate::codes::TLS_UNTRUSTED;
    let tailscale_off = detail.code == crate::codes::TAILSCALE_OFF;
    let not_picked = detail.code == crate::codes::FOLDER_NOT_PICKED;
    let out = ferry_store::Error::new(
        store_kind(error.kind()),
        detail.message.unwrap_or(detail.code),
    );
    if not_picked {
        // A run waits for the person who picks it (SPEC §13).
        out.with_reason(ferry_store::Reason::FolderNotPicked)
            .with_retryable(false)
    } else if untrusted {
        // The one reason the app must still recognise on the way back up
        // (SPEC §8.7).
        out.with_reason(ferry_store::Reason::UntrustedCertificate)
            .with_retryable(false)
    } else if tailscale_off {
        // And the one the engine must: a run waits for Tailscale, it
        // does not fail to reach a server (SPEC §8.8).
        out.with_reason(ferry_store::Reason::TailscaleOff)
            .with_retryable(false)
    } else {
        out
    }
}

pub(crate) const fn store_kind(kind: ErrorKind) -> ferry_store::ErrorKind {
    use ferry_store::ErrorKind as Store;
    match kind {
        ErrorKind::Auth => Store::Auth,
        ErrorKind::Unreachable => Store::Unreachable,
        ErrorKind::NotFound => Store::NotFound,
        ErrorKind::Permission => Store::Permission,
        ErrorKind::Conflict => Store::Conflict,
        ErrorKind::Unsupported => Store::Unsupported,
        ErrorKind::Corrupt => Store::Corrupt,
        ErrorKind::Quota => Store::Quota,
        ErrorKind::Locked => Store::Locked,
        ErrorKind::Cancelled => Store::Cancelled,
        ErrorKind::Internal => Store::Internal,
    }
}

/// Starts the queue and puts its events on the core's stream.
pub(crate) fn start(shared: &Arc<Shared>) -> Result<(), FerryError> {
    let mut events = shared.ops.subscribe();
    shared.ops.start()?;
    let core = Arc::downgrade(shared);
    let stop = shared.root.clone();
    shared.tasks.spawn(async move {
        loop {
            let event = tokio::select! {
                () = stop.cancelled() => return,
                event = events.next() => event,
            };
            let (Some(event), Some(core)) = (event, core.upgrade()) else {
                return;
            };
            if let OpsEvent::OpenProgress {
                task,
                bytes_done,
                bytes_total,
            } = &event
            {
                if let Some(job) = core.working.job_of(*task) {
                    core.bus.emit(Event::OpenProgress {
                        job,
                        bytes_done: *bytes_done,
                        bytes_total: *bytes_total,
                    });
                }
                continue;
            }
            if let OpsEvent::FolderChanged { location, .. } = &event {
                // A job wrote there: a change for the syncs that carry
                // the folder (SPEC §5.3, "on change").
                core.note_change(location.0, None);
            }
            if let Some(event) = translate(event) {
                core.bus.emit(event);
            }
        }
    });
    Ok(())
}

fn translate(event: OpsEvent) -> Option<Event> {
    Some(match event {
        OpsEvent::JobChanged(job) => Event::TransferChanged {
            transfer: job.into(),
        },
        OpsEvent::JobProgress(progress) => Event::TransferProgress {
            progress: TransferProgress {
                transfer_id: progress.job.0,
                phase: progress.phase.into(),
                bytes_done: progress.bytes_done,
                bytes_total: progress.bytes_total,
                files_done: progress.files_done,
                files_total: progress.files_total,
                current: progress.current,
            },
        },
        OpsEvent::JobItemFailed { job, failure } => Event::TransferItemFailed {
            transfer_id: job.0,
            failure: TransferFailure {
                path: failure.path,
                error: failure.error.into(),
            },
        },
        OpsEvent::JobNeedsAnswer(question) => Event::TransferNeedsAnswer {
            question: question.into(),
        },
        OpsEvent::QueueProgress(summary) => Event::QueueProgress {
            summary: summary.into(),
        },
        OpsEvent::FolderChanged { location, path } => Event::FolderChanged {
            location_id: location.0,
            path,
        },
        OpsEvent::ListingRefreshed {
            location,
            path,
            changed,
        } => Event::ListingRefreshed {
            location_id: location.0,
            path,
            changed,
        },
        OpsEvent::ListingRefreshFailed {
            location,
            path,
            error,
        } => Event::ListingRefreshFailed {
            location_id: location.0,
            path,
            error: error.into(),
        },
        OpsEvent::Lagged { missed } => Event::Missed { count: missed },
        // Handled by the caller, which knows the handle's number.
        _ => return None,
    })
}

impl Shared {
    /// Tells every list of favourites on screen to read them again. An
    /// iPad's sidebar never leaves the screen, so it has no other moment
    /// at which to look.
    fn favourites_changed(&self) {
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Favourites,
        });
    }

    /// Whether a location is the inside of a vault. Nothing that names
    /// what is in one may be written down (SPEC §10.5), and `ferry-ops`
    /// keeps listings in the database, so Browse goes round it there.
    pub(crate) fn is_inside_vault(&self, location_id: i64) -> Result<bool, FerryError> {
        Ok(self.db.location(LocationId(location_id))?.kind == ferry_db::LocationKind::Vault)
    }

    /// A page of a folder inside a vault, from memory and the store only.
    async fn browse_vault(
        self: &Arc<Self>,
        request: BrowseRequest,
    ) -> Result<BrowsePage, FerryError> {
        let location = LocationId(request.location_id);
        let fresh = request.mode == BrowseMode::Refresh && request.offset == 0;
        let entries = self
            .entries_in_memory(request.location_id, &request.path, fresh)
            .await?;
        // One view for the whole vault: a folder's own would put its
        // name in the database.
        let mut view = self.ops.view(location, "")?;
        if let Some(sort) = request.sort {
            view.sort = sort.into();
        }
        if let Some(show) = request.show_hidden {
            view.show_hidden = show;
        }
        let (mut hidden_count, mut hidden_reserved) = (0_u32, 0_u32);
        let mut items: Vec<BrowseItem> = Vec::with_capacity(entries.len());
        for entry in entries.iter() {
            if ferry_ops::names::is_temporary(&entry.name) {
                continue;
            }
            if entry.hidden && !view.show_hidden {
                hidden_count += 1;
                if ferry_store::own::is_sync_reserved_name(&entry.name) {
                    hidden_reserved += 1;
                }
                continue;
            }
            let folder = entry.kind == crate::files::EntryKind::Folder;
            items.push(BrowseItem {
                location_id: request.location_id,
                path: entry.path.clone(),
                name: entry.name.clone(),
                kind: match entry.kind {
                    crate::files::EntryKind::File => ItemKind::File,
                    crate::files::EntryKind::Folder => ItemKind::Folder,
                    crate::files::EntryKind::Link => ItemKind::Link,
                    crate::files::EntryKind::Other => ItemKind::Other,
                },
                size: entry.size,
                modified_ms: entry.modified_ms,
                version: entry.version.clone(),
                store_id: entry.store_id.clone(),
                hidden: entry.hidden,
                read_only: entry.read_only,
                extension: if folder {
                    String::new()
                } else {
                    ferry_ops::names::extension(&entry.name)
                },
                mark: None,
                source: None,
                is_favourite: false,
                is_ferry_internal: false,
                is_damaged: entry.damaged,
                is_share: entry.share,
                cloud: None,
            });
        }
        // A vault that is a sync's target shows the engine's marks and
        // placeholders like any other target.
        if request.mode != BrowseMode::CacheOnly
            && let Some(overlay) = self
                .overlay_for(request.location_id, &request.path, fresh)
                .await
        {
            for entry in overlay.entries {
                if let Some(item) = items.iter_mut().find(|item| item.name == entry.name) {
                    item.mark = Some(entry.mark.into());
                } else if let Some(placeholder) = entry.placeholder {
                    let folder = placeholder.kind == ferry_ops::ItemKind::Folder;
                    items.push(BrowseItem {
                        location_id: request.location_id,
                        path: if request.path.is_empty() {
                            entry.name.clone()
                        } else {
                            format!("{}/{}", request.path, entry.name)
                        },
                        kind: placeholder.kind.into(),
                        size: placeholder.size,
                        modified_ms: placeholder.modified,
                        version: None,
                        store_id: None,
                        hidden: entry.name.starts_with('.'),
                        read_only: true,
                        extension: if folder {
                            String::new()
                        } else {
                            ferry_ops::names::extension(&entry.name)
                        },
                        mark: Some(entry.mark.into()),
                        source: Some(placeholder.source.into()),
                        is_favourite: false,
                        is_ferry_internal: false,
                        is_damaged: false,
                        is_share: false,
                        cloud: None,
                        name: entry.name,
                    });
                }
            }
        }
        sort_rows(&mut items, view.sort);
        let total = u32::try_from(items.len()).unwrap_or(u32::MAX);
        let offset = request.offset.min(total);
        let mut page: Vec<BrowseItem> = items
            .into_iter()
            .skip(offset as usize)
            .take(clamp(request.limit) as usize)
            .collect();
        self.decorate(request.location_id, &request.path, &mut page);
        let end = offset + u32::try_from(page.len()).unwrap_or(0);
        let hidden_ferry_own = self.hidden_ferry_own(
            request.location_id,
            &request.path,
            hidden_count,
            hidden_reserved,
        );
        Ok(BrowsePage {
            location_id: request.location_id,
            path: request.path,
            items: page,
            total,
            offset,
            next_offset: (end < total).then_some(end),
            hidden_ferry_own,
            hidden_count,
            listed_ms: crate::convert::now_ms(),
            from_cache: false,
            refreshing: false,
            refresh_error: None,
            view: view.into(),
        })
    }

    /// Gives the hits of a search what a folder's rows are given
    /// ([`decorate`](Self::decorate)): the mark from the last run's
    /// record, the favourite flag, and the mark on Ferry's own files.
    /// Each hit is treated as a row of the folder it is in, so a hit and
    /// the same file in a listing always agree (SPEC §17.5). Database
    /// reads only, once for each folder that has a hit.
    pub(crate) fn decorate_hits(&self, hits: &mut [SearchHit]) {
        let mut folders: std::collections::BTreeMap<(i64, String), Vec<usize>> =
            std::collections::BTreeMap::new();
        for (at, hit) in hits.iter().enumerate() {
            let folder = parent_of(&hit.item.path).to_owned();
            folders
                .entry((hit.item.location_id, folder))
                .or_default()
                .push(at);
        }
        for ((location, folder), members) in folders {
            let mut rows: Vec<BrowseItem> =
                members.iter().map(|at| hits[*at].item.clone()).collect();
            self.decorate(location, &folder, &mut rows);
            for (at, row) in members.into_iter().zip(rows) {
                hits[at].item = row;
            }
        }
    }

    /// Takes the finished jobs that touched a location off the list: the
    /// queue's rows name the files they moved, and a vault's names are
    /// not to outlive its unlocking more than they must.
    pub(crate) fn forget_transfers_of(&self, location_id: i64) {
        let mut after = None;
        loop {
            let Ok(page) = self.ops.jobs(ferry_db::PageRequest { after, limit: 200 }) else {
                return;
            };
            for job in &page.items {
                let touches = job.source.is_some_and(|id| id.0 == location_id)
                    || job.dest.is_some_and(|id| id.0 == location_id);
                if touches && job.state.is_finished() {
                    let _ = self.ops.remove_job(job.id);
                }
            }
            match page.next {
                Some(next) => after = Some(next),
                None => return,
            }
        }
    }
}

/// The order Browse shows a folder in: `ferry-ops`'s, for the rows that
/// never go through it.
fn sort_rows(items: &mut [BrowseItem], sort: ferry_ops::SortSpec) {
    use std::cmp::Ordering;
    fn known_first<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) if descending => b.cmp(&a),
            (Some(a), Some(b)) => a.cmp(&b),
            // What is not known stays last in both directions.
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
    items.sort_by_cached_key(|item| crate::files::natural_key(&item.name));
    // Stable: equal rows keep the order by name from above.
    items.sort_by(|a, b| {
        let folders = if sort.folders_first {
            (b.kind == ItemKind::Folder).cmp(&(a.kind == ItemKind::Folder))
        } else {
            Ordering::Equal
        };
        folders.then_with(|| match sort.key {
            ferry_db::SortKey::Name if sort.descending => {
                crate::files::natural_key(&b.name).cmp(&crate::files::natural_key(&a.name))
            }
            ferry_db::SortKey::Name => Ordering::Equal,
            ferry_db::SortKey::Date => known_first(a.modified_ms, b.modified_ms, sort.descending),
            ferry_db::SortKey::Size => known_first(a.size, b.size, sort.descending),
            ferry_db::SortKey::Kind if sort.descending => b.extension.cmp(&a.extension),
            ferry_db::SortKey::Kind => a.extension.cmp(&b.extension),
        })
    });
}

/// `Unsupported`: a thing that would write a vault's names down.
pub(crate) fn not_in_a_vault(what: &str) -> FerryError {
    FerryError::new(ErrorKind::Unsupported, "browse.vault.not-kept").with_message(format!(
        "{what} would write the name of something inside a vault to this device, so it is not done"
    ))
}

/// The folder a path is in; the top for a name with no folder.
pub(crate) fn parent_of(path: &str) -> &str {
    path.trim_matches('/')
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent)
}

fn place(place: Option<ItemPlace>) -> Option<ItemRef> {
    place.map(Into::into)
}

fn clamp(limit: u32) -> u32 {
    limit.clamp(1, 1000)
}

#[uniffi::export]
impl Core {
    // ------------------------------------------------------------ Browse

    /// One page of a folder for Browse: sorted the way the folder
    /// remembers, from the cache when it is cached, and checked against
    /// the store in the background (SPEC §17.4). Temporary files of
    /// unfinished transfers are left out.
    ///
    /// Inside a vault nothing is cached on disk: the rows come from the
    /// store, or from memory for a minute, and one view serves the whole
    /// vault (SPEC §10.5).
    ///
    /// # Errors
    ///
    /// `NotFound`; `Locked` inside a locked vault; the store's own.
    pub async fn browse(&self, request: BrowseRequest) -> Result<BrowsePage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            if shared.is_inside_vault(request.location_id)? {
                return shared.browse_vault(request).await;
            }
            let mut ask =
                ferry_ops::ListRequest::new(LocationId(request.location_id), request.path)
                    .page(request.offset, clamp(request.limit))
                    .mode(match request.mode {
                        BrowseMode::CacheThenRefresh => ferry_ops::ListMode::CacheThenRefresh,
                        BrowseMode::Refresh => ferry_ops::ListMode::Refresh,
                        BrowseMode::CacheOnly => ferry_ops::ListMode::CacheOnly,
                    });
            if let Some(sort) = request.sort {
                ask = ask.sorted(sort.into());
            }
            if let Some(show) = request.show_hidden {
                ask = ask.hidden(show);
            }
            // Inside a sync's target: the engine's marks, and what is
            // elsewhere shown in its place (SPEC §6.16).
            let fresh = request.mode == BrowseMode::Refresh && request.offset == 0;
            if request.mode != BrowseMode::CacheOnly
                && let Some(overlay) = shared
                    .overlay_for(request.location_id, &ask.path, fresh)
                    .await
            {
                ask = ask.overlay(overlay);
            }
            let listing = shared.ops.list(ask).await?;
            // What the overlay left bare is marked from the snapshot, and
            // the favourites are flagged: database reads only.
            let mut items: Vec<BrowseItem> = listing.items.into_iter().map(Into::into).collect();
            shared.decorate(listing.location.0, &listing.path, &mut items);
            // In a folder iCloud keeps: where each row's content is.
            if shared.is_cloud_location(listing.location.0) {
                let mut states = shared.cloud_states(listing.location.0, &listing.path).await;
                for item in &mut items {
                    item.cloud = states.remove(&item.name);
                }
            }
            let hidden_ferry_own = shared.hidden_ferry_own(
                listing.location.0,
                &listing.path,
                listing.hidden_count,
                listing.hidden_reserved,
            );
            Ok(BrowsePage {
                location_id: listing.location.0,
                path: listing.path,
                items,
                total: listing.total,
                offset: listing.offset,
                next_offset: listing.next_offset,
                hidden_ferry_own,
                hidden_count: listing.hidden_count,
                listed_ms: listing.listed_at,
                from_cache: listing.from_cache,
                refreshing: listing.refreshing,
                refresh_error: listing.refresh_error.map(Into::into),
                view: listing.view.into(),
            })
        })
        .await
    }

    /// What one folder remembers about how it is shown.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there.
    pub async fn folder_view(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<FolderViewSettings, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let ops = &shared.ops;
            // A vault has one view for all its folders.
            let path = if shared.is_inside_vault(location_id)? {
                String::new()
            } else {
                path
            };
            let view = ops.folder_view(LocationId(location_id), &path)?;
            Ok(FolderViewSettings {
                view: view.view.map(Into::into),
                sort_key: view.sort_key.map(Into::into),
                sort_descending: view.sort_descending,
                folders_first: view.folders_first,
                icon_size: view.icon_size.map(Into::into),
                show_hidden: view.show_hidden,
            })
        })
        .await
    }

    /// Changes what one folder remembers about how it is shown. All of it
    /// is replaced, except that `show_hidden: None` leaves the switch for
    /// hidden files as it is ([`set_show_hidden`](Self::set_show_hidden)).
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there.
    pub async fn set_folder_view(
        &self,
        location_id: i64,
        path: String,
        settings: FolderViewSettings,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let ops = &shared.ops;
            let path = if shared.is_inside_vault(location_id)? {
                String::new()
            } else {
                path
            };
            let mut view = ops.folder_view(LocationId(location_id), &path)?;
            view.view = settings.view.map(Into::into);
            view.sort_key = settings.sort_key.map(Into::into);
            view.sort_descending = settings.sort_descending;
            view.folders_first = settings.folders_first;
            view.icon_size = settings.icon_size.map(Into::into);
            // The location's one switch is kept in the top folder's record:
            // settings that do not speak of it leave it as it is.
            view.show_hidden = settings.show_hidden.or(view.show_hidden);
            Ok(ops.set_folder_view(LocationId(location_id), &path, &view)?)
        })
        .await
    }

    /// Shows or hides hidden files in a whole location.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there.
    pub async fn set_show_hidden(&self, location_id: i64, show: bool) -> Result<(), FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.set_show_hidden(LocationId(location_id), show)?) }).await
    }

    /// Notes that a file or folder was opened, for Recents.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there.
    pub async fn note_recent(
        &self,
        location_id: i64,
        path: String,
        is_folder: bool,
    ) -> Result<(), FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move {
            ops.note_recent(LocationId(location_id), &path, is_folder)?;
            Ok(())
        })
        .await
    }

    /// What was opened lately, newest first. `folders`: only folders,
    /// only files, or `None` for both. Places inside a vault are never
    /// recorded (SPEC §10.5).
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn recents(
        &self,
        folders: Option<bool>,
        limit: u32,
    ) -> Result<Vec<RecentPlace>, FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move {
            Ok(ops
                .recents(folders, clamp(limit))?
                .into_iter()
                .map(|recent| RecentPlace {
                    location_id: recent.location_id.0,
                    path: recent.path,
                    is_folder: recent.kind == ferry_db::EntryKind::Folder,
                    opened_ms: recent.opened_at,
                })
                .collect())
        })
        .await
    }

    /// Takes one place out of Recents.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub async fn remove_recent(&self, location_id: i64, path: String) -> Result<bool, FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.remove_recent(LocationId(location_id), &path)?) }).await
    }

    /// Empties Recents.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub async fn clear_recents(&self) -> Result<(), FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.clear_recents()?) }).await
    }

    /// The favourites, in the sidebar's order.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn favourites(&self) -> Result<Vec<FavouritePlace>, FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.favourites()?.into_iter().map(favourite).collect()) })
            .await
    }

    /// Adds a file or folder to the favourites. Inside a vault only the
    /// vault's root can be one: anything else would write a name from
    /// inside it to the database (SPEC §10.5).
    ///
    /// # Errors
    ///
    /// `NotFound` when it is not there; `Unsupported`, code
    /// `browse.vault.not-kept`, inside a vault.
    pub async fn add_favourite(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<FavouritePlace, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if !path.is_empty() && shared.is_inside_vault(location_id)? {
                return Err(not_in_a_vault("A favorite"));
            }
            let ops = &shared.ops;
            let added = ops.add_favourite(LocationId(location_id), &path).await?;
            shared.favourites_changed();
            Ok(favourite(added))
        })
        .await
    }

    /// Takes a place out of the favourites. `false` when it was not one.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub async fn remove_favourite(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let was_one = shared
                .ops
                .remove_favourite(LocationId(location_id), &path)?;
            if was_one {
                shared.favourites_changed();
            }
            Ok(was_one)
        })
        .await
    }

    /// Puts the favourites in a new order: every favourite's `id`, in
    /// the order wanted.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub async fn reorder_favourites(&self, order: Vec<i64>) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ops.reorder_favourites(&order)?;
            shared.favourites_changed();
            Ok(())
        })
        .await
    }

    /// Searches a folder and everything below it by name (SPEC §17.3).
    /// Cached folders answer first; the store is walked behind them.
    ///
    /// **A hit is a row like a folder's** (SPEC §17.5): it carries the
    /// sync mark, `is_favourite`, `is_ferry_internal` and `is_damaged`
    /// that [`Core::browse`] would give it in its own folder, from the
    /// database alone. With `include_hidden` a search can reach a sync's
    /// `.sync-trash` and what is in it; they come marked
    /// `is_ferry_internal`, and the app leaves them out as it does in a
    /// folder. They are not left out here, so that a tool that wants
    /// them can have them.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`.
    pub fn search(
        &self,
        location_id: i64,
        path: String,
        query: String,
        include_hidden: bool,
    ) -> Result<Arc<SearchRun>, FerryError> {
        self.shared.ensure_running()?;
        let mut request = ferry_ops::SearchRequest::new(LocationId(location_id), path, query);
        request.include_hidden = include_hidden;
        let _inside = runtime::handle()?.enter();
        let stream = self.shared.ops.search(request);
        Ok(Arc::new(SearchRun {
            stream: Mutex::new(Some(stream)),
            cancelled: self.shared.root.child_token(),
            shared: Arc::downgrade(&self.shared),
        }))
    }

    /// Counts what is below a selection. A delete confirmation states
    /// this (SPEC §9.1).
    ///
    /// # Errors
    ///
    /// `NotFound`; the store's own.
    pub async fn measure(
        &self,
        location_id: i64,
        paths: Vec<String>,
    ) -> Result<SelectionSize, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let token = CancelToken::new();
            let measured = tokio::select! {
                () = shared.root.cancelled() => return Err(FerryError::cancelled()),
                measured = shared.ops.measure(LocationId(location_id), &paths, &token) => measured?,
            };
            Ok(SelectionSize {
                files: measured.files,
                folders: measured.folders,
                bytes: measured.bytes,
            })
        })
        .await
    }

    /// The SHA-256 of a file, in hexadecimal, for Get Info (SPEC §17.1).
    /// The store's own hash when it has one; otherwise the file is read.
    ///
    /// # Errors
    ///
    /// `NotFound`; the store's own.
    pub async fn checksum(&self, location_id: i64, path: String) -> Result<String, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let token = CancelToken::new();
            tokio::select! {
                () = shared.root.cancelled() => Err(FerryError::cancelled()),
                sum = shared.ops.checksum(LocationId(location_id), &path, &token) => Ok(sum?),
            }
        })
        .await
    }

    // -------------------------------------------------------- Operations

    /// Stops every running job and leaves it interrupted, to be resumed.
    /// Call when the system says the app is about to be suspended: a job
    /// cut off mid-write by suspension holds its connection and its
    /// place for nothing. Returns when the jobs have stopped.
    pub async fn prepare_for_suspend(&self) {
        let ops = self.shared.ops.clone();
        let _ = runtime::run(async move {
            ops.shutdown().await;
            Ok(())
        })
        .await;
    }

    /// Queues a copy of a selection into a folder, in this location or
    /// another (SPEC §9.1). Returns at once; the job reports through
    /// [`Event::TransferChanged`] and [`Event::TransferProgress`].
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there; `Unsupported` for an
    /// empty selection.
    pub fn queue_copy(
        &self,
        source_location_id: i64,
        paths: Vec<String>,
        dest_location_id: i64,
        dest_folder: String,
        clash: ClashPolicy,
    ) -> Result<TransferRecord, FerryError> {
        self.shared.ensure_running()?;
        self.shared
            .refuse_into_ferry_own(dest_location_id, &dest_folder, &paths)?;
        let _inside = runtime::handle()?.enter();
        Ok(self
            .shared
            .ops
            .copy(
                LocationId(source_location_id),
                paths,
                LocationId(dest_location_id),
                &dest_folder,
                clash.into(),
            )?
            .into())
    }

    /// Queues a move. Each source file is deleted only after its copy is
    /// verified; inside one store that can rename, it is a rename.
    ///
    /// # Errors
    ///
    /// As [`Core::queue_copy`].
    pub fn queue_move(
        &self,
        source_location_id: i64,
        paths: Vec<String>,
        dest_location_id: i64,
        dest_folder: String,
        clash: ClashPolicy,
    ) -> Result<TransferRecord, FerryError> {
        self.shared.ensure_running()?;
        self.shared
            .refuse_into_ferry_own(dest_location_id, &dest_folder, &paths)?;
        for path in &paths {
            self.shared.refuse_ferry_own(source_location_id, path)?;
        }
        let _inside = runtime::handle()?.enter();
        Ok(self
            .shared
            .ops
            .move_items(
                LocationId(source_location_id),
                paths,
                LocationId(dest_location_id),
                &dest_folder,
                clash.into(),
            )?
            .into())
    }

    /// Queues a delete. **Permanent**: confirm first, stating
    /// [`Core::measure`]'s count.
    ///
    /// # Errors
    ///
    /// As [`Core::queue_copy`].
    pub fn queue_delete(
        &self,
        location_id: i64,
        paths: Vec<String>,
    ) -> Result<TransferRecord, FerryError> {
        self.shared.ensure_running()?;
        for path in &paths {
            self.shared.refuse_ferry_own(location_id, path)?;
        }
        let _inside = runtime::handle()?.enter();
        Ok(self
            .shared
            .ops
            .delete(LocationId(location_id), paths)?
            .into())
    }

    /// Queues a copy of one item beside itself, under a numbered name.
    ///
    /// The copy is made in the folder the item is in, so nothing in a
    /// sync's trash can be duplicated: that would make something in it
    /// (SPEC §17.5).
    ///
    /// # Errors
    ///
    /// As [`Core::queue_copy`].
    pub fn queue_duplicate(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<TransferRecord, FerryError> {
        self.shared.ensure_running()?;
        self.shared
            .refuse_ferry_own(location_id, parent_of(&path))?;
        let _inside = runtime::handle()?.enter();
        Ok(self
            .shared
            .ops
            .duplicate(LocationId(location_id), &path)?
            .into())
    }

    /// Queues a comparison of two files or folders by content. The
    /// differences are in [`Core::transfer_report`].
    ///
    /// # Errors
    ///
    /// As [`Core::queue_copy`].
    pub fn queue_verify(
        &self,
        first: ItemPlace,
        second: ItemPlace,
    ) -> Result<TransferRecord, FerryError> {
        self.shared.ensure_running()?;
        let _inside = runtime::handle()?.enter();
        Ok(self
            .shared
            .ops
            .verify(&first.into(), &second.into())?
            .into())
    }

    /// Queues making a zip of a selection. `dest`: where the zip goes;
    /// `None` puts it beside the selection under a name of its own.
    ///
    /// The zip is not made in a sync's trash, or over one of Ferry's own
    /// files (SPEC §17.5). Reading them is allowed, so they can be put
    /// *in* a zip made elsewhere.
    ///
    /// # Errors
    ///
    /// As [`Core::queue_copy`].
    pub async fn queue_compress(
        &self,
        location_id: i64,
        paths: Vec<String>,
        dest: Option<ItemPlace>,
    ) -> Result<TransferRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            match (&dest, paths.first()) {
                (Some(dest), _) => shared.refuse_ferry_own(dest.location_id, &dest.path)?,
                (None, Some(first)) => shared.refuse_ferry_own(location_id, parent_of(first))?,
                (None, None) => {}
            }
            Ok(shared
                .ops
                .compress(LocationId(location_id), paths, place(dest))
                .await?
                .into())
        })
        .await
    }

    /// Queues extracting a zip: all of it, or the entries named. `dest`:
    /// the folder to extract into; `None` makes one beside the zip. No
    /// entry can be written outside that folder, whatever it is called.
    ///
    /// Nothing is extracted into a sync's trash, and an archive that
    /// holds a `.sync-trash` at its top is not
    /// extracted into a folder where that is Ferry's own (SPEC §17.5):
    /// the whole job is refused before anything is written, as a copy of
    /// such a name into that folder is.
    ///
    /// # Errors
    ///
    /// As [`Core::queue_copy`]; `Unsupported` for an archive that is not
    /// a zip, or is encrypted.
    pub async fn queue_extract(
        &self,
        archive: ItemPlace,
        entries: Vec<String>,
        dest: Option<ItemPlace>,
        clash: ClashPolicy,
    ) -> Result<TransferRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            match &dest {
                // A new folder beside the archive.
                None => shared.refuse_ferry_own(archive.location_id, parent_of(&archive.path))?,
                Some(dest) => {
                    let (location, folder) = (dest.location_id, dest.path.as_str());
                    shared.refuse_ferry_own(location, folder)?;
                    // Only where one of the two names would be Ferry's
                    // own is the archive looked into before the job.
                    let guarded = shared
                        .refuse_ferry_own_in(location, folder, ferry_engine::filter::TRASH_DIR)
                        .is_err();
                    if guarded {
                        // What lands at the top of the folder: the
                        // chosen entries by their names, or the top of
                        // the archive.
                        let tops = if entries.is_empty() {
                            shared
                                .ops
                                .list_archive(
                                    &archive.clone().into(),
                                    "",
                                    ferry_ops::SortSpec::default(),
                                )
                                .await?
                                .items
                                .into_iter()
                                .map(|item| item.name)
                                .collect()
                        } else {
                            entries.clone()
                        };
                        shared.refuse_into_ferry_own(location, folder, &tops)?;
                    }
                }
            }
            Ok(shared
                .ops
                .extract(&archive.into(), entries, place(dest), clash.into())
                .await?
                .into())
        })
        .await
    }

    /// The queue, newest first, a page at a time. `after`: the `next` of
    /// the page before.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn transfers(
        &self,
        after: Option<i64>,
        limit: u32,
    ) -> Result<TransferPage, FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move {
            let page = ops.jobs(ferry_db::PageRequest {
                after,
                limit: clamp(limit),
            })?;
            Ok(TransferPage {
                transfers: page.items.into_iter().map(Into::into).collect(),
                next: page.next,
            })
        })
        .await
    }

    /// One job.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn transfer(&self, id: i64) -> Result<TransferRecord, FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.job(TransferId(id))?.into()) }).await
    }

    /// What a job did, item by item. `None` when it is no longer kept
    /// (the last fifty jobs of this launch are).
    #[must_use]
    pub fn transfer_report(&self, id: i64) -> Option<TransferReport> {
        let report = self.shared.ops.job_report(TransferId(id))?;
        Some(TransferReport {
            handled: report.handled,
            skipped: report.skipped,
            failure_count: report.failure_count,
            failures: report
                .failures
                .into_iter()
                .map(|failure| TransferFailure {
                    path: failure.path,
                    error: failure.error.into(),
                })
                .collect(),
            difference_count: report.difference_count,
            differences: report
                .differences
                .into_iter()
                .map(|difference| TransferDifference {
                    path: difference.path,
                    kind: difference.kind.into(),
                })
                .collect(),
            same: report.same,
            created: report.created.map(Into::into),
        })
    }

    /// The whole queue in one line.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn queue_summary(&self) -> Result<QueueSummary, FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.queue_summary()?.into()) }).await
    }

    /// Pauses a job. It stops at its next piece and keeps its place.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` for a job that has finished.
    pub fn pause_transfer(&self, id: i64) -> Result<TransferRecord, FerryError> {
        let _inside = runtime::handle()?.enter();
        Ok(self.shared.ops.pause(TransferId(id))?.into())
    }

    /// Carries on a paused or interrupted job. It looks again at what is
    /// there and does what is left.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` for a job that cannot be resumed.
    pub fn resume_transfer(&self, id: i64) -> Result<TransferRecord, FerryError> {
        self.shared.ensure_running()?;
        let _inside = runtime::handle()?.enter();
        Ok(self.shared.ops.resume(TransferId(id))?.into())
    }

    /// Cancels a job. What it finished stays; the file it was on is not
    /// left half-written under its real name.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub fn cancel_transfer(&self, id: i64) -> Result<TransferRecord, FerryError> {
        let _inside = runtime::handle()?.enter();
        Ok(self.shared.ops.cancel(TransferId(id))?.into())
    }

    /// Answers the name clash a job is waiting on. `apply_to_rest`: give
    /// the same answer to every later clash of this job.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when the job is not asking.
    pub fn answer_clash(
        &self,
        id: i64,
        choice: ClashChoice,
        apply_to_rest: bool,
    ) -> Result<(), FerryError> {
        let _inside = runtime::handle()?.enter();
        Ok(self
            .shared
            .ops
            .answer_clash(TransferId(id), choice.into(), apply_to_rest)?)
    }

    /// The app shows [`TransferRecord::mobile_data`] and lets a person
    /// answer it: from now on a copy, a move or an import above the
    /// setting "Ask before large transfers on mobile data" (SPEC §18) asks
    /// before it starts. Call it once, as soon as there is a core. Until it is
    /// called nothing asks, because nobody could answer.
    pub fn ask_before_large_transfers(&self) {
        self.shared
            .asks_first
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.shared.follow_network();
    }

    /// Continue: the job may use mobile data, for as long as this launch
    /// lasts.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when the job is not asking this, for
    /// instance because Wi-Fi came back a moment ago and it went on.
    pub fn use_mobile_data(&self, id: i64) -> Result<(), FerryError> {
        let _inside = runtime::handle()?.enter();
        Ok(self.shared.ops.use_mobile_data(TransferId(id))?)
    }

    /// Takes a finished job off the list.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` for a job that has not finished.
    pub fn remove_transfer(&self, id: i64) -> Result<(), FerryError> {
        Ok(self.shared.ops.remove_job(TransferId(id))?)
    }

    /// Takes every finished job off the list, and says how many.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub fn clear_finished_transfers(&self) -> Result<u64, FerryError> {
        Ok(self.shared.ops.clear_finished_jobs()?)
    }
}

fn favourite(favourite: ferry_db::Favourite) -> FavouritePlace {
    FavouritePlace {
        id: favourite.id,
        location_id: favourite.location_id.0,
        path: favourite.path,
        is_folder: favourite.kind == ferry_db::EntryKind::Folder,
        name: favourite.name,
    }
}

#[cfg(test)]
mod tests;

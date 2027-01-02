//! The boundary: the only crate the apps link.
//!
//! `ferry-ffi` owns the runtime and exposes the whole core as a few dozen
//! coarse calls ("list this folder", "plan this sync", "run this plan"),
//! with progress reported as one stream of typed events. UniFFI generates
//! its Swift and Kotlin forms; the command-line tool uses the same calls
//! directly (ARCHITECTURE §9).
//!
//! # Rules of the boundary
//!
//! * Every call is asynchronous. The interface thread is never blocked.
//! * Records are plain values. Nothing on the app side holds a pointer into
//!   core state except opaque handles.
//! * File content does not cross the boundary: the core reads and writes
//!   files by path. The exception is small reads under 1 MB, for the editor
//!   and previews.
//! * Long lists are paged. Errors arrive as one typed error.
//! * Secrets cross only at the moment of use and are never returned to the
//!   app once stored, apart from share passwords.
//! * The app and the core are always built from the same commit, so the
//!   boundary carries no version negotiation.
//!
//! The core cannot reach the Keychain, picked folders, system transfer
//! sessions or network state by itself. The app supplies each as an object
//! the core calls back into (ARCHITECTURE §9.3).
//!
//! # How to add to the boundary
//!
//! The five patterns every call follows are each shown once, in the module
//! that owns them. Copy the pattern; do not invent a sixth.
//!
//! | Pattern | Where | In one line |
//! |---|---|---|
//! | An async call | [`Core`] | `#[uniffi::export] async fn`, with the work moved onto the core's runtime by [`runtime::run`] |
//! | The typed error | [`FerryError`] | One variant per kind of ARCHITECTURE §5.1; every exported call returns `Result<_, FerryError>` |
//! | The event stream | [`events`] | The app hands over one [`EventListener`]; the core calls it from its own threads |
//! | A cancellable run | [`job`] | Return an object with `cancel()` and an async `wait()`; build it on [`job::Job`] |
//! | A service the app provides | [`services`] | An `#[async_trait]` trait exported with `#[uniffi::export(foreign)]` |
//!
//! # Unsafe code
//!
//! The workspace forbids `unsafe`. This crate alone relaxes that, and only
//! for what the UniFFI macros generate (ARCHITECTURE §4.1): no `unsafe` is
//! written by hand here, and `tests/boundary_rules.rs` fails if any appears.

// The UniFFI macros expand to `extern "C"` functions in every module that
// exports something, so the allowance has to be crate-wide.
#![allow(unsafe_code)]
// Tests may unwrap; code a user can reach may not (SPEC §22.4).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod abilities;
mod accounts;
mod backends;
mod background;
mod backup;
mod build_info;
mod by_itself;
mod cloud;
mod codes;
mod compare;
mod connections;
mod convert;
mod core;
mod diagnostics;
mod drive;
mod elsewhere;
mod error;
pub mod events;
mod files;
mod folders;
mod git;
pub mod job;
mod locations;
mod log;
mod marks;
mod network;
mod ops;
mod pin;
mod play;
mod reach;
mod reading;
mod registry;
mod relocate;
pub mod runtime;
mod save;
pub mod services;
mod settings;
mod skips;
mod ssh;
#[cfg(test)]
mod stress;
mod sync_runs;
mod syncs;
mod system_transfers;
mod thumb_source;
mod thumbs;
mod vaults;
mod working;

pub use crate::abilities::{LocationAbilities, NameLimits, StoreAbility};
pub use crate::accounts::{AccountDraft, AccountKind, AccountRecord, AccountState};
pub use crate::backends::BackendInfo;
pub use crate::background::{
    DueRan, DueReport, DueRequest, DueRun, DueWaiting, NoticeKind, NoticeRecord, StandingState,
    SyncStanding, WakeKind,
};
pub use crate::backup::{
    BackupAsked, BackupAskedKind, BackupContents, BackupFile, BackupItem, BackupItemKind,
    BackupOptions, BackupPassphrase, BackupRestored, BackupStanding, BackupStatus, BackupWritten,
    RestoredRepository,
};
pub use crate::build_info::{BuildInfo, build_info};
pub use crate::cloud::{
    CloudAccess, CloudContent, CloudDrive, CloudItem, CloudState, CloudVersion,
};
pub use crate::codes::{ErrorCode, TLS_UNTRUSTED, error_codes, error_words};
pub use crate::compare::{
    CompareStatus, DiffHunk, DiffLine, DiffLineKind, TextComparison, compare_text,
};
pub use crate::connections::{
    ConnectionDraft, ConnectionKind, ConnectionRecord, ConnectionReport, ConnectionSettings,
    ConnectionState, ConnectionTestRun, DriveSettings, ReportLine, S3Settings, ServerCertificate,
    ShareInfo, SmbMode, SmbSettings, SmbSignIn, WebDavSettings, smb_mode,
};
pub use crate::core::{Core, CoreConfig, DeviceEnvironment, NetworkKind, StartReport, Tuning};
pub use crate::diagnostics::{
    DatabaseReport, SelfTestCheck, SelfTestOptions, SelfTestReport, SelfTestRun, SelfTestStep,
    TableRows,
};
pub use crate::drive::{
    DriveAccountInfo, DriveRedirect, DriveSignIn, DriveSignInDraft, drive_callback_scheme,
};
pub use crate::error::{ErrorDetail, ErrorKind, FerryError};
pub use crate::events::{Definition, Event, EventListener, EventSubscription};
pub use crate::files::{
    EntryKind, EntryPage, FileEntry, FileJob, FileProgress, FileReport, ListRequest, SMALL_LIMIT,
    SkippedEntry, SortKey,
};
pub use crate::git::{
    FoundRepo, GitHubRepository, GitHubRepositoryPage, GitHubScope, GitHubSignIn, GitHubSignInInfo,
    PullRequest, PullRequestCheck, PullRequestCheckState, PullRequestComment, PullRequestComments,
    PullRequestDetail, PullRequestDraft, PullRequestFile, PullRequestFilePage, PullRequestFilter,
    PullRequestPage, PullRequestState, RepoAutoSync, RepoBranch, RepoBranchPage, RepoChange,
    RepoChangeKind, RepoChangePage, RepoCloneRequest, RepoCloneRun, RepoCommit, RepoDiffFile,
    RepoDiffFiles, RepoDiffHunk, RepoDiffScope, RepoDiscardPreview, RepoDiscarded, RepoFileDiff,
    RepoFolderMarks, RepoHistoryPage, RepoHistoryRequest, RepoIdentity, RepoIdentitySource,
    RepoItemMark, RepoMark, RepoPhase, RepoPlace, RepoProgress, RepoPullMode, RepoRecord, RepoRun,
    RepoRunKind, RepoRunReport, RepoRunResult, RepoSettings, RepoSignIn, RepoSituation, RepoStatus,
};
pub use crate::locations::{
    LocationDraft, LocationKind, LocationRecord, LocationUse, ProbeFinding, ProbeLine, ProbeRun,
    ProbeSummary, StorageUsage,
};
pub use crate::log::{LogExport, LogInfo};
pub use crate::ops::{
    BrowseItem, BrowseMode, BrowsePage, BrowseRequest, BrowseSort, BrowseSortKey, ClashChoice,
    ClashPolicy, ClashQuestion, DifferenceKind, FavouritePlace, FolderViewResolved,
    FolderViewSettings, IconSize, ItemKind, ItemMark, ItemPlace, MobileDataQuestion, QueueSummary,
    RecentPlace, SearchBatch, SearchHit, SearchRun, SelectionSize, TransferDifference,
    TransferFailure, TransferKind, TransferPage, TransferPhase, TransferProgress, TransferRecord,
    TransferReport, TransferState, ViewKind,
};
pub use crate::pin::{PinCheck, PinState};
pub use crate::play::PlayableFile;
pub use crate::save::SaveStream;
pub use crate::services::{MemorySecretStore, PlatformEntry, PlatformStore, SecretStore, Services};
pub use crate::settings::SettingRecord;
pub use crate::skips::{CopiesRemoved, SkippedFolder, SyncCreatedSkipping, UnskipOutcome};
pub use crate::ssh::{
    SshFiles, SshHostKey, SshKey, SshSettings, SshSignIn, SshTerminal, TerminalDetails,
    TerminalSession, TerminalSize, TerminalStart, TerminalState, TerminalSupport, TerminalTmux,
    TerminalTmuxSession, TerminalWay, ssh_files_code, ssh_fingerprint, ssh_host_key, ssh_make_key,
    ssh_read_key,
};
pub use crate::sync_runs::{
    ConflictChoice, ConflictKind, ConflictPage, ConflictRecord, ConflictResolution,
    ConflictVersion, DueSync, ExcludeOutcome, ExclusionRecord, IssuePage, MergedListing, MergedRow,
    PairOutcome, PairPlan, PendingApproval, PendingGuard, PlanItemRecord, PlanPage, PlanSummary,
    RunCounts, RunItemPage, RunItemRecord, RunOutcome, RunPage, RunProgress, RunRecord, RunResult,
    RunTrigger, SyncAction, SyncGuard, SyncIssue, SyncItemState, SyncPresence, SyncPreview,
    SyncRun, TrashPage, TrashRecord, TrashSummary,
};
pub use crate::syncs::{
    ConflictRule, SyncConditions, SyncCreated, SyncDraft, SyncMode, SyncOverview, SyncRecord,
    SyncSide, SyncTarget, SyncTrigger, SyncWarning, new_sync_draft,
};
pub use crate::system_transfers::{
    HttpHeader, SystemTransferOutcome, SystemTransferRecord, SystemTransferRequest,
    SystemTransferState, SystemTransfers,
};
pub use crate::thumbs::{
    StoreThumbnail, ThumbnailImage, ThumbnailMaker, ThumbnailRef, ThumbnailRequest, ThumbnailWait,
};
pub use crate::vaults::{
    LockReason, NOTICE_UNAUDITED, NoticeLevel, VaultCipher, VaultCreateRequest, VaultDetection,
    VaultNotice, VaultRecord, VaultSettings, VaultStatus, vault_notices,
};
pub use crate::working::{
    ArchivePage, FileVersion, OpenFileJob, SaveMode, SaveResult, SmallFile, WorkingCopy,
};

// Not for the apps: `ferry-config` checks a setup file before anything in it
// reaches the core, by the core's own rule.
#[doc(hidden)]
pub use ferry_engine::trigger::cron_is_valid;

// Nor these: what Ferry on a computer has besides (SPEC §28).
#[doc(hidden)]
pub use crate::by_itself::{LastDone, Pause, Pauses, WhyNot, WhyPath};
#[doc(hidden)]
pub use ferry_engine::filter::is_internal_path;

uniffi::setup_scaffolding!();

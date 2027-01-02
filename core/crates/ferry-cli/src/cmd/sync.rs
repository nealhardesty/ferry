//! `ferry sync`: make, plan, run, approve and inspect syncs (SPEC §5,
//! SPEC §6, SPEC §24.6).
//!
//! A sync has a hub and one or more targets, each a location; a vault is
//! a location, so `--to Papers` syncs into a vault. A run that would
//! delete a lot, or is the sync's first, stops before changing anything
//! and shows why: `ferry sync approve` then goes ahead.
//!
//! The exit status says how a run ended, because scripts need to tell
//! "nothing to worry about" from "look at this": done, done with issues,
//! stopped by a guard, waiting, failed.

use std::sync::Arc;

use ferry_config::{Kind, Place};
use ferry_ffi::{
    ConflictChoice, ConflictRecord, ConflictRule, Core, ErrorKind, Event, EventListener,
    LocationDraft, LocationKind, LocationRecord, PairOutcome, PairPlan, PendingGuard,
    PlanItemRecord, RunOutcome, RunRecord, RunResult, RunTrigger, SyncAction, SyncCreated,
    SyncDraft, SyncMode, SyncOverview, SyncRun, SyncSide, SyncTrigger, new_sync_draft,
};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::{
    EXIT_SYNC_FAILED, EXIT_SYNC_ISSUES, EXIT_SYNC_STOPPED, EXIT_SYNC_WAITING, Failure,
};
use crate::out::Out;
use crate::{Command, action, out};

const MODE: Flag = Flag::value(
    "mode",
    "MODE",
    "two-way (the default), mirror (the other folders become the same as the first) or add-only (never deletes)",
);
const CONFLICTS: Flag = Flag::value(
    "conflicts",
    "RULE",
    "keep-both (the default), newest, hub (keep the first folder's version) or target (keep the other folder's)",
);
const ON: Flag = Flag::value(
    "on",
    "TRIGGERS",
    "how it starts, comma-separated: manual, open, change, every:30, daily:03:30",
);
const GUARD: Flag = Flag::value(
    "guard",
    "PERCENT",
    "the safety check: stop for approval before a run removes more than this share of the files",
);
const TRASH_DAYS: Flag = Flag::value("trash-days", "DAYS", "how long trash is kept");
const NO_TRASH: Flag = Flag::switch(
    "no-trash",
    "delete permanently what a run removes or replaces",
);
const FILTER_FILE: Flag = Flag::value(
    "filter-file",
    "FILE",
    "patterns of names to skip, in .gitignore syntax",
);
const NAME: Flag = Flag::value("name", "NAME", "a new name");
const REVIEW_FIRST_RUN: Flag = Flag::switch(
    "review-first-run",
    "show the changes of every first run and wait for approval, even one that only copies",
);

const ADD: &[Flag] = &[
    Flag::value(
        "hub",
        "FOLDER",
        "the first folder, as ~/folder, CONNECTION:folder or LOCATION[:folder]: in mirror and add-only, files go from it to the others",
    ),
    Flag::value(
        "to",
        "FOLDERS",
        "the other folders, comma-separated, each written like the first",
    ),
    MODE,
    CONFLICTS,
    ON,
    GUARD,
    TRASH_DAYS,
    NO_TRASH,
    FILTER_FILE,
    REVIEW_FIRST_RUN,
    Flag::switch("include-git", "sync .git folders too"),
];
const SET: &[Flag] = &[
    NAME,
    MODE,
    CONFLICTS,
    ON,
    GUARD,
    TRASH_DAYS,
    NO_TRASH,
    FILTER_FILE,
    REVIEW_FIRST_RUN,
    Flag::switch(
        "no-review-first-run",
        "let a first run go ahead when it only copies and matches",
    ),
    Flag::switch("enable", "turn it on"),
    Flag::switch("disable", "turn it off: it never runs"),
    Flag::value(
        "add-target",
        "FOLDER",
        "add another folder, as ~/folder, CONNECTION:folder or LOCATION[:folder]",
    ),
    Flag::value(
        "remove-target",
        "LOCATION",
        "take one of the other folders out of the sync; its files stay",
    ),
];
const PLAN: &[Flag] = &[
    Flag::switch("all", "every item, the bookkeeping included"),
    Flag::value(
        "limit",
        "N",
        "show at most this many items for each of the other folders (200)",
    ),
];
const RUN: &[Flag] = &[Flag::switch(
    "yes",
    "stop at no safety check: approve the changes, whatever they are, unseen",
)];
const HISTORY: &[Flag] = &[
    Flag::value("limit", "N", "at most this many runs (20)"),
    Flag::value("run", "ID", "show one run's items instead"),
    Flag::switch(
        "targets",
        "with --run: how the run ended for each of the other folders, instead of its items",
    ),
];
const LIST_CONFLICTS: &[Flag] = &[Flag::switch("all", "the resolved ones too")];
const RESOLVE: &[Flag] = &[Flag::value(
    "keep",
    "WHICH",
    "hub (the version in the first folder), target (the one in the other folder) or both",
)];
const TRASH: &[Flag] = &[
    Flag::value("restore", "ID", "put one file back where it was"),
    Flag::switch(
        "empty",
        "delete everything in the sync's trash, permanently",
    ),
];
const EXCLUDE: &[Flag] = &[
    Flag::switch("folder", "the path is a folder"),
    Flag::value(
        "target",
        "LOCATION",
        "for this one of the other folders only",
    ),
    Flag::switch(
        "remove-copies",
        "delete the copies in the other folders, without trash; the first folder keeps its own",
    ),
];
const REMOVE: &[Flag] = &[Flag::switch(
    "empty-trash",
    "also delete what its runs moved to trash",
)];
const DUE: &[Flag] = &[
    Flag::switch("opened", "as if the app had just been opened"),
    Flag::switch("run", "run them"),
];

pub(crate) const COMMAND: Command = Command {
    name: "sync",
    summary: "create, preview, run, approve and inspect syncs",
    about: "A sync keeps two or more folders the same, by the mode it was made with. It has\n\
            a first folder (--hub) and one or more other folders (--to); the order matters\n\
            only in mirror and add-only, where files go from the first folder to the others:\n  \
            ferry sync add Photos --hub Phone --to NAS,Papers --mode mirror\n  \
            ferry sync plan Photos        the changes a run would make, and why; changes nothing\n  \
            ferry sync run Photos         run it\n  \
            ferry sync approve Photos     go ahead with a run that needs approval\n\n\
            A first run deletes nothing. It goes ahead when all it does is copy what a\n\
            folder lacks and note what is already the same. It needs approval when it finds\n\
            files that are different in the two folders, or two folders with no file in\n\
            common that it would merge, or when the sync was made with --review-first-run.\n\
            Any run needs approval when a safety check stops it: it would remove more files\n\
            than the sync allows (--guard), or a folder is empty or was swapped for another,\n\
            or the files would not fit. Nothing has changed when a run stops for approval.\n\n\
            Any of the folders can be a vault: name the vault. It is unlocked for the run\n\
            with its kept password, or by asking.\n\n\
            'ferry sync run' exits 0 when done, 20 when done with problems (a conflict, a\n\
            skipped or failed file), 21 when it needs approval, 22 when it is waiting (a\n\
            server out of reach, a condition unmet, a vault that is locked) and 23 when it\n\
            failed. A run that waits says what for.",
    actions: &[
        action!(
            "add",
            "<name> --hub <location>[:<folder>] --to <location>[:<folder>][,…]",
            "create a sync",
            ADD,
            add
        ),
        action!("list", "", "list the syncs", &[], list),
        action!("show", "<sync>", "show one sync", &[], show),
        action!(
            "set",
            "<sync>",
            "change a sync or its folders, or turn it off",
            SET,
            set
        ),
        action!(
            "plan",
            "<sync>",
            "show the changes a run would make, and do nothing",
            PLAN,
            plan
        ),
        action!("run", "<sync>", "run a sync", RUN, run),
        action!(
            "stop",
            "<sync>",
            "stop the run that is under way; the next one does the rest",
            &[],
            stop
        ),
        action!(
            "approve",
            "<sync>",
            "go ahead with a run that needs approval",
            &[],
            approve
        ),
        action!(
            "status",
            "[<sync>]",
            "show the last run of each sync",
            &[],
            status
        ),
        action!(
            "history",
            "[<sync>]",
            "list the runs of a sync or of all, or one run's items",
            HISTORY,
            history
        ),
        action!(
            "conflicts",
            "[<sync>]",
            "list the conflicts that are not resolved",
            LIST_CONFLICTS,
            conflicts
        ),
        action!(
            "resolve",
            "<conflict> --keep hub|target|both",
            "resolve a conflict: hub keeps the first folder's version, target the other folder's",
            RESOLVE,
            resolve
        ),
        action!(
            "trash",
            "<sync>",
            "list what a sync's runs moved to trash; put files back or empty it",
            TRASH,
            trash
        ),
        action!(
            "exclude",
            "<sync> <path>",
            "tell a sync to skip a file or folder",
            EXCLUDE,
            exclude
        ),
        action!(
            "include",
            "<sync> <path>",
            "sync again a file or folder that 'exclude' skipped",
            &[],
            include
        ),
        action!(
            "reset",
            "<sync>",
            "clear what a sync remembers of earlier runs: its next run is a first run",
            &[],
            reset
        ),
        action!(
            "remove",
            "<sync>",
            "remove a sync from ferry; no file is touched",
            REMOVE,
            remove
        ),
        action!(
            "due",
            "",
            "list the syncs whose schedule says they should run now",
            DUE,
            due
        ),
    ],
};

// ---------------------------------------------------------------- words

const fn mode_word(mode: SyncMode) -> &'static str {
    match mode {
        SyncMode::Mirror => "mirror",
        SyncMode::TwoWay => "two-way",
        SyncMode::AddOnly => "add-only",
    }
}

fn mode_of(text: &str) -> Result<SyncMode, Failure> {
    Ok(match text {
        "mirror" => SyncMode::Mirror,
        "two-way" | "two_way" | "twoway" => SyncMode::TwoWay,
        "add-only" | "add_only" | "addonly" => SyncMode::AddOnly,
        other => {
            return Err(Failure::usage(format!(
                "--mode {other}: two-way, mirror or add-only"
            )));
        }
    })
}

fn rule_of(text: &str) -> Result<ConflictRule, Failure> {
    Ok(match text {
        "keep-both" | "both" => ConflictRule::KeepBoth,
        "newest" => ConflictRule::NewestWins,
        "hub" => ConflictRule::HubWins,
        "target" => ConflictRule::TargetWins,
        other => {
            return Err(Failure::usage(format!(
                "--conflicts {other}: keep-both, newest, hub or target"
            )));
        }
    })
}

const fn rule_word(rule: ConflictRule) -> &'static str {
    match rule {
        ConflictRule::KeepBoth => "keep both",
        ConflictRule::NewestWins => "keep the newer version",
        ConflictRule::HubWins => "keep the first folder's version",
        ConflictRule::TargetWins => "keep the other folder's version",
    }
}

fn triggers_of(text: &str) -> Result<Vec<SyncTrigger>, Failure> {
    let bad = |part: &str| {
        Failure::usage(format!(
            "--on {part}: manual, open, change, every:MINUTES or daily:HH:MM"
        ))
    };
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            Ok(match part.split_once(':') {
                None => match part {
                    "manual" => SyncTrigger::Manual,
                    "open" => SyncTrigger::OnOpen,
                    "change" => SyncTrigger::OnChange { delay_secs: 5 },
                    _ => return Err(bad(part)),
                },
                Some(("every", minutes)) => SyncTrigger::Every {
                    minutes: minutes.parse().map_err(|_| bad(part))?,
                },
                Some(("daily", time)) => {
                    let (hour, minute) = time.split_once(':').ok_or_else(|| bad(part))?;
                    SyncTrigger::Daily {
                        hour: hour.parse().map_err(|_| bad(part))?,
                        minute: minute.parse().map_err(|_| bad(part))?,
                    }
                }
                Some(("cron", expr)) => SyncTrigger::Cron {
                    expr: expr.to_owned(),
                },
                Some(_) => return Err(bad(part)),
            })
        })
        .collect()
}

fn trigger_word(trigger: &SyncTrigger) -> String {
    match trigger {
        SyncTrigger::Manual => "manual".to_owned(),
        SyncTrigger::OnOpen => "open".to_owned(),
        SyncTrigger::OnChange { .. } => "change".to_owned(),
        SyncTrigger::Every { minutes } => format!("every:{minutes}"),
        SyncTrigger::Daily { hour, minute } => format!("daily:{hour:02}:{minute:02}"),
        SyncTrigger::Cron { expr } => format!("cron:{expr}"),
        SyncTrigger::Automation => "automation".to_owned(),
    }
}

const fn result_word(result: Option<RunResult>) -> &'static str {
    match result {
        None => "running",
        Some(RunResult::Done) => "done",
        Some(RunResult::DoneWithIssues) => "done with problems",
        Some(RunResult::Waiting) => "waiting",
        Some(RunResult::StoppedByGuard) => "needs approval",
        Some(RunResult::Failed) => "failed",
    }
}

const fn action_word(action: SyncAction) -> &'static str {
    match action {
        SyncAction::Copy => "copy",
        SyncAction::Trash => "trash",
        SyncAction::Delete => "delete",
        SyncAction::Rename => "rename",
        SyncAction::CreateDir => "mkdir",
        SyncAction::RemoveDir => "rmdir",
        SyncAction::Record => "record",
        SyncAction::Forget => "forget",
        SyncAction::Conflict => "conflict",
        SyncAction::Skip => "skip",
    }
}

/// `BothChanged` as "both changed".
fn words(name: &str) -> String {
    let mut text = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !text.is_empty() {
            text.push(' ');
        }
        text.extend(letter.to_lowercase());
    }
    text
}

const fn side_word(side: Option<SyncSide>) -> &'static str {
    match side {
        Some(SyncSide::Hub) => "→ first folder",
        Some(SyncSide::Target) => "→ other folder",
        None => "",
    }
}

/// Applies the flags `add` and `set` share to a draft.
fn apply(app: &App, draft: &mut SyncDraft, args: &Args) -> Result<(), Failure> {
    if let Some(mode) = args.value("mode") {
        draft.mode = mode_of(mode)?;
    }
    if let Some(rule) = args.value("conflicts") {
        draft.conflict_rule = rule_of(rule)?;
    }
    if let Some(on) = args.value("on") {
        draft.triggers = triggers_of(on)?;
    }
    if let Some(percent) = args.number::<u8>("guard")? {
        draft.guard_percent = percent;
    }
    if let Some(days) = args.number::<u32>("trash-days")? {
        draft.trash_days = days;
    }
    if args.has("no-trash") {
        draft.use_trash = false;
    }
    if args.has("review-first-run") {
        draft.review_first_run = true;
    }
    if let Some(file) = args.value("filter-file") {
        let path = std::path::Path::new(file);
        draft.filter_text = std::fs::read_to_string(app.at(path)?)
            .map_err(|error| Failure::io("cli.sync.filter-file", path, &error))?;
    }
    Ok(())
}

// ----------------------------------------------------------- definitions

/// A sync with the names of its locations, for people and for JSON.
#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    overview: SyncOverview,
    hub: String,
    targets_named: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    waiting_for_approval: Option<RunRecord>,
    /// Why that run stopped: each guard with its numbers (SPEC §6.9).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stopped_by: Vec<PendingGuard>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
}

/// A side's name: a location's, or for a folder inside one (SPEC §6.21)
/// the location's and the folder's path, as the side was given.
async fn name_of(core: &Core, location_id: i64) -> String {
    let Ok(location) = core.location(location_id).await else {
        return format!("#{location_id}");
    };
    if let (Some(parent), Some(path)) = (location.parent_location_id, &location.parent_path)
        && let Ok(parent) = core.location(parent).await
    {
        return format!("{}:{path}", parent.name);
    }
    location.name
}

/// A side a sync already has, as it is shown: a location's name or
/// number, or `<location>:<folder>`.
async fn existing_side(app: &App, text: &str) -> Result<LocationRecord, Failure> {
    let written = app
        .folder_here(text)?
        .map(|place| place.write(&app.setup.place().home));
    let text = written.as_deref().unwrap_or(text);
    if let Ok(location) = app.location(text).await {
        return Ok(location);
    }
    let target = app.address(text).await?;
    let core = app.core().await?;
    core.sync_folders(target.location.id)
        .await?
        .into_iter()
        .find(|folder| folder.parent_path.as_deref() == Some(target.path.as_str()))
        .ok_or_else(|| {
            Failure::new(
                ErrorKind::NotFound,
                "cli.sync.no-such-side",
                format!("no sync has {text} as one of its folders"),
            )
        })
}

/// One side of a sync from the command line: a folder of this computer by
/// its path, `<connection>:<folder>`, a location, or `<location>:<folder>` for a folder inside one, a vault's inside
/// included. `create`: make the folder when it is not there, as a target's
/// may be; a hub's must exist.
async fn side(app: &App, text: &str, create: bool) -> Result<i64, Failure> {
    if let Some(location) = folder_side(app, text, create).await? {
        return Ok(location.id);
    }
    // A whole location needs nothing opened; a folder inside a vault is
    // looked for, so the vault is unlocked first.
    let whole = app.address(text).await?;
    if whole.path.is_empty() {
        return Ok(whole.location.id);
    }
    let target = app.target(text).await?;
    let core = app.core().await?;
    Ok(core
        .add_sync_folder(target.location.id, target.path.clone(), create)
        .await?
        .id)
}

/// A folder that is no location yet and needs no name: a path of this
/// computer, or a folder in a connection. It is called what the setup file
/// calls it.
pub(crate) async fn folder_side(
    app: &App,
    text: &str,
    create: bool,
) -> Result<Option<LocationRecord>, Failure> {
    let core = app.core().await?;
    let locations = core.locations().await?;
    let draft = if let Some(place) = app.folder_here(text)? {
        let Place::Here(path) = &place else {
            return Ok(None);
        };
        let there = locations
            .iter()
            .filter(|location| location.kind == LocationKind::Device && !location.hidden)
            .find(|location| Place::here(&location.path) == place);
        if let Some(location) = there {
            return Ok(Some(location.clone()));
        }
        LocationDraft {
            name: place.write(&app.setup.place().home),
            connection_id: None,
            path: path.clone(),
            bookmark: None,
            create_folder: create,
            probe: true,
        }
    } else {
        let Some((name, path)) = text.split_once(':') else {
            return Ok(None);
        };
        let connections = core.connections().await?;
        let Some(connection) = connections.iter().find(|known| known.name == name) else {
            return Ok(None);
        };
        let path = path.trim_matches('/').to_owned();
        let called = format!("{name}:{path}");
        let there = locations.iter().find(|location| location.name == called);
        if let Some(location) = there {
            return Ok(Some(location.clone()));
        }
        LocationDraft {
            name: called,
            connection_id: Some(connection.id),
            path,
            bookmark: None,
            create_folder: create,
            probe: true,
        }
    };
    match core.add_location(draft.clone()).await {
        // A folder on a server is made apart, and only when it is not there.
        Err(error)
            if create
                && draft.connection_id.is_some()
                && !draft.path.is_empty()
                && error.kind() == ErrorKind::NotFound =>
        {
            core.create_outside(draft.connection_id, draft.path.clone())
                .await?;
            Ok(Some(core.add_location(draft).await?))
        }
        added => Ok(Some(added?)),
    }
}

async fn shown(core: &Core, overview: SyncOverview) -> Result<Shown, Failure> {
    let hub = name_of(core, overview.sync.settings.hub_location_id).await;
    let mut targets_named = Vec::new();
    for target in &overview.targets {
        targets_named.push(name_of(core, target.location_id).await);
    }
    let stopped = core.pending_approval_detail(overview.sync.id).await?;
    let (waiting_for_approval, stopped_by) = match stopped {
        Some(stopped) => (Some(stopped.run), stopped.guards),
        None => (None, Vec::new()),
    };
    Ok(Shown {
        overview,
        hub,
        targets_named,
        waiting_for_approval,
        stopped_by,
        warnings: Vec::new(),
    })
}

fn describe(shown: &Shown) -> String {
    let sync = &shown.overview.sync;
    let settings = &sync.settings;
    let mut text = format!("sync          {} (#{})\n", settings.name, sync.id);
    text.push_str(&format!("mode          {}\n", mode_word(settings.mode)));
    text.push_str(&format!("first folder  {}\n", shown.hub));
    for (target, name) in shown.overview.targets.iter().zip(&shown.targets_named) {
        let state = match (target.enabled, target.first_run, target.last_result) {
            (false, _, _) => "off".to_owned(),
            (true, true, _) => "not yet synced".to_owned(),
            (true, false, result) => format!(
                "{}{}",
                result_word(result),
                target
                    .last_run_ms
                    .map_or_else(String::new, |at| format!(", {}", out::time(at)))
            ),
        };
        text.push_str(&format!("other folder  {name}  ({state})\n"));
    }
    // SPEC §6.19: what each folder is recognised by, once a run has seen it.
    let known = |by_id: bool| {
        if by_id {
            "its ID"
        } else {
            "nothing (the store keeps no IDs)"
        }
    };
    if let Some(first) = shown.overview.targets.iter().find(|t| !t.first_run) {
        text.push_str(&format!(
            "known by      first folder: {}\n",
            known(first.hub_known_by_id)
        ));
    }
    for (target, name) in shown.overview.targets.iter().zip(&shown.targets_named) {
        if !target.first_run {
            text.push_str(&format!(
                "known by      {name}: {}\n",
                known(target.known_by_id)
            ));
        }
    }
    text.push_str(&format!(
        "conflicts     {}\n",
        rule_word(settings.conflict_rule)
    ));
    text.push_str(&format!(
        "starts        {}\n",
        settings
            .triggers
            .iter()
            .map(trigger_word)
            .collect::<Vec<_>>()
            .join(", ")
    ));
    text.push_str(&format!(
        "safety check  needs approval before removing more than {}% of the files\n",
        settings.guard_percent
    ));
    if settings.review_first_run {
        text.push_str(
            "first run     shows its changes and waits for approval (--review-first-run)\n",
        );
    } else if shown.overview.targets.iter().any(|t| t.first_run) {
        text.push_str(
            "first run     goes ahead unless a file is different in the two folders, or they \
             share none\n",
        );
    }
    text.push_str(&if settings.use_trash {
        format!("trash         kept {} days\n", settings.trash_days)
    } else {
        "trash         off: what a run removes is deleted permanently\n".to_owned()
    });
    if !settings.enabled {
        text.push_str("state         off\n");
    }
    if shown.overview.open_conflicts > 0 {
        text.push_str(&format!(
            "to resolve    {} conflict(s): ferry sync conflicts {}\n",
            shown.overview.open_conflicts, settings.name
        ));
    }
    if shown.overview.issues > 0 {
        text.push_str(&format!(
            "problems      {} file(s) it could not copy\n",
            shown.overview.issues
        ));
    }
    if let Some(run) = &shown.waiting_for_approval {
        text.push_str(&format!(
            "approval      run #{} needs approval: ferry sync approve {}\n",
            run.id, settings.name
        ));
        for stopped in &shown.stopped_by {
            text.push_str(&format!("              ! {}\n", stopped.guard.message));
        }
    }
    if let Some(next) = shown.overview.next_run_ms {
        text.push_str(&format!("next run      {} UTC\n", out::time(next)));
    }
    for warning in &shown.warnings {
        text.push_str(&format!("note          {warning}\n"));
    }
    text
}

async fn add(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<name>")?;
    args.done()?;
    let core = app.core().await?;
    app.is_free(Kind::Sync, &name).await?;
    let change = app.changes_setup().await?;
    let hub = side(&app, args.required("hub")?, false).await?;
    let mut targets = Vec::new();
    for target in args.required("to")?.split(',').map(str::trim) {
        if !target.is_empty() {
            targets.push(side(&app, target, true).await?);
        }
    }
    if targets.is_empty() {
        return Err(Failure::usage("--to needs at least one location"));
    }
    let mut draft = new_sync_draft(name, hub, targets, SyncMode::TwoWay);
    draft.include_git = args.has("include-git");
    // As a sync that is written into the setup file (SPEC §28.6).
    draft.triggers = ferry_config::usual_when();
    apply(&app, &mut draft, &args)?;
    let SyncCreated { sync, warnings } = core.add_sync(draft).await?;
    app.record(change).await?;
    let mut shown = shown(&core, sync).await?;
    for warning in warnings {
        shown.warnings.push(format!(
            "its folders overlap with those of sync #{} at {}",
            warning.sync_id,
            name_of(&core, warning.location_id).await
        ));
    }
    app.out.result(&shown, |shown| {
        format!(
            "{}\nIts first run deletes nothing: ferry sync run {}\n",
            describe(shown),
            shown.overview.sync.settings.name
        )
    });
    Ok(())
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let mut all = Vec::new();
    for overview in core.syncs().await? {
        all.push(shown(&core, overview).await?);
    }
    app.out.result(&all, |all| {
        if all.is_empty() {
            return "No syncs yet. 'ferry sync add' makes one.".to_owned();
        }
        let rows: Vec<Vec<String>> = all
            .iter()
            .map(|shown| {
                let sync = &shown.overview.sync;
                vec![
                    format!("#{}", sync.id),
                    sync.settings.name.clone(),
                    mode_word(sync.settings.mode).to_owned(),
                    format!("{} → {}", shown.hub, shown.targets_named.join(", ")),
                    last_word(shown),
                ]
            })
            .collect();
        out::table(&["", "NAME", "MODE", "FOLDERS", "LAST RUN"], &rows)
    });
    Ok(())
}

fn last_word(shown: &Shown) -> String {
    if !shown.overview.sync.settings.enabled {
        return "off".to_owned();
    }
    if shown.waiting_for_approval.is_some() {
        return "needs approval".to_owned();
    }
    shown.overview.last_run.as_ref().map_or_else(
        || "never run".to_owned(),
        |run| format!("{}, {}", result_word(run.result), out::time(run.started_ms)),
    )
}

async fn show(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let shown = shown(&core, sync).await?;
    app.out.result(&shown, describe);
    Ok(())
}

async fn set(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let id = sync.sync.id;
    let mut draft = sync.sync.settings.clone();
    if let Some(name) = args.value("name") {
        name.clone_into(&mut draft.name);
    }
    apply(&app, &mut draft, &args)?;
    match (
        args.has("review-first-run"),
        args.has("no-review-first-run"),
    ) {
        (true, true) => {
            return Err(Failure::usage(
                "--review-first-run and --no-review-first-run: choose one",
            ));
        }
        (false, true) => draft.review_first_run = false,
        _ => {}
    }
    match (args.has("enable"), args.has("disable")) {
        (true, true) => return Err(Failure::usage("--enable and --disable: choose one")),
        (true, false) => draft.enabled = true,
        (false, true) => draft.enabled = false,
        (false, false) => {}
    }
    if draft.name != sync.sync.settings.name {
        app.is_free(Kind::Sync, &draft.name).await?;
    }
    let change = app.changes_setup().await?;
    if args.has("enable") {
        change.may_enable(Kind::Sync, &sync.sync.settings.name)?;
    }
    if draft != sync.sync.settings {
        core.update_sync(id, draft).await?;
    }
    if let Some(target) = args.value("add-target") {
        let location = side(&app, target, true).await?;
        core.add_sync_target(id, location).await?;
    }
    if let Some(target) = args.value("remove-target") {
        let location = existing_side(&app, target).await?;
        let pair = sync
            .targets
            .iter()
            .find(|pair| pair.location_id == location.id)
            .ok_or_else(|| {
                Failure::new(
                    ErrorKind::NotFound,
                    "cli.sync.no-such-target",
                    format!(
                        "\"{}\" is not one of this sync's other folders",
                        location.name
                    ),
                )
            })?;
        core.remove_sync_target(pair.pair_id).await?;
    }
    app.record(change).await?;
    let shown = shown(&core, core.sync(id).await?).await?;
    app.out.result(&shown, describe);
    Ok(())
}

async fn reset(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let core = app.core().await?;
    core.reset_sync(sync.sync.id).await?;
    let shown = shown(&core, core.sync(sync.sync.id).await?).await?;
    app.out.result(&shown, |shown| {
        format!(
            "\"{}\" no longer remembers its earlier runs. No file was touched; its next run is \
             a first run, which deletes nothing.",
            shown.overview.sync.settings.name
        )
    });
    Ok(())
}

async fn remove(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<sync>")?;
    args.done()?;
    if app.removes_waiting(Kind::Sync, &name).await? {
        return Ok(());
    }
    let sync = app.sync(&name).await?;
    let core = app.core().await?;
    let empty = args.has("empty-trash");
    if empty {
        unlock_for(&app, &sync).await?;
    }
    let change = app.changes_setup().await?;
    core.remove_sync(sync.sync.id, empty).await?;
    app.record(change).await?;
    app.out.result(&sync, |sync| {
        format!(
            "Removed the sync \"{}\". Its files are where they were, in every folder.",
            sync.sync.settings.name
        )
    });
    Ok(())
}

// ----------------------------------------------------------------- runs

/// Unlocks every vault a sync touches, so that a run does not wait for a
/// password nobody is asked for.
async fn unlock_for(app: &App, sync: &SyncOverview) -> Result<(), Failure> {
    let core = app.core().await?;
    let mut locations = vec![sync.sync.settings.hub_location_id];
    locations.extend(
        sync.targets
            .iter()
            .filter(|target| target.enabled)
            .map(|target| target.location_id),
    );
    for id in locations {
        let location = core.location(id).await?;
        if location.kind == LocationKind::Vault
            && let Some(vault) = location.vault_id
        {
            app.unlock(vault).await?;
        }
    }
    Ok(())
}

/// What `plan` prints.
#[derive(Serialize)]
struct PlanShown {
    sync_id: i64,
    nothing_to_do: bool,
    targets: Vec<PlanTarget>,
}

#[derive(Serialize)]
struct PlanTarget {
    target: String,
    #[serde(flatten)]
    plan: PairPlan,
    items: Vec<PlanItemRecord>,
    items_not_shown: u32,
}

fn guard_lines(guards: &[ferry_ffi::SyncGuard]) -> String {
    guards
        .iter()
        .map(|guard| format!("  ! {}\n", guard.message))
        .collect()
}

/// Why a run or a target is waiting: the code its record carries, and
/// under it the words for the code where the table has them (`ferry
/// errors`). A sync through a vault that was unlocked to skip unreadable
/// entries is the case that needs the words: nothing is out of reach, and
/// the run is refused so that a skipped file is not taken for a deleted
/// one (SPEC §10.4).
fn waiting_lines(what: &str, detail: &str) -> String {
    let mut text = format!("  {what}: {detail}\n");
    if let Some(words) = ferry_ffi::error_words(detail.to_owned()) {
        text.push_str(&format!("    {words}\n"));
    }
    text
}

fn describe_plan(shown: &PlanShown) -> String {
    let mut text = String::new();
    for target in &shown.targets {
        text.push_str(&format!("folder {}\n", target.target));
        if let Some(waiting) = &target.plan.waiting {
            text.push_str(&waiting_lines("cannot be previewed now", waiting));
            continue;
        }
        let summary = &target.plan.summary;
        if target.plan.changes == 0 {
            text.push_str("  nothing to do\n");
        } else {
            text.push_str(&format!(
                "  {} to this folder ({}), {} to the first folder ({}), {} removed in this \
                 folder, {} in the first folder, {} renamed, {} conflict(s)\n",
                summary.copy_to_target,
                out::size(summary.bytes_to_target),
                summary.copy_to_hub,
                out::size(summary.bytes_to_hub),
                summary.removes_on_target,
                summary.removes_on_hub,
                summary.renames,
                summary.conflicts
            ));
        }
        text.push_str(&guard_lines(&target.plan.guards));
        let rows: Vec<Vec<String>> = target
            .items
            .iter()
            .map(|item| {
                vec![
                    format!("  {}", action_word(item.action)),
                    side_word(item.side).to_owned(),
                    item.path.clone(),
                    item.reason.clone(),
                ]
            })
            .collect();
        if !rows.is_empty() {
            text.push_str(&out::table(&["  DO", "", "PATH", "WHY"], &rows));
        }
        if target.items_not_shown > 0 {
            text.push_str(&format!(
                "  … and {} more (--limit)\n",
                target.items_not_shown
            ));
        }
    }
    text
}

async fn plan(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let limit = args.number::<u32>("limit")?.unwrap_or(200).max(1);
    let core = app.core().await?;
    unlock_for(&app, &sync).await?;
    let preview = core.preview_sync(sync.sync.id).await?;
    let mut targets = Vec::new();
    for plan in preview.pairs() {
        let page = preview.items(plan.pair_id, 0, limit, !args.has("all"));
        targets.push(PlanTarget {
            target: name_of(&core, plan.location_id).await,
            items_not_shown: page
                .total
                .saturating_sub(u32::try_from(page.items.len()).unwrap_or(u32::MAX)),
            items: page.items,
            plan,
        });
    }
    let shown = PlanShown {
        sync_id: sync.sync.id,
        nothing_to_do: preview.is_empty(),
        targets,
    };
    app.out.result(&shown, describe_plan);
    Ok(())
}

/// What `run` and `approve` print.
#[derive(Serialize)]
struct RunShown {
    sync: String,
    #[serde(flatten)]
    outcome: RunOutcome,
    /// The command's exit status, which says the same as `run.result`.
    exit: u8,
}

const fn exit_of(result: Option<RunResult>) -> u8 {
    match result {
        Some(RunResult::Done) => 0,
        Some(RunResult::DoneWithIssues) => EXIT_SYNC_ISSUES,
        Some(RunResult::StoppedByGuard) => EXIT_SYNC_STOPPED,
        Some(RunResult::Waiting) => EXIT_SYNC_WAITING,
        Some(RunResult::Failed) | None => EXIT_SYNC_FAILED,
    }
}

fn describe_run(shown: &RunShown) -> String {
    let run = &shown.outcome.run;
    let counts = &run.counts;
    let mut text = format!(
        "{}: {} (run #{})\n",
        shown.sync,
        result_word(run.result),
        run.id
    );
    if let Some(code) = &run.error_code {
        text.push_str(&format!("  why: {code}\n"));
    }
    if run.result == Some(RunResult::Waiting)
        && let Some(detail) = &run.detail
    {
        text.push_str(&waiting_lines("waiting for", detail));
    }
    // One target can wait while the run as a whole went ahead.
    for pair in &shown.outcome.pairs {
        if pair.result == RunResult::Waiting
            && run.result != Some(RunResult::Waiting)
            && let Some(detail) = &pair.detail
        {
            text.push_str(&waiting_lines("one folder is waiting for", detail));
        }
    }
    if counts.files_to_target + counts.files_to_hub + counts.trashed + counts.renamed > 0 {
        text.push_str(&format!(
            "  {} to the other folders ({}), {} to the first folder ({}), {} to trash, {} renamed\n",
            counts.files_to_target,
            out::size(counts.bytes_to_target),
            counts.files_to_hub,
            out::size(counts.bytes_to_hub),
            counts.trashed,
            counts.renamed
        ));
    }
    if counts.conflicts + counts.skipped + counts.failed > 0 {
        text.push_str(&format!(
            "  {} conflict(s), {} skipped, {} failed: ferry sync history {} --run {}\n",
            counts.conflicts, counts.skipped, counts.failed, shown.sync, run.id
        ));
    }
    for pair in &shown.outcome.pairs {
        text.push_str(&guard_lines(&pair.guards));
    }
    if shown.outcome.needs_approval {
        text.push_str(&format!(
            "Nothing was changed. See the changes with 'ferry sync plan {0}', then 'ferry sync \
             approve {0}'.\n",
            shown.sync
        ));
    }
    text
}

/// Shows a run's items as they finish, on a terminal.
struct Following {
    out: Out,
}

impl EventListener for Following {
    fn on_event(&self, event: Event) {
        match event {
            Event::SyncPairScanning { .. } => self.out.progress("comparing the folders"),
            Event::SyncItemStarted { action, path, .. } => {
                self.out
                    .progress(&format!("{} {path}", action_word(action)));
            }
            _ => {}
        }
    }
}

async fn finish_run(app: &App, name: &str, run: Arc<SyncRun>) -> Result<(), Failure> {
    let core = app.core().await?;
    let subscription = core.subscribe(Arc::new(Following {
        out: app.out.clone(),
    }))?;
    app.goes_on();
    let outcome = app.ended(run).await;
    subscription.cancel();
    app.out.progress_done();
    let outcome = outcome?;
    let exit = exit_of(outcome.run.result);
    let shown = RunShown {
        sync: name.to_owned(),
        outcome,
        exit,
    };
    app.out.result(&shown, describe_run);
    if exit == 0 {
        Ok(())
    } else {
        Err(Failure::Quiet(exit))
    }
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let core = app.core().await?;
    unlock_for(&app, &sync).await?;
    let id = sync.sync.id;
    let started = if args.has("yes") {
        core.start_sync_approved(id, RunTrigger::Manual)?
    } else {
        core.start_sync(id, RunTrigger::Manual)?
    };
    finish_run(&app, &sync.sync.settings.name, started).await
}

/// What `stop` prints.
#[derive(Serialize)]
struct Stopped {
    /// One was running.
    was_running: bool,
}

async fn stop(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let runs = core.running_syncs();
    let runs: Vec<_> = runs
        .iter()
        .filter(|run| run.sync_id() == sync.sync.id)
        .collect();
    for run in &runs {
        run.cancel();
    }
    let stopped = Stopped {
        was_running: !runs.is_empty(),
    };
    let name = &sync.sync.settings.name;
    app.out.result(&stopped, |stopped| {
        if stopped.was_running {
            format!("{name} stops. What is done stays done; the next run does the rest.")
        } else {
            format!("{name} is not running.")
        }
    });
    Ok(())
}

async fn approve(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let name = &sync.sync.settings.name;
    let Some(stopped) = core.pending_approval(sync.sync.id).await? else {
        return Err(Failure::new(
            ErrorKind::Conflict,
            "sync.not_stopped",
            format!("\"{name}\" has no run that needs approval; 'ferry sync run {name}' runs it"),
        ));
    };
    unlock_for(&app, &sync).await?;
    finish_run(&app, name, core.approve_run(stopped.id)?).await
}

async fn status(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let only = args.maybe();
    args.done()?;
    let core = app.core().await?;
    let mut all = Vec::new();
    match only {
        Some(name) => all.push(shown(&core, app.sync(&name).await?).await?),
        None => {
            for overview in core.syncs().await? {
                all.push(shown(&core, overview).await?);
            }
        }
    }
    app.out.result(&all, |all| {
        if all.is_empty() {
            return "No syncs yet.".to_owned();
        }
        let rows: Vec<Vec<String>> = all
            .iter()
            .map(|shown| {
                vec![
                    shown.overview.sync.settings.name.clone(),
                    last_word(shown),
                    shown.overview.open_conflicts.to_string(),
                    shown.overview.issues.to_string(),
                ]
            })
            .collect();
        out::table(&["NAME", "LAST RUN", "CONFLICTS", "PROBLEMS"], &rows)
    });
    Ok(())
}

/// The runs of every sync, newest first.
async fn history_of_all(app: &App, args: &Args) -> Result<(), Failure> {
    for flag in ["run", "targets"] {
        if args.has(flag) {
            return Err(Failure::usage(format!(
                "--{flag} needs a sync: ferry sync history <sync>"
            )));
        }
    }
    let core = app.core().await?;
    let limit = args.number::<u32>("limit")?.unwrap_or(20);
    let mut all = Vec::new();
    for sync in core.syncs().await? {
        let name = sync.sync.settings.name;
        let runs = core.sync_runs(sync.sync.id, None, limit).await?.runs;
        all.extend(runs.into_iter().map(|run| (name.clone(), run)));
    }
    all.sort_by_key(|(_, run)| std::cmp::Reverse((run.started_ms, run.id)));
    all.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    let (names, runs): (Vec<_>, Vec<_>) = all.into_iter().unzip();
    app.out.result(&runs, |runs| {
        if runs.is_empty() {
            return "Nothing has run yet.".to_owned();
        }
        let rows: Vec<Vec<String>> = runs
            .iter()
            .zip(&names)
            .map(|(run, name)| {
                vec![
                    format!("#{}", run.id),
                    name.clone(),
                    out::time(run.started_ms),
                    result_word(run.result).to_owned(),
                    files_word(run),
                    run.detail.clone().unwrap_or_default(),
                ]
            })
            .collect();
        out::table(
            &["RUN", "SYNC", "STARTED", "RESULT", "FILES", "DETAIL"],
            &rows,
        )
    });
    Ok(())
}

async fn history(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let Some(name) = args.maybe() else {
        return history_of_all(&app, &args).await;
    };
    let sync = app.sync(&name).await?;
    args.done()?;
    let core = app.core().await?;
    if args.has("targets") {
        let Some(run) = args.number::<i64>("run")? else {
            return Err(Failure::usage("--targets needs a run: --run ID"));
        };
        // Kept with the run (SPEC §6.11): one line a target, in order.
        let pairs = core.sync_run_pairs(run).await?;
        let mut names = Vec::new();
        for pair in &pairs {
            let location = sync
                .targets
                .iter()
                .find(|target| target.pair_id == pair.pair_id)
                .map(|target| target.location_id);
            names.push(match location {
                Some(location) => name_of(&core, location).await,
                None => format!("a folder no longer in the sync (#{})", pair.pair_id),
            });
        }
        app.out.result(&pairs, |pairs: &Vec<PairOutcome>| {
            if pairs.is_empty() {
                return "Nothing was kept for that run's folders.".to_owned();
            }
            let rows: Vec<Vec<String>> = pairs
                .iter()
                .zip(&names)
                .map(|(pair, name)| {
                    vec![
                        name.clone(),
                        result_word(Some(pair.result)).to_owned(),
                        pair.done.to_string(),
                        pair.failed.to_string(),
                        pair.conflicts.to_string(),
                        pair.guards
                            .iter()
                            .map(|guard| guard.message.clone())
                            .chain(pair.detail.clone())
                            .collect::<Vec<_>>()
                            .join("; "),
                    ]
                })
                .collect();
            out::table(
                &["FOLDER", "RESULT", "DONE>", "FAILED>", "CONFLICTS>", "WHY"],
                &rows,
            )
        });
        return Ok(());
    }
    if let Some(run) = args.number::<i64>("run")? {
        let mut items = Vec::new();
        let mut after = None;
        loop {
            let page = core.sync_run_items(run, None, None, after, 500).await?;
            items.extend(page.items);
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
        app.out.result(&items, |items| {
            let rows: Vec<Vec<String>> = items
                .iter()
                .map(|item| {
                    vec![
                        action_word(item.action).to_owned(),
                        side_word(item.side).to_owned(),
                        item.path.clone(),
                        words(&format!("{:?}", item.state)),
                        item.error_message
                            .clone()
                            .or_else(|| item.error_code.clone())
                            .unwrap_or_default(),
                    ]
                })
                .collect();
            out::table(&["DID", "", "PATH", "STATE", "WHY"], &rows)
        });
        return Ok(());
    }
    let limit = args.number::<u32>("limit")?.unwrap_or(20);
    let runs = core.sync_runs(sync.sync.id, None, limit).await?.runs;
    app.out.result(&runs, |runs| {
        if runs.is_empty() {
            return "It has never run.".to_owned();
        }
        let rows: Vec<Vec<String>> = runs
            .iter()
            .map(|run| {
                vec![
                    format!("#{}", run.id),
                    out::time(run.started_ms),
                    result_word(run.result).to_owned(),
                    files_word(run),
                    run.detail.clone().unwrap_or_default(),
                ]
            })
            .collect();
        out::table(&["RUN", "STARTED", "RESULT", "FILES", "DETAIL"], &rows)
    });
    Ok(())
}

fn files_word(run: &RunRecord) -> String {
    format!(
        "{}↓ {}↑ {} trashed",
        run.counts.files_to_target, run.counts.files_to_hub, run.counts.trashed
    )
}

// ------------------------------------------------- conflicts and trash

async fn conflicts(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let only = args.maybe();
    args.done()?;
    let core = app.core().await?;
    let sync = match only {
        Some(name) => Some(app.sync(&name).await?.sync.id),
        None => None,
    };
    let mut all: Vec<ConflictRecord> = Vec::new();
    let mut after = None;
    loop {
        let page = core.conflicts(sync, !args.has("all"), after, 500).await?;
        all.extend(page.conflicts);
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    app.out.result(&all, |all| {
        if all.is_empty() {
            return "No conflicts to resolve.".to_owned();
        }
        let rows: Vec<Vec<String>> = all
            .iter()
            .map(|conflict| {
                vec![
                    format!("#{}", conflict.id),
                    conflict.path.clone(),
                    words(&format!("{:?}", conflict.kind)),
                    if conflict.open {
                        "open".to_owned()
                    } else {
                        conflict
                            .resolution
                            .map_or_else(|| "resolved".to_owned(), |how| words(&format!("{how:?}")))
                    },
                    conflict.kept_copy.clone().unwrap_or_default(),
                ]
            })
            .collect();
        format!(
            "{}Resolve one with: ferry sync resolve <number> --keep hub|target|both\n\
             (hub keeps the version in the first folder, target the one in the other folder)\n",
            out::table(&["", "PATH", "KIND", "STATE", "COPY KEPT AS"], &rows)
        )
    });
    Ok(())
}

async fn resolve(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let text = args.next("<conflict>")?;
    args.done()?;
    let id: i64 = text.trim_start_matches('#').parse().map_err(|_| {
        Failure::usage(format!(
            "{text}: a conflict's number, as 'ferry sync conflicts' lists it"
        ))
    })?;
    let choice = match args.required("keep")? {
        "hub" => ConflictChoice::KeepHub,
        "target" => ConflictChoice::KeepTarget,
        "both" => ConflictChoice::KeepBoth,
        other => {
            return Err(Failure::usage(format!(
                "--keep {other}: hub, target or both"
            )));
        }
    };
    let core = app.core().await?;
    let conflict = core.conflict(id).await?;
    unlock_for(&app, &core.sync(conflict.sync_id).await?).await?;
    let settled = core.resolve_conflict(id, choice).await?;
    let after = core.conflict(id).await?;
    app.out.result(&after, |after| {
        if settled {
            format!("Resolved: {}", after.path)
        } else {
            format!(
                "{} changed while it waited, so it is still open. Run the sync and look again.",
                after.path
            )
        }
    });
    if settled {
        Ok(())
    } else {
        Err(Failure::Quiet(EXIT_SYNC_ISSUES))
    }
}

async fn trash(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    args.done()?;
    let core = app.core().await?;
    if args.has("empty") {
        unlock_for(&app, &sync).await?;
        let removed = core.empty_sync_trash(sync.sync.id).await?;
        app.out
            .result(&serde_json::json!({ "removed": removed }), |_| {
                format!("Deleted {removed} files from trash, permanently.")
            });
        return Ok(());
    }
    let mut all = Vec::new();
    for target in &sync.targets {
        let mut after = None;
        loop {
            let page = core.sync_trash(target.pair_id, after, 500).await?;
            all.extend(page.entries);
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
    }
    if let Some(id) = args.number::<i64>("restore")? {
        let entry = all.iter().find(|entry| entry.id == id).ok_or_else(|| {
            Failure::new(
                ErrorKind::NotFound,
                "sync.trash.gone",
                format!("#{id} is not in this sync's trash"),
            )
        })?;
        unlock_for(&app, &sync).await?;
        core.restore_trash(entry.pair_id, id).await?;
        app.out
            .result(entry, |entry| format!("Put back: {}", entry.original_path));
        return Ok(());
    }
    app.out.result(&all, |all| {
        if all.is_empty() {
            return "The trash is empty.".to_owned();
        }
        let rows: Vec<Vec<String>> = all
            .iter()
            .map(|entry| {
                vec![
                    format!("#{}", entry.id),
                    match entry.side {
                        SyncSide::Hub => "first".to_owned(),
                        SyncSide::Target => "other".to_owned(),
                    },
                    entry.original_path.clone(),
                    entry.size.map(out::size).unwrap_or_default(),
                    out::time(entry.trashed_ms),
                ]
            })
            .collect();
        out::table(&["", "FOLDER", "WAS AT", "SIZE", "TRASHED"], &rows)
    });
    Ok(())
}

async fn exclude(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    let path = args.next("<path>")?;
    args.done()?;
    let core = app.core().await?;
    let pair = match args.value("target") {
        None => None,
        Some(target) => {
            let location = existing_side(&app, target).await?;
            Some(
                sync.targets
                    .iter()
                    .find(|pair| pair.location_id == location.id)
                    .map(|pair| pair.pair_id)
                    .ok_or_else(|| {
                        Failure::new(
                            ErrorKind::NotFound,
                            "cli.sync.no-such-target",
                            format!(
                                "\"{}\" is not one of this sync's other folders",
                                location.name
                            ),
                        )
                    })?,
            )
        }
    };
    unlock_for(&app, &sync).await?;
    let outcome = core
        .exclude(
            sync.sync.id,
            pair,
            path.trim_matches('/').to_owned(),
            args.has("folder") || path.ends_with('/'),
            args.has("remove-copies"),
        )
        .await?;
    app.out.result(&outcome, |outcome| {
        let mut text = format!("Not synced from now on: {}\n", path.trim_matches('/'));
        if outcome.removed > 0 {
            text.push_str(&format!(
                "Removed {} copies from the other folders, freeing {}.\n",
                outcome.removed,
                out::size(outcome.freed)
            ));
        }
        for kept in &outcome.kept {
            text.push_str(&format!(
                "Kept, because it holds changes of its own: {kept}\n"
            ));
        }
        text
    });
    Ok(())
}

async fn include(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let sync = app.sync(&args.next("<sync>")?).await?;
    let path = args.next("<path>")?;
    args.done()?;
    let core = app.core().await?;
    let wanted = path.trim_matches('/');
    let found: Vec<_> = core
        .exclusions(sync.sync.id)
        .await?
        .into_iter()
        .filter(|exclusion| exclusion.path == wanted)
        .collect();
    if found.is_empty() {
        return Err(Failure::new(
            ErrorKind::NotFound,
            "cli.sync.not-excluded",
            format!("\"{wanted}\" is not something this sync skips"),
        ));
    }
    for exclusion in &found {
        core.include(exclusion.id).await?;
    }
    app.out.result(&found, |_| {
        format!("Synced again: {wanted}. The next run copies it.")
    });
    Ok(())
}

async fn due(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let found = core.due_syncs(args.has("opened")).await?;
    if !args.has("run") {
        let mut named = Vec::new();
        for due in &found {
            named.push(core.sync(due.sync_id).await?.sync.settings.name);
        }
        app.out.result(&found, |_| {
            if named.is_empty() {
                "No sync is due.".to_owned()
            } else {
                format!("Due: {}", named.join(", "))
            }
        });
        return Ok(());
    }
    let mut worst = 0;
    for due in found {
        let sync = core.sync(due.sync_id).await?;
        unlock_for(&app, &sync).await?;
        let started = core.start_sync(due.sync_id, due.trigger)?;
        match finish_run(&app, &sync.sync.settings.name, started).await {
            Ok(()) => {}
            Err(Failure::Quiet(status)) => worst = worst.max(status),
            Err(other) => return Err(other),
        }
    }
    if worst == 0 {
        Ok(())
    } else {
        Err(Failure::Quiet(worst))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_run_says_what_for_in_code_and_in_words() {
        // A vault unlocked to skip unreadable entries: the run is refused
        // and says why (SPEC §10.4), with the exit status of any wait.
        let lines = waiting_lines("waiting for", "locked.skipping_unreadable:target");
        let mut lines = lines.lines();
        assert_eq!(
            lines.next(),
            Some("  waiting for: locked.skipping_unreadable:target")
        );
        let words = lines.next().expect("words under the code");
        assert!(
            words.contains("skipping damaged files") && words.contains("unlock it without"),
            "{words}"
        );
        assert_eq!(exit_of(Some(RunResult::Waiting)), EXIT_SYNC_WAITING);

        // A locked vault has words too, and so has a condition.
        assert_eq!(
            waiting_lines("waiting for", "locked:hub"),
            "  waiting for: locked:hub\n    It is locked.\n"
        );
        assert_eq!(
            waiting_lines("cannot be previewed now", "not_on_wifi"),
            "  cannot be previewed now: not_on_wifi\n    Waiting for Wi-Fi.\n"
        );
    }
}

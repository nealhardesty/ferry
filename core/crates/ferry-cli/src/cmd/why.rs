//! `ferry why`: whether a file is synced, by which sync, and what was last
//! done with it; or what leaves it out (SPEC §28.9).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_daemon::now_ms;
use ferry_ffi::{
    Core, LastDone, LocationKind, LocationRecord, RunTrigger, SyncAction, SyncItemState, WhyNot,
    WhyPath, error_words,
};
use serde::Serialize;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action, out};

pub(crate) const COMMAND: Command = Command {
    name: "why",
    summary: "why a file is synced or not, and what was last done with it",
    about: "Give a file or folder of this computer as you would to any program, or\n\
            <location>:<path>. It need not be there any more.\n\n  \
            ferry why taxes/2026.pdf\n  ferry why NAS:papers/taxes/2026.pdf",
    actions: &[action!(
        "",
        "<file>",
        "say by which sync it is synced, or which rule leaves it out",
        &[],
        run
    )],
};

/// What `why` prints.
#[derive(Serialize)]
struct Answer {
    /// As it was asked about.
    file: String,
    /// One for each pair of folders that has it. Empty: no sync has it.
    syncs: Vec<WhyPath>,
}

/// A path without links in it, as far as it is there.
fn real(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            return missing
                .iter()
                .rev()
                .fold(real, |path, name| path.join(name));
        }
        match (at.file_name(), at.parent()) {
            (Some(name), Some(parent)) => {
                missing.push(name);
                at = parent;
            }
            _ => return path.to_owned(),
        }
    }
}

/// The places among the locations that a path of this computer is at. The
/// path may be a link, which is synced as little as what it points to is
/// looked up: so its folder is looked up, and its own name kept.
fn places(locations: &[LocationRecord], path: &Path) -> Vec<(i64, String)> {
    let whole = match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) => real(folder).join(name),
        _ => path.to_owned(),
    };
    locations
        .iter()
        .filter(|location| location.kind == LocationKind::Device)
        .filter_map(|location| {
            let folder = real(Path::new(&location.path));
            let inside = whole.strip_prefix(&folder).ok()?.to_str()?;
            Some((location.id, inside.to_owned()))
        })
        .collect()
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let file = args.next("a file")?;
    args.done()?;
    let core = app.core().await?;
    let locations = core.locations().await?;
    let named = file
        .split_once(':')
        .filter(|(name, _)| locations.iter().any(|location| location.name == *name));
    let here = app.folder_here(&file)?.is_some();
    let asked = if let (Some(_), false) = (named, here) {
        let target = app.address(&file).await?;
        vec![(target.location.id, target.path)]
    } else {
        let path = if let Some(rest) = file.strip_prefix("~/") {
            PathBuf::from(app.caller.variable("HOME").unwrap_or_default()).join(rest)
        } else {
            app.at(&file)?
        };
        places(&locations, &path)
    };
    // The same folder can be reached through two locations.
    let mut syncs = BTreeMap::new();
    for (location, path) in asked {
        for why in core.why(location, &path).await? {
            let key = (why.sync_id, why.other_location_id, why.path.clone());
            syncs.entry(key).or_insert(why);
        }
    }
    let answer = Answer {
        file,
        syncs: syncs.into_values().collect(),
    };
    let name = |id: i64| {
        let found = locations.iter().find(|location| location.id == id);
        found.map_or_else(|| format!("#{id}"), shown)
    };
    let setup = app.setup.place().file.to_string_lossy().into_owned();
    let paths = file_paths(&core, &answer).await?;
    app.out.result(&answer, |answer| {
        if answer.syncs.is_empty() {
            return format!(
                "No sync has {}. 'ferry sync list' shows their folders.",
                answer.file
            );
        }
        let all = answer.syncs.iter().map(|why| {
            let line = Line {
                why,
                name: &name,
                setup: &setup,
                paths: &paths,
            };
            line.text()
        });
        all.collect::<Vec<_>>().join("\n\n")
    });
    Ok(())
}

/// A location as a person knows it: a folder of this computer by its path.
fn shown(location: &LocationRecord) -> String {
    if location.kind == LocationKind::Device {
        location.path.clone()
    } else {
        location.name.clone()
    }
}

/// The folders of this computer among the locations whose `.syncignore`
/// is named, to write it as a path.
async fn file_paths(core: &Core, answer: &Answer) -> Result<BTreeMap<i64, String>, Failure> {
    let needed = answer
        .syncs
        .iter()
        .any(|why| matches!(why.left_out, Some(WhyNot::File { .. })));
    if !needed {
        return Ok(BTreeMap::new());
    }
    Ok(core
        .locations()
        .await?
        .into_iter()
        .filter(|location| location.kind == LocationKind::Device)
        .map(|location| (location.id, location.path))
        .collect())
}

/// One answer, in words.
struct Line<'a> {
    why: &'a WhyPath,
    name: &'a dyn Fn(i64) -> String,
    setup: &'a str,
    paths: &'a BTreeMap<i64, String>,
}

impl Line<'_> {
    fn text(&self) -> String {
        let why = self.why;
        let (here, there) = (
            (self.name)(why.location_id),
            (self.name)(why.other_location_id),
        );
        let sync = format!("\"{}\" ({here} with {there})", why.sync_name);
        let mut lines = Vec::new();
        if let Some(out) = &why.left_out {
            lines.push(format!("Not synced by {sync}:"));
            lines.push(self.left_out(out));
        } else {
            lines.push(match (why.synced_ms, why.there) {
                (Some(at), _) if why.unchanged => format!(
                    "Synced by {sync}. Both sides were the same {} ago, and it has not changed \
                     here since.",
                    self.ago(at)
                ),
                (Some(_), true) => {
                    format!("Synced by {sync}. It has changed here since its last run.")
                }
                (Some(_), false) => {
                    format!("Synced by {sync}. It is gone from here since its last run.")
                }
                (None, true) => format!("In {sync}, and not synced yet."),
                (None, false) => {
                    format!("In {sync}, which would sync it. It is not there.")
                }
            });
        }
        if let Some(problem) = &why.problem {
            let words = error_words(problem.clone()).unwrap_or_else(|| problem.clone());
            lines.push(format!("It cannot be synced: {words}"));
        }
        if why.in_conflict {
            lines.push(format!(
                "It is in conflict: 'ferry sync conflicts \"{}\"'.",
                why.sync_name
            ));
        }
        if let Some(last) = &why.last {
            lines.push(self.done(last));
        }
        if !why.enabled {
            lines.push("The sync is switched off.".to_owned());
        }
        if why.paused.is_some() {
            lines.push("The sync is paused: 'ferry resume'.".to_owned());
        }
        if why.other_side_unread {
            lines.push(format!(
                "{there} did not answer, so a .syncignore there is not taken into account."
            ));
        }
        lines.join("\n  ")
    }

    fn ago(&self, at: i64) -> String {
        out::lasting(now_ms() - at)
    }

    fn done(&self, last: &LastDone) -> String {
        let side = if last.in_first_folder == self.why.in_first_folder {
            (self.name)(self.why.location_id)
        } else {
            (self.name)(self.why.other_location_id)
        };
        let what = match last.action {
            SyncAction::Copy => format!("copied to {side}"),
            SyncAction::Trash => format!("moved to the trash in {side}"),
            SyncAction::Delete => format!("deleted in {side}"),
            SyncAction::Rename => format!("moved in {side}"),
            SyncAction::CreateDir => format!("made in {side}"),
            SyncAction::RemoveDir => format!("removed in {side}"),
            SyncAction::Record => "found to be the same on both sides".to_owned(),
            SyncAction::Forget => "gone from both sides".to_owned(),
            SyncAction::Conflict => "changed on both sides, which is a conflict".to_owned(),
            SyncAction::Skip => "left alone".to_owned(),
        };
        let code = last.error_code.as_deref();
        let because = code
            .map(|code| error_words(code.to_owned()).unwrap_or_else(|| code.to_owned()))
            .map(|words| format!(" {words}"))
            .unwrap_or_default();
        let what = match last.state {
            SyncItemState::Done => format!("{what}.{because}"),
            SyncItemState::Failed => format!("not {what}.{because}"),
            SyncItemState::Skipped => format!("left alone.{because}"),
            SyncItemState::Planned | SyncItemState::Running => {
                format!("to be {what}, and the run stopped before that.")
            }
        };
        let when = last
            .at_ms
            .map(|at| format!(", {} ago", self.ago(at)))
            .unwrap_or_default();
        let by = match last.trigger {
            Some(RunTrigger::Manual) => " by hand",
            Some(RunTrigger::OnChange) => " after a change",
            Some(RunTrigger::Scheduled) => " on its schedule",
            _ => "",
        };
        format!("Last (run {}{by}{when}): {what}", last.run_id)
    }

    fn left_out(&self, out: &WhyNot) -> String {
        // The pattern may match a folder that it is in.
        let at = |at: &str| {
            if at == self.why.path {
                String::new()
            } else {
                format!(", which leaves out {at}")
            }
        };
        match out {
            WhyNot::Own => "it is one of Ferry's own files.".to_owned(),
            WhyNot::BuiltIn { at: path, pattern } => {
                format!("{pattern} is never synced{}.", at(path))
            }
            WhyNot::Git { at: path } => format!(
                "{path} holds a Git repository's own data. 'ferry sync set \"{}\" --help' says \
                 how to include it.",
                self.why.sync_name
            ),
            WhyNot::Setting {
                at: path,
                line,
                pattern,
            } => format!(
                "pattern {line} of the sync, \"{pattern}\"{}. It is under skip in {}.",
                at(path),
                self.setup
            ),
            WhyNot::File {
                at: path,
                location_id,
                file,
                line,
                pattern,
            } => {
                let file = match self.paths.get(location_id) {
                    Some(folder) => format!("{}/{file}", folder.trim_end_matches('/')),
                    None => format!("{}:{file}", (self.name)(*location_id)),
                };
                format!("line {line} of {file}, \"{pattern}\"{}.", at(path))
            }
            WhyNot::Told { at: path } => format!(
                "somebody left {path} out of it. 'ferry sync include \"{}\" \"{path}\"' takes it \
                 in again.",
                self.why.sync_name
            ),
            WhyNot::Unreadable { at: path } => format!(
                "the .syncignore in {} cannot be read. Correct it or delete it.",
                if path.is_empty() {
                    "the top folder"
                } else {
                    path
                }
            ),
            WhyNot::TooLarge { limit } => {
                format!("it is larger than {}, the sync's limit.", out::size(*limit))
            }
            WhyNot::TooOld { since_ms } => format!(
                "it was last changed before {} UTC, the sync's limit.",
                out::time(*since_ms)
            ),
        }
    }
}

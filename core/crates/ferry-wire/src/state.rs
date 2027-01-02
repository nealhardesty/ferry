//! How every sync is, for a screen (SPEC §28.9).
//!
//! The daemon sends all of it once and then each sync that changed
//! ([`StatePart`]); [`State::apply`] puts the parts together. Codes are the
//! ones `--json` prints, with the words for them beside them, so that a
//! screen needs no list of its own.
//!
//! **No secret is ever here.** It has names, paths, numbers and codes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Every sync, put together from the parts that arrived.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct State {
    /// The syncs by their number.
    pub syncs: BTreeMap<i64, SyncState>,
}

/// A part of the state. The first parts of a connection make up all of it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatePart {
    /// Forget what was there: this begins all of it.
    pub from_the_start: bool,
    /// More parts follow that belong to the same moment.
    pub more: bool,
    /// The syncs that are new or have changed, whole.
    pub changed: Vec<SyncState>,
    /// The numbers of the syncs that are gone.
    pub gone: Vec<i64>,
}

/// One sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    /// Its number.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its place in the list, from 0.
    pub position: u32,
    /// Its standing (SPEC §5.8): `off`, `running`, `needs_approval`,
    /// `waiting`, `overdue`, `due`, `scheduled` or `idle`. What is paused
    /// is `waiting`, for `paused`, when it is owed a run.
    pub standing: String,
    /// It is overdue, whatever else holds it.
    pub overdue: bool,
    /// What holds it, when something does.
    pub waiting_for: Option<Reason>,
    /// Since when it is owed a run, in Unix milliseconds.
    pub owed_since_ms: Option<i64>,
    /// When a run that is owed is tried again, in Unix milliseconds, if it
    /// is left alone until then.
    #[serde(default)]
    pub retry_at_ms: Option<i64>,
    /// The last run that ended.
    pub last_run: Option<LastRun>,
    /// When its schedule next asks for a run, in Unix milliseconds.
    pub next_run_ms: Option<i64>,
    /// How far the run under way is.
    pub progress: Option<Progress>,
    /// Conflicts to resolve.
    pub conflicts: u64,
    /// Files it could not copy.
    pub problems: u64,
    /// It is paused.
    pub paused: Option<Paused>,
    /// What a person should know about how its folders are kept an eye on,
    /// in words. Empty when they are watched.
    pub folders: Vec<String>,
    /// What needs a person, the most pressing first. Empty when nothing
    /// does.
    pub needs: Vec<Need>,
}

/// How long a sync is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paused {
    /// Until then, in Unix milliseconds. `None`: until somebody resumes it.
    pub until_ms: Option<i64>,
}

/// A code, and the words for it where there are any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    /// The code.
    pub code: String,
    /// The words.
    pub words: Option<String>,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRun {
    /// Its number in the history.
    pub id: i64,
    /// When it started, in Unix milliseconds.
    pub started_ms: i64,
    /// When it ended.
    pub ended_ms: Option<i64>,
    /// How: `done`, `done_with_issues`, `stopped_by_guard`, `waiting` or
    /// `failed`.
    pub result: Option<String>,
    /// Why, when it did not simply end.
    pub why: Option<Reason>,
    /// Files it copied, both ways.
    pub files: u64,
    /// Bytes it copied, both ways.
    pub bytes: u64,
}

/// How far a run is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Progress {
    /// Its number in the history.
    pub run_id: i64,
    /// It still compares the folders: the totals may grow.
    pub comparing: bool,
    /// The file it last began.
    pub path: Option<String>,
    /// Changes made.
    pub items_done: u64,
    /// Changes to make, as far as is known.
    pub items_total: u64,
    /// Bytes copied.
    pub bytes_done: u64,
    /// Bytes to copy, as far as is known.
    pub bytes_total: u64,
}

/// Something that needs a person, and the command that deals with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    /// Which kind: `approval`, `vault`, `sign_in`, `failed`, `conflicts`,
    /// `problems` or `waiting`, for more than a day.
    pub kind: String,
    /// What it is, in words.
    pub words: String,
    /// The command line that deals with it, `ferry` left out.
    pub command: Vec<String>,
}

/// The most syncs in one part, so that a part always fits a frame.
const IN_ONE_PART: usize = 100;

impl State {
    /// Takes in a part.
    pub fn apply(&mut self, part: StatePart) {
        if part.from_the_start {
            self.syncs.clear();
        }
        for id in part.gone {
            self.syncs.remove(&id);
        }
        for sync in part.changed {
            self.syncs.insert(sync.id, sync);
        }
    }

    /// The parts that make `before` into this. With no `before`, all of it.
    /// Empty when nothing differs.
    #[must_use]
    pub fn parts_since(&self, before: Option<&Self>) -> Vec<StatePart> {
        let changed: Vec<&SyncState> = self
            .syncs
            .values()
            .filter(|sync| before.is_none_or(|before| before.syncs.get(&sync.id) != Some(sync)))
            .collect();
        let gone: Vec<i64> = before
            .map(|before| {
                before
                    .syncs
                    .keys()
                    .filter(|id| !self.syncs.contains_key(id))
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        if before.is_some() && changed.is_empty() && gone.is_empty() {
            return Vec::new();
        }
        let mut parts: Vec<StatePart> = changed
            .chunks(IN_ONE_PART)
            .map(|some| StatePart {
                changed: some.iter().map(|sync| (*sync).clone()).collect(),
                more: true,
                ..StatePart::default()
            })
            .collect();
        if parts.is_empty() {
            parts.push(StatePart::default());
        }
        parts[0].from_the_start = before.is_none();
        parts[0].gone = gone;
        if let Some(last) = parts.last_mut() {
            last.more = false;
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sync(id: i64, standing: &str) -> SyncState {
        SyncState {
            id,
            name: format!("sync {id}"),
            position: 0,
            standing: standing.to_owned(),
            overdue: false,
            waiting_for: None,
            owed_since_ms: None,
            retry_at_ms: None,
            last_run: None,
            next_run_ms: None,
            progress: None,
            conflicts: 0,
            problems: 0,
            paused: None,
            folders: Vec::new(),
            needs: Vec::new(),
        }
    }

    fn state(syncs: impl IntoIterator<Item = SyncState>) -> State {
        State {
            syncs: syncs.into_iter().map(|sync| (sync.id, sync)).collect(),
        }
    }

    #[test]
    fn the_parts_put_together_are_the_state() {
        let first = state((0..250).map(|id| sync(id, "idle")));
        let parts = first.parts_since(None);
        assert_eq!(parts.len(), 3);
        assert!(parts[0].from_the_start && parts[0].more && !parts[2].more);
        let mut seen = state([sync(999, "left over")]);
        for part in parts {
            seen.apply(part);
        }
        assert_eq!(seen, first);

        let mut second = first.clone();
        second.syncs.remove(&3);
        second.syncs.insert(7, sync(7, "running"));
        let parts = second.parts_since(Some(&first));
        assert_eq!(parts.len(), 1, "only what changed is sent");
        assert_eq!((parts[0].changed.len(), parts[0].gone.len()), (1, 1));
        for part in parts {
            seen.apply(part);
        }
        assert_eq!(seen, second);
        assert!(second.parts_since(Some(&second)).is_empty());
    }

    #[test]
    fn nothing_at_all_is_still_sent_once() {
        let parts = State::default().parts_since(None);
        assert_eq!(parts.len(), 1);
        assert!(parts[0].from_the_start && !parts[0].more);
    }
}

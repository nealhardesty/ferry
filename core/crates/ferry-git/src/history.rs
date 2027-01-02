//! Commits, and what differs between two versions of the files.

use std::collections::HashSet;
use std::path::Path;

use git2::{Delta, Diff, DiffDelta, DiffFindOptions, DiffLineType, DiffOptions, Oid, Patch, Sort};

use crate::error::{Error, Kind, Result};
use crate::repo::Repo;
use crate::status::{ChangeKind, count, look_at_files};

/// A file above this is not compared.
const FILE_LIMIT: u64 = 1024 * 1024;
/// A difference is cut after this many lines.
const LINE_LIMIT: usize = 20_000;
/// A list of files is cut after this many.
const FILES_LIMIT: usize = 3_000;
/// Lines are counted for this many files of a list, and no more.
const COUNTED: usize = 500;
/// How many commits one page looks at when it filters by path.
const LOOK: usize = 5_000;

/// A commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Its ID.
    pub id: String,
    /// The first line of its message.
    pub summary: String,
    /// The rest.
    pub body: String,
    /// Who wrote it.
    pub author_name: String,
    /// Their address.
    pub author_email: String,
    /// When, in Unix milliseconds.
    pub authored_ms: i64,
    /// Who committed it.
    pub committer_name: String,
    /// When, in Unix milliseconds.
    pub committed_ms: i64,
    /// The commits it follows.
    pub parents: Vec<String>,
    /// The remote had it when last asked.
    pub pushed: bool,
}

/// A page of history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// The commits, newest first.
    pub commits: Vec<Commit>,
    /// For the next page.
    pub next: Option<String>,
    /// The end is where a shallow clone was cut off.
    pub cut_off: bool,
}

/// Which two versions to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// The last commit and the files as they are.
    WorkingCopy,
    /// The last commit and what is staged.
    Staged,
    /// What is staged and the files as they are.
    Unstaged,
    /// A commit and the one before it.
    Commit(String),
}

/// One file of a difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffFile {
    /// Its path.
    pub path: String,
    /// Where it was before.
    pub old_path: Option<String>,
    /// How it changed.
    pub kind: ChangeKind,
    /// Lines added; `None`: not counted.
    pub added: Option<u32>,
    /// Lines removed.
    pub removed: Option<u32>,
}

/// Whether there are lines to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDiffState {
    /// The versions are the same.
    Same,
    /// They differ.
    Different,
    /// Over 1 MB.
    TooLarge,
    /// Not text.
    NotText,
}

/// Where a line is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// On both sides.
    Same,
    /// Only on the old side.
    Removed,
    /// Only on the new side.
    Added,
}

/// A line of a difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Where it is from.
    pub kind: LineKind,
    /// Its number on the old side.
    pub old: Option<u32>,
    /// Its number on the new side.
    pub new: Option<u32>,
    /// Its text, without its end.
    pub text: String,
}

/// Changed lines, with the unchanged ones around them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The first old line.
    pub old_start: u32,
    /// How many old lines.
    pub old_lines: u32,
    /// The first new line.
    pub new_start: u32,
    /// How many new lines.
    pub new_lines: u32,
    /// The function or heading it is in.
    pub heading: Option<String>,
    /// The lines.
    pub lines: Vec<Line>,
}

/// The difference in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// The file.
    pub path: String,
    /// Whether there are lines to show.
    pub state: FileDiffState,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// The lines were cut.
    pub truncated: bool,
    /// The changes.
    pub hunks: Vec<Hunk>,
}

impl FileDiff {
    fn without_lines(path: &str, state: FileDiffState) -> Self {
        Self {
            path: path.to_owned(),
            state,
            added: 0,
            removed: 0,
            truncated: false,
            hunks: Vec::new(),
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub(crate) fn summary(commit: &git2::Commit<'_>) -> String {
    commit.summary_bytes().map(text).unwrap_or_default()
}

impl Repo {
    /// Reads history from `start` (a branch or a commit; `None`: what is
    /// checked out), or from where the page before ended.
    ///
    /// # Errors
    ///
    /// `NotFound`, `git.branch.missing`, when there is no such start.
    pub fn history(
        &self,
        start: Option<&str>,
        path: Option<&str>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<History> {
        // The cursor names the commit the first page began at, so commits
        // made since do not shift the pages.
        let (from, skip) = match after {
            Some(after) => {
                let bad = || Error::new(Kind::NotFound, "git.branch.missing").at(after);
                let (id, skip) = after.split_once(':').ok_or_else(bad)?;
                let id = Oid::from_str(id).map_err(|_| bad())?;
                (id, skip.parse::<usize>().map_err(|_| bad())?)
            }
            None => match start {
                Some(start) => (self.commit_named(start)?.id(), 0),
                None => match self.head_id() {
                    Some(head) => (head, 0),
                    None => return Ok(History::default()),
                },
            },
        };
        let mut mine = self.git.revwalk()?;
        mine.push(from)?;
        mine.hide_glob("refs/remotes/*")?;
        let mine: HashSet<Oid> = mine.flatten().take(50_000).collect();

        let mut walk = self.git.revwalk()?;
        walk.set_sorting(Sort::TIME | Sort::TOPOLOGICAL)?;
        walk.push(from)?;
        let mut page = History::default();
        let mut at = skip;
        let mut walk = walk.skip(skip);
        loop {
            if page.commits.len() >= limit.max(1) || at - skip >= LOOK {
                if walk.next().is_some() {
                    page.next = Some(format!("{from}:{at}"));
                    return Ok(page);
                }
                break;
            }
            let Some(id) = walk.next() else {
                break;
            };
            at += 1;
            let commit = self.git.find_commit(id?)?;
            if let Some(path) = path.filter(|path| !path.is_empty())
                && !touches(&commit, Path::new(path))?
            {
                continue;
            }
            let pushed = !mine.contains(&commit.id());
            page.commits.push(describe(&commit, pushed));
        }
        page.cut_off = self.git.is_shallow();
        Ok(page)
    }

    /// One commit, by its ID or a branch.
    ///
    /// # Errors
    ///
    /// `NotFound`, `git.branch.missing`.
    pub fn commit_details(&self, id: &str) -> Result<Commit> {
        let commit = self.commit_named(id)?;
        let mut mine = self.git.revwalk()?;
        mine.push(commit.id())?;
        mine.hide_glob("refs/remotes/*")?;
        let pushed = mine.next().is_none();
        Ok(describe(&commit, pushed))
    }

    fn diff(&self, scope: &Scope, context: u32) -> Result<Diff<'_>> {
        let mut options = DiffOptions::new();
        options
            .context_lines(context.min(100))
            .ignore_submodules(true)
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .show_untracked_content(true)
            .include_typechange(true)
            // A look writes nothing, see `options` in `status.rs`.
            .update_index(false)
            .max_size(i64::try_from(FILE_LIMIT).unwrap_or(i64::MAX));
        let head = || -> Result<Option<git2::Tree<'_>>> {
            Ok(self.head_commit()?.map(|head| head.tree()).transpose()?)
        };
        let mut diff = match scope {
            Scope::WorkingCopy => self
                .git
                .diff_tree_to_workdir_with_index(head()?.as_ref(), Some(&mut options))?,
            Scope::Staged => {
                self.git
                    .diff_tree_to_index(head()?.as_ref(), None, Some(&mut options))?
            }
            Scope::Unstaged => self.git.diff_index_to_workdir(None, Some(&mut options))?,
            Scope::Commit(id) => {
                let commit = self.commit_named(id)?;
                let before = commit
                    .parent(0)
                    .ok()
                    .map(|before| before.tree())
                    .transpose()?;
                self.git.diff_tree_to_tree(
                    before.as_ref(),
                    Some(&commit.tree()?),
                    Some(&mut options),
                )?
            }
        };
        if matches!(scope, Scope::Staged | Scope::Commit(_)) && diff.deltas().len() <= FILES_LIMIT {
            let mut find = DiffFindOptions::new();
            find.renames(true).rename_limit(200);
            diff.find_similar(Some(&mut find))?;
        }
        Ok(diff)
    }

    /// The files of a difference, and how many there are in all.
    ///
    /// # Errors
    ///
    /// `NotFound`, `git.branch.missing`, for a commit that is not there.
    pub fn diff_files(&self, scope: &Scope) -> Result<(Vec<DiffFile>, u32)> {
        look_at_files(|| self.diff_files_now(scope))
    }

    fn diff_files_now(&self, scope: &Scope) -> Result<(Vec<DiffFile>, u32)> {
        let diff = self.diff(scope, 0)?;
        let mut files = Vec::new();
        for (n, delta) in diff.deltas().enumerate().take(FILES_LIMIT) {
            let Some((path, old_path, kind)) = named(&delta) else {
                continue;
            };
            let mut file = DiffFile {
                path,
                old_path,
                kind,
                added: None,
                removed: None,
            };
            if n < COUNTED
                && !self.too_large(&delta)
                && let Ok(Some(patch)) = Patch::from_diff(&diff, n)
                && !patch.delta().flags().is_binary()
                && let Ok((_, added, removed)) = patch.line_stats()
            {
                file.added = Some(count(added));
                file.removed = Some(count(removed));
            }
            files.push(file);
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok((files, count(diff.deltas().len())))
    }

    /// The difference in one file, with `context` unchanged lines around
    /// each change.
    ///
    /// # Errors
    ///
    /// As [`diff_files`](Self::diff_files).
    pub fn diff_file(&self, scope: &Scope, path: &str, context: u32) -> Result<FileDiff> {
        look_at_files(|| self.diff_file_now(scope, path, context))
    }

    fn diff_file_now(&self, scope: &Scope, path: &str, context: u32) -> Result<FileDiff> {
        let diff = self.diff(scope, context)?;
        // A file that became a link can be two entries; the later one
        // holds what is there now.
        let mut found = None;
        for (n, delta) in diff.deltas().enumerate() {
            if named(&delta).is_some_and(|(at, _, _)| at == path) {
                found = Some((n, delta));
            }
        }
        let Some((n, delta)) = found else {
            return Ok(FileDiff::without_lines(path, FileDiffState::Same));
        };
        if self.too_large(&delta) {
            return Ok(FileDiff::without_lines(path, FileDiffState::TooLarge));
        }
        match Patch::from_diff(&diff, n)? {
            Some(patch) if !patch.delta().flags().is_binary() => read_patch(path, &patch),
            _ => Ok(FileDiff::without_lines(path, FileDiffState::NotText)),
        }
    }

    fn too_large(&self, delta: &DiffDelta<'_>) -> bool {
        let Ok(odb) = self.git.odb() else {
            return false;
        };
        let stored = |id: Oid| {
            !id.is_zero()
                && odb
                    .read_header(id)
                    .is_ok_and(|(size, _)| u64::try_from(size).unwrap_or(u64::MAX) > FILE_LIMIT)
        };
        let (old, new) = (delta.old_file(), delta.new_file());
        // What is in the folder has no ID in git's store yet.
        let on_disk = (new.id().is_zero() || !odb.exists(new.id()))
            && delta.status() != Delta::Deleted
            && new.path().is_some_and(|path| {
                self.stamp_at(&path.to_string_lossy())
                    .is_ok_and(|there| there.is_some_and(|(long, _, _, _)| long > FILE_LIMIT))
            });
        stored(old.id()) || stored(new.id()) || on_disk
    }
}

/// Whether a commit changed what is at `path`, compared with every commit
/// it follows.
fn touches(commit: &git2::Commit<'_>, path: &Path) -> Result<bool> {
    let at = |commit: &git2::Commit<'_>| -> Result<Option<Oid>> {
        Ok(commit.tree()?.get_path(path).ok().map(|entry| entry.id()))
    };
    let here = at(commit)?;
    if commit.parent_count() == 0 {
        return Ok(here.is_some());
    }
    for parent in commit.parents() {
        if at(&parent)? == here {
            return Ok(false);
        }
    }
    Ok(true)
}

fn describe(commit: &git2::Commit<'_>, pushed: bool) -> Commit {
    let (author, committer) = (commit.author(), commit.committer());
    let ms = |time: git2::Time| time.seconds().saturating_mul(1000);
    Commit {
        id: commit.id().to_string(),
        summary: summary(commit),
        body: commit
            .body_bytes()
            .map(text)
            .unwrap_or_default()
            .trim_end()
            .to_owned(),
        author_name: text(author.name_bytes()),
        author_email: text(author.email_bytes()),
        authored_ms: ms(author.when()),
        committer_name: text(committer.name_bytes()),
        committed_ms: ms(commit.time()),
        parents: commit.parent_ids().map(|id| id.to_string()).collect(),
        pushed,
    }
}

fn named(delta: &DiffDelta<'_>) -> Option<(String, Option<String>, ChangeKind)> {
    let of = |file: git2::DiffFile<'_>| file.path_bytes().map(text);
    let (old, new) = (of(delta.old_file()), of(delta.new_file()));
    let kind = match delta.status() {
        Delta::Added | Delta::Untracked | Delta::Copied => ChangeKind::Added,
        Delta::Deleted => ChangeKind::Deleted,
        Delta::Modified | Delta::Unreadable => ChangeKind::Modified,
        Delta::Renamed => ChangeKind::Renamed,
        Delta::Typechange => ChangeKind::TypeChanged,
        Delta::Conflicted => ChangeKind::Conflicted,
        Delta::Unmodified | Delta::Ignored => return None,
    };
    if kind == ChangeKind::Renamed {
        return Some((new?, old, kind));
    }
    Some((new.or(old)?, None, kind))
}

fn read_patch(path: &str, patch: &Patch<'_>) -> Result<FileDiff> {
    let (_, added, removed) = patch.line_stats()?;
    let mut diff = FileDiff {
        path: path.to_owned(),
        state: FileDiffState::Different,
        added: count(added),
        removed: count(removed),
        truncated: false,
        hunks: Vec::new(),
    };
    let mut left = LINE_LIMIT;
    for n in 0..patch.num_hunks() {
        if left == 0 {
            diff.truncated = true;
            break;
        }
        let (hunk, lines) = patch.hunk(n)?;
        // "@@ -1,4 +1,5 @@ fn main() {"
        let header = text(hunk.header());
        let heading = header
            .splitn(3, "@@")
            .nth(2)
            .map(str::trim)
            .filter(|heading| !heading.is_empty())
            .map(str::to_owned);
        let mut read = Hunk {
            old_start: hunk.old_start(),
            old_lines: hunk.old_lines(),
            new_start: hunk.new_start(),
            new_lines: hunk.new_lines(),
            heading,
            lines: Vec::new(),
        };
        for l in 0..lines {
            if left == 0 {
                diff.truncated = true;
                break;
            }
            let line = patch.line_in_hunk(n, l)?;
            let kind = match line.origin_value() {
                DiffLineType::Context => LineKind::Same,
                DiffLineType::Addition => LineKind::Added,
                DiffLineType::Deletion => LineKind::Removed,
                // "No newline at end of file".
                _ => continue,
            };
            left -= 1;
            read.lines.push(Line {
                kind,
                old: line.old_lineno(),
                new: line.new_lineno(),
                text: text(line.content())
                    .trim_end_matches(['\n', '\r'])
                    .to_owned(),
            });
        }
        diff.hunks.push(read);
    }
    Ok(diff)
}

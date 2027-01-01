//! Filters: patterns in `.gitignore` syntax that say which paths a sync
//! leaves alone (SPEC §6.14).
//!
//! Written from the published description of the format (the `gitignore`
//! manual page); nothing is derived from another implementation.
//!
//! The rules, as that page gives them:
//!
//! * A blank line matches nothing. A line starting with `#` is a comment.
//! * Trailing spaces are ignored unless escaped with a backslash.
//! * A leading `!` negates the pattern: a path it matches is included
//!   again. A file cannot be included again when a folder above it is
//!   excluded.
//! * A `/` at the start or in the middle anchors the pattern to the root.
//!   Otherwise it matches a name at any depth.
//! * A `/` at the end makes the pattern match folders only.
//! * `*` matches anything except `/`, `?` any one character except `/`,
//!   `[a-z]` one character of a set.
//! * `**/` at the start matches in every folder, `/**` at the end matches
//!   everything inside, and `/**/` matches zero or more folders.
//! * The last pattern that matches decides.
//!
//! Three kinds of name are Ferry's own and are **always** out of a sync,
//! whatever the patterns say: the trash folder, temporary files and the
//! backups of a replace (SPEC §6.6, §6.8, §17.5). A `!` pattern cannot bring
//! them back, because a sync that copied its own trash would grow without
//! end.
//!
//! # `.syncignore` files in folders
//!
//! A [`Filter`] has a base, which is the built-in list and the sync's own
//! text, and any number of files laid over it, each for one folder of one
//! side ([`Filter::nest`]). The nearest file on a side that mentions a path
//! speaks for that side; what either side leaves out is left out; the base
//! decides only what no file mentions. A folder whose file leaves out
//! everything in it is out itself ([`skips_everything`]), and a folder
//! whose file cannot be read is *held*: not synced, and not forgotten
//! ([`Standing::Held`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use ferry_db::Side;

/// The folder each side's trash lives in (SPEC §6.8).
pub const TRASH_DIR: &str = ferry_store::own::TRASH_DIR;
/// The text every temporary file's name contains (SPEC §6.6).
pub const TEMP_INFIX: &str = ferry_store::own::TEMP_INFIX;
/// The text the name of a backup contains: the file that was there,
/// moved aside by a file operation while its replacement is moved into
/// place (`ferry_store::own`).
pub const BACKUP_INFIX: &str = ferry_store::own::BACKUP_INFIX;
/// The file that adds patterns to a sync for the folder it is in
/// (SPEC §6.14).
pub const IGNORE_FILE: &str = ferry_store::own::IGNORE_FILE;

/// The largest `.syncignore` that is read (SPEC §6.14).
pub const IGNORE_FILE_LIMIT: u64 = 1024 * 1024;

/// The comment in the file Ferry writes to skip a folder (SPEC §6.15). It
/// names no app (SPEC §17.5). An old one is recognised by this text, so a
/// change of wording keeps the old wording recognised too.
pub const SKIP_COMMENT: &str = "# This folder is not synced. Delete this file to sync it again.";

/// Whether a name is that of a `.syncignore` file. Where a pair ignores
/// letter case, so does this: a store that would open the file under
/// another spelling must not have it overlooked.
#[must_use]
pub fn is_ignore_name(name: &str, case_sensitive: bool) -> bool {
    name == IGNORE_FILE || (!case_sensitive && name.eq_ignore_ascii_case(IGNORE_FILE))
}

/// The text of a `.syncignore` file, or `None` when it cannot be one: a
/// zero byte, or not UTF-8. A byte order mark at the start is no part of
/// the first pattern.
#[must_use]
pub fn ignore_text(bytes: &[u8]) -> Option<String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

/// Whether a file with this text leaves out everything in its folder, and
/// so skips the folder itself (SPEC §6.14): a pattern that matches every
/// name, and no `!` pattern after it.
#[must_use]
pub fn skips_everything(text: &str) -> bool {
    rules_skip_everything(&Filter::parse(text).rules)
}

/// The text to write so that a folder is skipped, given what its
/// `.syncignore` holds now, if it has one. The user's lines stay, first.
#[must_use]
pub fn skip_text(existing: Option<&str>) -> String {
    let mut text = existing.unwrap_or_default().to_owned();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(SKIP_COMMENT);
    text.push_str("\n*\n");
    text
}

/// What is left of a `.syncignore` once it no longer skips its whole
/// folder: the lines that match every name go, and Ferry's comment with
/// them. `None` when no pattern is left, and the file should go too.
#[must_use]
pub fn unskip_text(existing: &str) -> Option<String> {
    let mut kept = String::new();
    let mut patterns = false;
    for line in existing.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare.trim_end() == SKIP_COMMENT {
            continue;
        }
        let rule = compile(bare, false);
        if rule.as_ref().is_some_and(Rule::matches_every_name) {
            continue;
        }
        patterns |= rule.is_some();
        kept.push_str(line);
    }
    patterns.then_some(kept)
}

/// Ferry's built-in patterns (SPEC §6.14), without `.git/`, which a sync
/// may opt in to.
pub const BUILT_IN: &str = "\
.DS_Store
._*
Thumbs.db
desktop.ini
~$*
.~lock.*
";

/// What the name of the scratch folder of a store probe begins with
/// (`ferry_store::probe`). A probe cut short leaves one behind.
pub const PROBE_PREFIX: &str = ferry_store::own::PROBE_PREFIX;
/// What the name of the scratch folder of the store conformance suite
/// begins with. It is a developer's tool, but it runs against real
/// accounts, and what it leaves must never be carried to another side.
pub const CONFORMANCE_PREFIX: &str = "ferry-conformance-";

/// Whether one name is Ferry's own: the trash folder, a temporary file, the backup a replace was making, or the scratch
/// folder of a probe or of the conformance suite. Such a name is never
/// copied, never deleted and never counted, on either side.
///
/// A backup (`.<name>.~old-<id>`) is here because a replace that was
/// cut off between its two renames leaves one, and it must not be carried
/// to the other side as a new file of the user's. It is **not** a
/// temporary file ([`is_temp_name`]): it may be the only copy of what was
/// replaced, so no run cleans it away. The file operations that made it
/// put it back.
///
/// Either infix anywhere in a name is enough here, hidden or not: wider
/// than the names Ferry writes, because leaving a file out is the safe
/// mistake and carrying half a file is not.
#[must_use]
pub fn is_internal_name(name: &str) -> bool {
    name == TRASH_DIR
        || name.contains(TEMP_INFIX)
        || name.contains(BACKUP_INFIX)
        || name.starts_with(PROBE_PREFIX)
        || name.starts_with(CONFORMANCE_PREFIX)
}

/// Whether any segment of a path is Ferry's own ([`is_internal_name`]).
#[must_use]
pub fn is_internal_path(path: &str) -> bool {
    path.split('/').any(is_internal_name)
}

/// Whether a name is a temporary file's (SPEC §6.6): what a run may
/// remove once it is old. Never a backup's.
#[must_use]
pub fn is_temp_name(name: &str) -> bool {
    ferry_store::own::is_temp_name(name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Lit(char),
    AnyOne,
    Star,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Seg {
    /// `**`: zero or more whole segments.
    Any,
    /// One segment, matched as a glob.
    Glob(Vec<Tok>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    negated: bool,
    dir_only: bool,
    segs: Vec<Seg>,
    /// Where it was written, for [`Filter::explain`].
    from: Origin,
    /// The number of its line there, from 1.
    line: usize,
    /// The line.
    text: Box<str>,
}

/// Which list a pattern is in that is in no `.syncignore`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    BuiltIn,
    Git,
    Sync,
}

/// The patterns of a text, one on a line.
fn compile_all(text: &str, fold_case: bool, from: Origin) -> Vec<Rule> {
    text.lines()
        .enumerate()
        .filter_map(|(at, line)| {
            Some(Rule {
                from,
                line: at + 1,
                text: line.trim_end().into(),
                ..compile(line, fold_case)?
            })
        })
        .collect()
}

/// What leaves a path out, or why it is not left out
/// ([`Filter::explain`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explained {
    /// The path the reason is about: the one asked for, or a folder above
    /// it.
    pub at: String,
    /// The reason.
    pub because: Because,
}

/// Why a path is left out of a sync (SPEC §6.14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Because {
    /// It is Ferry's own ([`is_internal_name`]).
    Own,
    /// A pattern that Ferry always has ([`BUILT_IN`]).
    BuiltIn {
        /// The pattern.
        pattern: String,
    },
    /// It is a `.git` folder, and the sync does not include those.
    Git,
    /// A pattern in the sync's own text.
    Setting {
        /// The line in that text, from 1.
        line: usize,
        /// The pattern.
        pattern: String,
    },
    /// A pattern in a `.syncignore`.
    File {
        /// The side it is on.
        side: Side,
        /// The folder it is in, by its key. `""` is the top.
        dir: String,
        /// The line in it, from 1.
        line: usize,
        /// The pattern.
        pattern: String,
    },
    /// Somebody left this folder out by itself.
    Told,
    /// The folder's `.syncignore` cannot be read.
    Held,
}

impl Explained {
    /// Whether it is a line of a `.syncignore` on this side.
    #[must_use]
    pub fn is_in_a_file_of(&self, asked: Side) -> bool {
        matches!(&self.because, Because::File { side, .. } if *side == asked)
    }

    /// Whether both are the same line of the same `.syncignore`, whichever
    /// side each is on.
    #[must_use]
    pub fn says_the_same(&self, other: &Self) -> bool {
        let line = |because: &Because| match because {
            Because::File {
                dir, line, pattern, ..
            } => Some((dir.clone(), *line, pattern.clone())),
            _ => None,
        };
        self.at == other.at && line(&self.because) == line(&other.because)
    }
}

impl Rule {
    /// Whether the rule leaves out whatever its folder holds.
    fn matches_every_name(&self) -> bool {
        let every = |seg: &Seg| match seg {
            Seg::Any => true,
            Seg::Glob(toks) => toks.as_slice() == [Tok::Star],
        };
        let globs = self
            .segs
            .iter()
            .filter(|seg| matches!(seg, Seg::Glob(_)))
            .count();
        // `*/*` reaches only what is two levels down.
        !self.negated && !self.dir_only && globs <= 1 && self.segs.iter().all(every)
    }
}

fn rules_skip_everything(rules: &[Rule]) -> bool {
    rules
        .iter()
        .rev()
        .take_while(|rule| !rule.negated)
        .any(Rule::matches_every_name)
}

/// What the patterns say about exactly this path, ignoring the folders
/// above it: `Some(true)` excluded, `Some(false)` included again by a `!`
/// pattern, `None` not mentioned.
fn verdict_of(rules: &[Rule], segments: &[&str], is_dir: bool) -> Option<bool> {
    rule_for(rules, segments, is_dir).map(|rule| !rule.negated)
}

/// The pattern that decides about exactly this path: the last one that
/// matches it.
fn rule_for<'r>(rules: &'r [Rule], segments: &[&str], is_dir: bool) -> Option<&'r Rule> {
    rules
        .iter()
        .rev()
        .find(|rule| (is_dir || !rule.dir_only) && match_segs(&rule.segs, segments))
}

/// The patterns of one `.syncignore`: about its own folder, on one side.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Nested {
    side: Side,
    /// The folder's key; the root is `""`.
    dir: String,
    /// How many folders deep that is.
    depth: usize,
    rules: Vec<Rule>,
}

/// How a path stands in a sync (SPEC §6.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Synced.
    In,
    /// Left out: dropped from the snapshot, and left alone.
    Out,
    /// Left alone for this run only, because a `.syncignore` above it
    /// cannot be read. The snapshot keeps what it knows.
    Held,
}

/// A compiled list of patterns.
///
/// Cheap to clone. Matching is by [`Filter::excludes`]; a [`FilterMemo`]
/// remembers folder decisions across a whole listing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    rules: Vec<Rule>,
    fold_case: bool,
    /// The `.syncignore` files, in the order they were added.
    nested: Vec<Nested>,
    /// Folders that are out as a whole, by key.
    skipped: BTreeSet<String>,
    /// Folders whose `.syncignore` cannot be read, by key.
    held: BTreeSet<String>,
}

impl Filter {
    /// A filter with no patterns: it excludes only Ferry's own names.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Compiles pattern text, one pattern per line. Later lines win.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut filter = Self::default();
        filter.add(text);
        filter
    }

    /// The filter a sync uses (SPEC §6.14): the built-in list, then the
    /// sync's own text, then the `.syncignore` at the hub's top, in that
    /// order. `.git/` is excluded unless `include_git`. The files in other
    /// folders, and on the target, are added with [`Filter::nest`].
    ///
    /// With `fold_case` the patterns match without regard to letter case,
    /// which is how a pair with a side that ignores case keys its paths
    /// (SPEC §6.5).
    #[must_use]
    pub fn for_sync(
        sync_text: &str,
        syncignore: Option<&str>,
        include_git: bool,
        fold_case: bool,
    ) -> Self {
        let mut filter = Self {
            fold_case,
            ..Self::default()
        };
        filter.rules = compile_all(BUILT_IN, fold_case, Origin::BuiltIn);
        if !include_git {
            filter
                .rules
                .extend(compile_all(".git/\n", fold_case, Origin::Git));
        }
        filter.add(sync_text);
        if let Some(text) = syncignore {
            filter.nest(Side::Hub, "", text);
        }
        filter
    }

    /// Lays a `.syncignore` over the filter: `text`, found on `side` in the
    /// folder whose key is `dir` (`""` is the top). When the file leaves
    /// out everything in its folder, the folder is skipped as a whole.
    pub fn nest(&mut self, side: Side, dir: &str, text: &str) {
        let rules = compile_all(text, self.fold_case, Origin::Sync);
        if rules.is_empty() {
            return;
        }
        let dir = self.folded(dir);
        if rules_skip_everything(&rules) {
            self.skipped.insert(dir.clone());
        }
        self.nested.push(Nested {
            side,
            depth: if dir.is_empty() {
                0
            } else {
                dir.split('/').count()
            },
            dir,
            rules,
        });
    }

    /// Leaves a folder out as a whole, whatever the patterns say.
    pub fn skip(&mut self, dir: &str) {
        let dir = self.folded(dir);
        self.skipped.insert(dir);
    }

    /// Holds a folder: its `.syncignore` cannot be read.
    pub fn hold(&mut self, dir: &str) {
        let dir = self.folded(dir);
        self.held.insert(dir);
    }

    fn folded(&self, path: &str) -> String {
        if self.fold_case {
            path.to_lowercase()
        } else {
            path.to_owned()
        }
    }

    /// Appends patterns. They outrank the ones already there.
    pub fn add(&mut self, text: &str) {
        self.rules
            .extend(compile_all(text, self.fold_case, Origin::Sync));
    }

    /// How many patterns were understood.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len() + self.nested.iter().map(|n| n.rules.len()).sum::<usize>()
    }

    /// Whether there are no patterns.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
            && self.nested.is_empty()
            && self.skipped.is_empty()
            && self.held.is_empty()
    }

    /// Whether the path is left out of the sync: one of Ferry's own names,
    /// or excluded by the patterns, or inside a folder that is. A held
    /// path is left out too, for as long as it is held.
    ///
    /// `path` is relative, `/`-separated, without a leading slash.
    #[must_use]
    pub fn excludes(&self, path: &str, is_dir: bool) -> bool {
        FilterMemo::new(self).excludes(path, is_dir)
    }

    /// What leaves a path out of the sync, by the rules of
    /// [`Filter::excludes`]. `None` when nothing does.
    #[must_use]
    pub fn explain(&self, path: &str, is_dir: bool) -> Option<Explained> {
        let path = self.folded(path);
        let mut memo = FilterMemo::new(self);
        if self.held.contains("") {
            return Some(Explained {
                at: String::new(),
                because: Because::Held,
            });
        }
        // The outermost folder that is out takes all in it along.
        let ends = path
            .match_indices('/')
            .map(|(at, _)| at)
            .chain([path.len()]);
        for end in ends {
            let at = &path[..end];
            let is_dir = is_dir || end < path.len();
            if memo.look(at, is_dir) != Standing::In {
                return Some(Explained {
                    at: at.to_owned(),
                    because: memo.because(at, is_dir),
                });
            }
        }
        None
    }
}

/// How a folder stands, and the `.syncignore` files that speak about what
/// is in it, outermost first, as positions in [`Filter::nested`].
type Folder = (Standing, Arc<[usize]>);

/// Remembers which folders a [`Filter`] excludes, so that deciding every
/// path of a large listing costs one folder lookup each.
#[derive(Debug)]
pub struct FilterMemo<'a> {
    filter: &'a Filter,
    /// The files in each folder that has any.
    files: HashMap<&'a str, Vec<usize>>,
    dirs: HashMap<String, Folder>,
}

impl<'a> FilterMemo<'a> {
    /// A memo over `filter`.
    #[must_use]
    pub fn new(filter: &'a Filter) -> Self {
        let mut files: HashMap<&'a str, Vec<usize>> = HashMap::new();
        for (at, nested) in filter.nested.iter().enumerate() {
            files.entry(nested.dir.as_str()).or_default().push(at);
        }
        Self {
            filter,
            files,
            dirs: HashMap::new(),
        }
    }

    /// As [`Filter::excludes`].
    pub fn excludes(&mut self, path: &str, is_dir: bool) -> bool {
        self.standing(path, is_dir) != Standing::In
    }

    /// Whether the folder with this key is skipped or held as a whole, by
    /// its own `.syncignore` and not by a pattern above it.
    #[must_use]
    pub fn skips(&self, dir: &str) -> bool {
        let dir = self.filter.folded(dir);
        self.filter.skipped.contains(&dir) || self.filter.held.contains(&dir)
    }

    /// Whether a folder above this one is skipped or held.
    #[must_use]
    pub(crate) fn skipped_above(&self, dir: &str) -> bool {
        let dir = self.filter.folded(dir);
        let mut at = dir.as_str();
        while !at.is_empty() {
            at = at.rfind('/').map_or("", |slash| &at[..slash]);
            if self.filter.skipped.contains(at) || self.filter.held.contains(at) {
                return true;
            }
        }
        false
    }

    /// How a path stands.
    pub fn standing(&mut self, path: &str, is_dir: bool) -> Standing {
        if path.is_empty() {
            return Standing::In;
        }
        if self.filter.fold_case {
            let path = path.to_lowercase();
            self.look(&path, is_dir)
        } else {
            self.look(path, is_dir)
        }
    }

    /// Whether it is a `.syncignore` that leaves this very path out, and
    /// not the sync's own text or the built-in list.
    pub(crate) fn left_out_by_file(&mut self, path: &str, is_dir: bool) -> bool {
        if self.filter.nested.is_empty() {
            return false;
        }
        let folded;
        let path = if self.filter.fold_case {
            folded = path.to_lowercase();
            folded.as_str()
        } else {
            path
        };
        let parent = path.rfind('/').map_or("", |at| &path[..at]);
        let (standing, files) = self.dir(parent);
        let segments: Vec<&str> = path.split('/').collect();
        standing == Standing::In && self.said(&files, &segments, is_dir) == Some(true)
    }

    fn look(&mut self, path: &str, is_dir: bool) -> Standing {
        let (parent, name) = match path.rfind('/') {
            Some(at) => (&path[..at], &path[at + 1..]),
            None => ("", path),
        };
        if is_internal_name(name) {
            return Standing::Out;
        }
        let (standing, files) = self.dir(parent);
        if standing != Standing::In {
            return standing;
        }
        if self.filter.is_empty() {
            return Standing::In;
        }
        if self.filter.skipped.contains(path) {
            return Standing::Out;
        }
        let segments: Vec<&str> = path.split('/').collect();
        let said = self
            .said(&files, &segments, is_dir)
            .or_else(|| verdict_of(&self.filter.rules, &segments, is_dir));
        if said == Some(true) {
            Standing::Out
        } else if self.filter.held.contains(path) {
            Standing::Held
        } else {
            Standing::In
        }
    }

    /// Why a path is out whose parent folder is in: the questions of
    /// [`FilterMemo::look`], in the same order.
    fn because(&mut self, path: &str, is_dir: bool) -> Because {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        if is_internal_name(name) {
            return Because::Own;
        }
        let in_file = |nested: &Nested, rule: &Rule| Because::File {
            side: nested.side,
            dir: nested.dir.clone(),
            line: rule.line,
            pattern: rule.text.to_string(),
        };
        if self.filter.skipped.contains(path) {
            return self
                .filter
                .nested
                .iter()
                .filter(|nested| nested.dir == path)
                .find_map(|nested| {
                    let mut last = nested.rules.iter().rev().take_while(|rule| !rule.negated);
                    Some(in_file(
                        nested,
                        last.find(|rule| rule.matches_every_name())?,
                    ))
                })
                .unwrap_or(Because::Told);
        }
        let segments: Vec<&str> = path.split('/').collect();
        let (_, files) = self.dir(parent);
        if self.said(&files, &segments, is_dir) == Some(true) {
            // The nearest file that mentions it, on either side.
            let found = files.iter().rev().find_map(|at| {
                let nested = &self.filter.nested[*at];
                rule_for(&nested.rules, &segments[nested.depth..], is_dir)
                    .filter(|rule| !rule.negated)
                    .map(|rule| in_file(nested, rule))
            });
            return found.unwrap_or(Because::Told);
        }
        match rule_for(&self.filter.rules, &segments, is_dir).filter(|rule| !rule.negated) {
            Some(rule) => match rule.from {
                Origin::BuiltIn => Because::BuiltIn {
                    pattern: rule.text.to_string(),
                },
                Origin::Git => Because::Git,
                Origin::Sync => Because::Setting {
                    line: rule.line,
                    pattern: rule.text.to_string(),
                },
            },
            None => Because::Held,
        }
    }

    /// What the `.syncignore` files say: excluded when either side's say
    /// so, included again when one says that and none says otherwise.
    fn said(&self, files: &[usize], segments: &[&str], is_dir: bool) -> Option<bool> {
        let mut said = None;
        for side in [Side::Hub, Side::Target] {
            // The nearest folder whose file mentions the path. Two files
            // for one folder of a side are two folders whose names the
            // pair cannot tell apart; either may leave the path out.
            let mut nearest: Option<(usize, bool)> = None;
            for nested in files.iter().rev().map(|at| &self.filter.nested[*at]) {
                if nested.side != side {
                    continue;
                }
                if nearest.is_some_and(|(depth, out)| nested.depth < depth || out) {
                    break;
                }
                if let Some(out) = verdict_of(&nested.rules, &segments[nested.depth..], is_dir) {
                    nearest = Some((nested.depth, out));
                }
            }
            match nearest {
                Some((_, true)) => return Some(true),
                Some((_, false)) => said = Some(false),
                None => {}
            }
        }
        said
    }

    fn dir(&mut self, dir: &str) -> Folder {
        if let Some(known) = self.dirs.get(dir) {
            return known.clone();
        }
        let (standing, above): Folder = if dir.is_empty() {
            let standing = if self.filter.held.contains("") {
                Standing::Held
            } else {
                Standing::In
            };
            (standing, Arc::from([]))
        } else {
            let standing = self.look(dir, true);
            let parent = dir.rfind('/').map_or("", |at| &dir[..at]);
            (standing, self.dir(parent).1)
        };
        let files = match self.files.get(dir) {
            Some(own) => above.iter().chain(own).copied().collect(),
            None => above,
        };
        self.dirs.insert(dir.to_owned(), (standing, files.clone()));
        (standing, files)
    }
}

fn compile(line: &str, fold_case: bool) -> Option<Rule> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.starts_with('#') {
        return None;
    }
    // Trailing spaces go, unless the last one is escaped.
    let mut end = line.len();
    while end > 0 && line.as_bytes()[end - 1] == b' ' {
        if end >= 2 && line.as_bytes()[end - 2] == b'\\' {
            break;
        }
        end -= 1;
    }
    let mut text = &line[..end];
    if text.is_empty() {
        return None;
    }
    let mut negated = false;
    if let Some(rest) = text.strip_prefix('!') {
        negated = true;
        text = rest;
    }
    let mut dir_only = false;
    if let Some(rest) = text.strip_suffix('/') {
        dir_only = true;
        text = rest;
    }
    if text.is_empty() {
        return None;
    }
    // A slash at the start or in the middle anchors the pattern.
    let anchored = text.contains('/');
    let text = text.strip_prefix('/').unwrap_or(text);
    if text.is_empty() {
        return None;
    }
    let folded;
    let text = if fold_case {
        folded = text.to_lowercase();
        folded.as_str()
    } else {
        text
    };
    let mut segs = Vec::new();
    if !anchored {
        segs.push(Seg::Any);
    }
    for part in text.split('/') {
        if part == "**" {
            if segs.last() != Some(&Seg::Any) {
                segs.push(Seg::Any);
            }
        } else if part.is_empty() {
            // `a//b`: an empty segment matches nothing.
            return None;
        } else {
            segs.push(Seg::Glob(tokens(part)));
        }
    }
    Some(Rule {
        negated,
        dir_only,
        segs,
        from: Origin::Sync,
        line: 0,
        text: Box::default(),
    })
}

fn tokens(part: &str) -> Vec<Tok> {
    let chars: Vec<char> = part.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' if i + 1 < chars.len() => {
                out.push(Tok::Lit(chars[i + 1]));
                i += 2;
            }
            '*' => {
                if out.last() != Some(&Tok::Star) {
                    out.push(Tok::Star);
                }
                i += 1;
            }
            '?' => {
                out.push(Tok::AnyOne);
                i += 1;
            }
            '[' => match class(&chars, i) {
                Some((tok, next)) => {
                    out.push(tok);
                    i = next;
                }
                None => {
                    out.push(Tok::Lit('['));
                    i += 1;
                }
            },
            c => {
                out.push(Tok::Lit(c));
                i += 1;
            }
        }
    }
    out
}

/// Parses `[...]` starting at `open`. Returns the token and the index after
/// the closing bracket, or `None` when the bracket never closes.
fn class(chars: &[char], open: usize) -> Option<(Tok, usize)> {
    let mut i = open + 1;
    let mut negated = false;
    if matches!(chars.get(i), Some('!' | '^')) {
        negated = true;
        i += 1;
    }
    let mut ranges = Vec::new();
    let first = i;
    loop {
        let c = *chars.get(i)?;
        if c == ']' && i > first {
            return Some((Tok::Class { negated, ranges }, i + 1));
        }
        let lo = if c == '\\' {
            i += 1;
            *chars.get(i)?
        } else {
            c
        };
        if chars.get(i + 1) == Some(&'-') && chars.get(i + 2).is_some_and(|c| *c != ']') {
            let hi = *chars.get(i + 2)?;
            ranges.push((lo, hi));
            i += 3;
        } else {
            ranges.push((lo, lo));
            i += 1;
        }
    }
}

fn match_segs(pattern: &[Seg], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((Seg::Any, rest)) => {
            if rest.is_empty() {
                // A trailing `**` matches everything inside, not the
                // folder itself.
                return !path.is_empty();
            }
            (0..=path.len()).any(|skip| match_segs(rest, &path[skip..]))
        }
        Some((Seg::Glob(glob), rest)) => match path.split_first() {
            Some((name, tail)) => match_glob(glob, name) && match_segs(rest, tail),
            None => false,
        },
    }
}

fn match_glob(glob: &[Tok], name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    glob_at(glob, &chars)
}

fn glob_at(glob: &[Tok], name: &[char]) -> bool {
    match glob.split_first() {
        None => name.is_empty(),
        Some((Tok::Star, rest)) => {
            if rest.is_empty() {
                return true;
            }
            (0..=name.len()).any(|skip| glob_at(rest, &name[skip..]))
        }
        Some((tok, rest)) => match name.split_first() {
            None => false,
            Some((c, tail)) => {
                let hit = match tok {
                    Tok::Lit(want) => c == want,
                    Tok::AnyOne => true,
                    Tok::Class { negated, ranges } => {
                        ranges.iter().any(|(lo, hi)| lo <= c && c <= hi) != *negated
                    }
                    Tok::Star => false,
                };
                hit && glob_at(rest, tail)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(patterns: &str, path: &str, is_dir: bool) -> bool {
        let filter = Filter::parse(patterns);
        let direct = filter.excludes(path, is_dir);
        let memo = FilterMemo::new(&filter).excludes(path, is_dir);
        assert_eq!(
            direct, memo,
            "memo disagrees for {path:?} under {patterns:?}"
        );
        direct
    }

    // SPEC §6.14: the gitignore rules, one test per rule.

    #[test]
    fn spec_6_14_blank_lines_and_comments_match_nothing() {
        assert!(!ex("\n\n# a comment\n", "a comment", false));
        assert!(!ex("#x", "#x", false));
        assert!(ex("\\#x", "#x", false));
    }

    #[test]
    fn spec_6_14_a_plain_name_matches_at_any_depth() {
        assert!(ex("build", "build", true));
        assert!(ex("build", "a/b/build", false));
        assert!(ex("build", "build/out.o", false));
        assert!(!ex("build", "rebuild", false));
    }

    #[test]
    fn spec_6_14_a_trailing_slash_matches_folders_only() {
        assert!(ex("cache/", "cache", true));
        assert!(!ex("cache/", "cache", false));
        assert!(ex("cache/", "a/cache/x", false));
    }

    #[test]
    fn spec_6_14_a_slash_anchors_to_the_root() {
        assert!(ex("/todo.txt", "todo.txt", false));
        assert!(!ex("/todo.txt", "a/todo.txt", false));
        assert!(ex("docs/*.pdf", "docs/a.pdf", false));
        assert!(!ex("docs/*.pdf", "x/docs/a.pdf", false));
        assert!(!ex("docs/*.pdf", "docs/sub/a.pdf", false));
    }

    #[test]
    fn spec_6_14_stars_question_marks_and_sets() {
        assert!(ex("*.tmp", "a.tmp", false));
        assert!(ex("*.tmp", "x/y/.tmp", false));
        assert!(!ex("*.tmp", "a.tmpx", false));
        assert!(ex("a?c", "abc", false));
        assert!(!ex("a?c", "ac", false));
        assert!(ex("[a-c]1", "b1", false));
        assert!(!ex("[a-c]1", "d1", false));
        assert!(ex("[!a-c]1", "d1", false));
        assert!(ex("x[]]y", "x]y", false));
        assert!(ex("x[y", "x[y", false));
        assert!(ex("a*b*c", "aXXbYYc", false));
        assert!(!ex("a*b*c", "aXXbYY", false));
    }

    #[test]
    fn spec_6_14_double_stars() {
        assert!(ex("**/foo", "foo", false));
        assert!(ex("**/foo", "a/b/foo", false));
        assert!(ex("abc/**", "abc/x", false));
        assert!(ex("abc/**", "abc/x/y", false));
        assert!(!ex("abc/**", "abc", true));
        assert!(ex("a/**/b", "a/b", false));
        assert!(ex("a/**/b", "a/x/y/b", false));
        assert!(!ex("a/**/b", "x/a/b", false));
    }

    #[test]
    fn spec_6_14_the_last_matching_pattern_decides() {
        assert!(!ex("*.log\n!keep.log", "keep.log", false));
        assert!(ex("*.log\n!keep.log", "other.log", false));
        assert!(ex("!keep.log\n*.log", "keep.log", false));
    }

    #[test]
    fn spec_6_14_a_file_cannot_return_when_its_folder_is_excluded() {
        assert!(ex("logs/\n!logs/keep.log", "logs/keep.log", false));
        assert!(!ex("logs/*\n!logs/keep.log", "logs/keep.log", false));
    }

    #[test]
    fn spec_6_14_trailing_spaces_are_ignored_unless_escaped() {
        assert!(ex("name   ", "name", false));
        assert!(ex("name\\ ", "name ", false));
        assert!(!ex("name\\ ", "name", false));
    }

    #[test]
    fn spec_6_14_the_built_in_list() {
        let filter = Filter::for_sync("", None, false, false);
        for (path, is_dir) in [
            (".DS_Store", false),
            ("a/.DS_Store", false),
            ("._photo.jpg", false),
            ("Thumbs.db", false),
            ("x/desktop.ini", false),
            ("~$report.docx", false),
            (".~lock.sheet.ods#", false),
            (".sync-trash", true),
            (".sync-trash/2026-12-22/a.txt", false),
            ("a/.b.txt.~tmp-1f", false),
            (".git", true),
            ("repo/.git/HEAD", false),
        ] {
            assert!(filter.excludes(path, is_dir), "{path} should be excluded");
        }
        for (path, is_dir) in [
            (".hidden", false),
            (".config/settings", false),
            ("notes.md", false),
            (".gitignore", false),
            (".git", false),
        ] {
            assert!(!filter.excludes(path, is_dir), "{path} should sync");
        }
    }

    #[test]
    fn spec_6_14_hidden_files_are_included_by_default() {
        let filter = Filter::for_sync("", None, false, false);
        assert!(!filter.excludes(".env", false));
        assert!(!filter.excludes(".local/share/x", false));
    }

    #[test]
    fn spec_6_14_git_can_be_opted_in() {
        let filter = Filter::for_sync("", None, true, false);
        assert!(!filter.excludes("repo/.git/HEAD", false));
    }

    #[test]
    fn spec_6_14_order_is_built_in_then_sync_then_syncignore() {
        let filter = Filter::for_sync("!.DS_Store\n*.bak", Some("!keep.bak"), false, false);
        assert!(!filter.excludes(".DS_Store", false));
        assert!(filter.excludes("x.bak", false));
        assert!(!filter.excludes("keep.bak", false));
    }

    /// A filter with these `.syncignore` files and the usual base.
    fn nested(files: &[(Side, &str, &str)]) -> Filter {
        let mut filter = Filter::for_sync("*.bak", None, false, false);
        for (side, dir, text) in files {
            filter.nest(*side, dir, text);
        }
        filter
    }

    #[test]
    fn spec_6_14_a_nested_file_is_about_its_own_folder() {
        let filter = nested(&[(Side::Hub, "a/b", "/x.txt\n*.log\nsub/y\n")]);
        for path in ["a/b/x.txt", "a/b/c/d.log", "a/b/sub/y"] {
            assert!(filter.excludes(path, false), "{path}");
        }
        for path in ["x.txt", "a/x.txt", "a/b/c/x.txt", "a/d.log", "a/b/c/sub/y"] {
            assert!(!filter.excludes(path, false), "{path}");
        }
        assert!(!filter.excludes("a/b", true));
        assert!(!filter.excludes("a/bc/d.log", false));
    }

    #[test]
    fn spec_6_14_the_nearest_file_of_a_side_outranks_the_ones_above_and_the_sync() {
        let filter = nested(&[
            (Side::Hub, "", "*.log\n"),
            (Side::Hub, "a", "!*.log\n!*.bak\n"),
            (Side::Hub, "a/b", "*.log\n"),
        ]);
        assert!(filter.excludes("x.log", false));
        assert!(!filter.excludes("a/x.log", false));
        assert!(!filter.excludes("a/x.bak", false));
        assert!(filter.excludes("a/b/x.log", false));
        assert!(!filter.excludes("a/b/x.bak", false));
        assert!(filter.excludes("x.bak", false));
    }

    #[test]
    fn spec_6_14_what_either_side_leaves_out_is_left_out() {
        let filter = nested(&[
            (Side::Hub, "a", "!*.log\n!*.bak\n"),
            (Side::Target, "", "*.log\n"),
        ]);
        assert!(
            filter.excludes("a/x.log", false),
            "the target's file says so"
        );
        assert!(!filter.excludes("a/x.bak", false), "no file does");
    }

    #[test]
    fn spec_6_14_a_file_that_leaves_out_everything_skips_its_folder() {
        for text in [
            "*",
            "# why\n*\n",
            "**\n",
            "/*\n",
            "/**",
            "!a\n*\n",
            "*\nb\n",
        ] {
            assert!(skips_everything(text), "{text:?}");
            let filter = nested(&[(Side::Target, "a/b", text)]);
            assert!(filter.excludes("a/b", true), "{text:?}");
            assert!(filter.excludes("a/b", false), "a file of that name too");
            assert!(filter.excludes("a/b/c/d", false), "{text:?}");
            assert!(filter.excludes("a/b/.syncignore", false), "itself");
            assert!(!filter.excludes("a", true));
            assert!(!filter.excludes("a/c", false));
        }
        for text in [
            "",
            "#*\n",
            "*/\n",
            "*/*\n",
            "*\n!keep\n",
            "*.*\n",
            "?*\n",
            "\\*\n",
        ] {
            assert!(!skips_everything(text), "{text:?}");
            assert!(
                !nested(&[(Side::Hub, "a", text)]).excludes("a", true),
                "{text:?}"
            );
        }
    }

    #[test]
    fn spec_6_14_nothing_inside_brings_a_skipped_folder_back() {
        let filter = nested(&[(Side::Hub, "a", "*"), (Side::Target, "a/b", "!*\n")]);
        assert!(filter.excludes("a/b/c", false));
        // Nor a pattern above it.
        let filter = nested(&[(Side::Hub, "", "!a\n!a/**\n"), (Side::Hub, "a", "*")]);
        assert!(filter.excludes("a", true));
        assert!(filter.excludes("a/c", false));
    }

    #[test]
    fn spec_6_14_a_folder_whose_file_cannot_be_read_is_held() {
        let mut filter = nested(&[(Side::Hub, "", "gone/\n")]);
        filter.hold("a/b");
        filter.hold("gone/x");
        let mut memo = FilterMemo::new(&filter);
        assert_eq!(memo.standing("a", true), Standing::In);
        assert_eq!(memo.standing("a/b", true), Standing::Held);
        assert_eq!(memo.standing("a/b/c/d", false), Standing::Held);
        assert_eq!(memo.standing("gone/x/y", false), Standing::Out);
        filter.hold("");
        assert_eq!(
            FilterMemo::new(&filter).standing("z", false),
            Standing::Held
        );
    }

    /// Whatever is out has a reason, and whatever is in has none.
    #[test]
    fn what_leaves_a_path_out_is_named_by_line_and_file() {
        let mut filter = Filter::for_sync("# mine\n*.tmp\nDrafts/\n!keep.tmp\n", None, false, true);
        filter.nest(Side::Target, "Work", "\n/out.txt\n");
        filter.nest(Side::Hub, "Cache", "*\n");
        filter.skip("Alone");
        filter.hold("Shut");
        let why = |path: &str, is_dir| {
            let found = filter.explain(path, is_dir);
            assert_eq!(found.is_some(), filter.excludes(path, is_dir), "{path}");
            found.map(|found| (found.at, found.because))
        };
        let setting = |line, pattern: &str| Because::Setting {
            line,
            pattern: pattern.into(),
        };
        let file = |side, dir: &str, line, pattern: &str| Because::File {
            side,
            dir: dir.into(),
            line,
            pattern: pattern.into(),
        };
        assert_eq!(why("a/b.txt", false), None);
        assert_eq!(why("keep.tmp", false), None);
        assert_eq!(
            why("a/B.TMP", false),
            Some(("a/b.tmp".into(), setting(2, "*.tmp")))
        );
        assert_eq!(
            why("Drafts/one/two.txt", false),
            Some(("drafts".into(), setting(3, "Drafts/")))
        );
        assert_eq!(why("Drafts", false), None, "a file of that name");
        assert_eq!(
            why("Work/out.txt", false),
            Some((
                "work/out.txt".into(),
                file(Side::Target, "work", 2, "/out.txt")
            ))
        );
        assert_eq!(
            why("Cache/deep/x", false),
            Some(("cache".into(), file(Side::Hub, "cache", 1, "*")))
        );
        assert_eq!(why("Alone/x", false), Some(("alone".into(), Because::Told)));
        assert_eq!(why("Shut/x", false), Some(("shut".into(), Because::Held)));
        assert_eq!(
            why("x/.git/HEAD", false),
            Some(("x/.git".into(), Because::Git))
        );
        assert_eq!(
            why(".DS_Store", false).map(|found| found.1),
            Some(Because::BuiltIn {
                pattern: ".DS_Store".into()
            })
        );
        let own = format!("{}/x", ferry_store::own::TRASH_DIR);
        assert_eq!(why(&own, false).map(|found| found.1), Some(Because::Own));
    }

    #[test]
    fn a_nested_file_matches_without_regard_to_case_where_the_pair_does() {
        let mut filter = Filter::for_sync("", None, false, true);
        filter.nest(Side::Hub, "Films", "*");
        assert!(filter.excludes("films/A.mkv", false));
        assert!(is_ignore_name(".SyncIgnore", false));
        assert!(!is_ignore_name(".SyncIgnore", true));
    }

    #[test]
    fn spec_6_15_the_text_that_skips_a_folder_and_what_is_left_after() {
        let own = skip_text(None);
        assert_eq!(own, format!("{SKIP_COMMENT}\n*\n"));
        assert!(skips_everything(&own));
        assert_eq!(unskip_text(&own), None, "the file goes");
        let mine = "# mine\n*.log\n!keep.log";
        let both = skip_text(Some(mine));
        assert!(skips_everything(&both));
        assert_eq!(
            unskip_text(&both).as_deref(),
            Some("# mine\n*.log\n!keep.log\n")
        );
        assert_eq!(unskip_text("# by hand\r\n*\r\n"), None);
        assert_eq!(unskip_text("**\na\n").as_deref(), Some("a\n"));
        assert!(!SKIP_COMMENT.to_lowercase().contains("ferry"));
    }

    #[test]
    fn spec_6_14_what_is_not_text_is_not_a_list_of_patterns() {
        assert_eq!(ignore_text(b"\xEF\xBB\xBF*\n").as_deref(), Some("*\n"));
        assert_eq!(ignore_text(b"").as_deref(), Some(""));
        assert_eq!(ignore_text(b"caf\xE9\n"), None);
        assert_eq!(ignore_text(b"\xFF\xFE*\0"), None);
    }

    #[test]
    fn ferrys_own_names_cannot_be_included_again() {
        let filter = Filter::parse("!.sync-trash/\n!*.~tmp-*\n!**");
        assert!(filter.excludes(".sync-trash/2026-01-01/a", false));
        assert!(filter.excludes("sub/.sync-trash", true));
        assert!(filter.excludes("a/.x.~tmp-9", false));
    }

    #[test]
    fn case_folding_matches_without_regard_to_case() {
        let filter = Filter::for_sync("Private/\n*.TMP", None, false, true);
        assert!(filter.excludes("private/x", false));
        assert!(filter.excludes("a.tmp", false));
        assert!(filter.excludes("thumbs.db", false));
        let exact = Filter::for_sync("Private/", None, false, false);
        assert!(!exact.excludes("private/x", false));
    }

    #[test]
    fn the_root_is_never_excluded() {
        assert!(!ex("*", "", true));
        assert!(ex("*", "anything", false));
    }

    #[test]
    fn internal_names() {
        assert!(is_internal_path(".sync-trash/x"));
        assert!(is_temp_name(".a.txt.~tmp-01"));
        assert!(!is_temp_name("a.txt"));
        // The backup of a replace that was cut off: Ferry's own, so never
        // synced, and not a temporary file, so never cleaned away.
        assert!(is_internal_path("a/.b.txt.~old-job7"));
        assert!(!is_temp_name(".b.txt.~old-job7"));
        assert!(Filter::parse("!*.~old-*\n!**").excludes("a/.b.txt.~old-job7", false));
        assert!(!is_internal_path("sync-trash/x"));
        assert!(is_internal_path(".~probe-01j/a.txt"));
        assert!(is_internal_path("ferry-conformance-9f/x/y"));
        assert!(!is_internal_path("ferry-conformance"));
        assert!(!is_internal_path("my.~probe-notes"));
    }
}

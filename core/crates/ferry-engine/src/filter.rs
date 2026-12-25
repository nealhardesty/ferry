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
//! Four kinds of name are Ferry's own and are **always** out of a sync,
//! whatever the patterns say: the trash folder, the identity marker,
//! temporary files and the backups of a replace (SPEC §6.6, §6.8, §6.19,
//! §17.5). A `!` pattern cannot bring
//! them back, because a sync that copied its own trash would grow without
//! end.

use std::collections::HashMap;

/// The folder each side's trash lives in (SPEC §6.8).
pub const TRASH_DIR: &str = ferry_store::own::TRASH_DIR;
/// The identity marker at a location's root (SPEC §6.19).
pub const MARKER_FILE: &str = ferry_store::own::MARKER_FILE;
/// The text every temporary file's name contains (SPEC §6.6).
pub const TEMP_INFIX: &str = ferry_store::own::TEMP_INFIX;
/// The text the name of a backup contains: the file that was there,
/// moved aside by a file operation while its replacement is moved into
/// place (`ferry_store::own`).
pub const BACKUP_INFIX: &str = ferry_store::own::BACKUP_INFIX;
/// The file at the hub's root that adds patterns to a sync (SPEC §6.14).
pub const IGNORE_FILE: &str = ".ferryignore";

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
pub const PROBE_PREFIX: &str = ".ferry-probe-";
/// What the name of the scratch folder of the store conformance suite
/// begins with. It is a developer's tool, but it runs against real
/// accounts, and what it leaves must never be carried to another side.
pub const CONFORMANCE_PREFIX: &str = "ferry-conformance-";

/// Whether one name is Ferry's own: the trash folder, the identity marker,
/// a temporary file, the backup a replace was making, or the scratch
/// folder of a probe or of the conformance suite. Such a name is never
/// copied, never deleted and never counted, on either side.
///
/// A backup (`.<name>.ferry-old-<id>`) is here because a replace that was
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
        || name == MARKER_FILE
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
}

/// A compiled list of patterns.
///
/// Cheap to clone. Matching is by [`Filter::excludes`]; a [`FilterMemo`]
/// remembers folder decisions across a whole listing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    rules: Vec<Rule>,
    fold_case: bool,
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
    /// sync's own text, then the hub's `.ferryignore`, in that order.
    /// `.git/` is excluded unless `include_git`.
    ///
    /// With `fold_case` the patterns match without regard to letter case,
    /// which is how a pair with a side that ignores case keys its paths
    /// (SPEC §6.5).
    #[must_use]
    pub fn for_sync(
        sync_text: &str,
        ferryignore: Option<&str>,
        include_git: bool,
        fold_case: bool,
    ) -> Self {
        let mut filter = Self {
            rules: Vec::new(),
            fold_case,
        };
        filter.add(BUILT_IN);
        if !include_git {
            filter.add(".git/\n");
        }
        filter.add(sync_text);
        if let Some(text) = ferryignore {
            filter.add(text);
        }
        filter
    }

    /// Appends patterns. They outrank the ones already there.
    pub fn add(&mut self, text: &str) {
        for line in text.lines() {
            if let Some(rule) = compile(line, self.fold_case) {
                self.rules.push(rule);
            }
        }
    }

    /// How many patterns were understood.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Whether there are no patterns.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// What the patterns say about exactly this path, ignoring the folders
    /// above it: `Some(true)` excluded, `Some(false)` included again by a
    /// `!` pattern, `None` not mentioned.
    fn verdict(&self, segments: &[&str], is_dir: bool) -> Option<bool> {
        self.rules
            .iter()
            .rev()
            .find(|rule| (is_dir || !rule.dir_only) && match_segs(&rule.segs, segments))
            .map(|rule| !rule.negated)
    }

    /// Whether the path is left out of the sync: one of Ferry's own names,
    /// or excluded by the patterns, or inside a folder that is.
    ///
    /// `path` is relative, `/`-separated, without a leading slash.
    #[must_use]
    pub fn excludes(&self, path: &str, is_dir: bool) -> bool {
        if path.is_empty() {
            return false;
        }
        let folded;
        let path = if self.fold_case {
            folded = path.to_lowercase();
            folded.as_str()
        } else {
            path
        };
        let segments: Vec<&str> = path.split('/').collect();
        if segments.iter().any(|name| is_internal_name(name)) {
            return true;
        }
        if self.rules.is_empty() {
            return false;
        }
        for depth in 1..segments.len() {
            if self.verdict(&segments[..depth], true) == Some(true) {
                return true;
            }
        }
        self.verdict(&segments, is_dir) == Some(true)
    }
}

/// Remembers which folders a [`Filter`] excludes, so that deciding every
/// path of a large listing costs one folder lookup each.
#[derive(Debug)]
pub struct FilterMemo<'a> {
    filter: &'a Filter,
    dirs: HashMap<String, bool>,
}

impl<'a> FilterMemo<'a> {
    /// A memo over `filter`.
    #[must_use]
    pub fn new(filter: &'a Filter) -> Self {
        Self {
            filter,
            dirs: HashMap::new(),
        }
    }

    /// As [`Filter::excludes`].
    pub fn excludes(&mut self, path: &str, is_dir: bool) -> bool {
        if path.is_empty() {
            return false;
        }
        let (parent, name) = match path.rfind('/') {
            Some(at) => (&path[..at], &path[at + 1..]),
            None => ("", path),
        };
        if is_internal_name(name) {
            return true;
        }
        if self.dir_excluded(parent) {
            return true;
        }
        if self.filter.rules.is_empty() {
            return false;
        }
        let folded;
        let path = if self.filter.fold_case {
            folded = path.to_lowercase();
            folded.as_str()
        } else {
            path
        };
        let segments: Vec<&str> = path.split('/').collect();
        self.filter.verdict(&segments, is_dir) == Some(true)
    }

    fn dir_excluded(&mut self, dir: &str) -> bool {
        if dir.is_empty() {
            return false;
        }
        if let Some(known) = self.dirs.get(dir) {
            return *known;
        }
        let excluded = self.excludes(dir, true);
        self.dirs.insert(dir.to_owned(), excluded);
        excluded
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
            (".ferry-trash", true),
            (".ferry-trash/2026-12-22/a.txt", false),
            (".ferry-id", false),
            ("a/.b.txt.ferry-tmp-1f", false),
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
    fn spec_6_14_order_is_built_in_then_sync_then_ferryignore() {
        let filter = Filter::for_sync("!.DS_Store\n*.bak", Some("!keep.bak"), false, false);
        assert!(!filter.excludes(".DS_Store", false));
        assert!(filter.excludes("x.bak", false));
        assert!(!filter.excludes("keep.bak", false));
    }

    #[test]
    fn ferrys_own_names_cannot_be_included_again() {
        let filter = Filter::parse("!.ferry-trash/\n!.ferry-id\n!*.ferry-tmp-*\n!**");
        assert!(filter.excludes(".ferry-trash/2026-01-01/a", false));
        assert!(filter.excludes("sub/.ferry-trash", true));
        assert!(filter.excludes(".ferry-id", false));
        assert!(filter.excludes("a/.x.ferry-tmp-9", false));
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
        assert!(is_internal_path(".ferry-trash/x"));
        assert!(is_internal_path("a/.ferry-id"));
        assert!(is_temp_name(".a.txt.ferry-tmp-01"));
        assert!(!is_temp_name("a.txt"));
        // The backup of a replace that was cut off: Ferry's own, so never
        // synced, and not a temporary file, so never cleaned away.
        assert!(is_internal_path("a/.b.txt.ferry-old-job7"));
        assert!(!is_temp_name(".b.txt.ferry-old-job7"));
        assert!(Filter::parse("!*.ferry-old-*\n!**").excludes("a/.b.txt.ferry-old-job7", false));
        assert!(!is_internal_path("ferry-trash/x"));
        assert!(is_internal_path(".ferry-probe-01j/a.txt"));
        assert!(is_internal_path("ferry-conformance-9f/x/y"));
        assert!(!is_internal_path("ferry-conformance"));
        assert!(!is_internal_path("my.ferry-probe-notes"));
    }
}

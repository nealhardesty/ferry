//! Paths relative to a location's root (SPEC §3).

use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use unicode_normalization::{UnicodeNormalization, is_nfc};

use crate::error::{Error, Reason, Result};

/// A path relative to a location's root.
///
/// SPEC §3: `/` separates segments, there is no leading slash, and the root
/// itself is the empty path. A `RelPath` is always well formed:
///
/// * no leading, trailing or doubled `/`;
/// * no `.` or `..` segment, so a path can never climb out of its location;
/// * no NUL character.
///
/// Nothing else is checked here. Whether a *store* can hold a name (a colon,
/// a trailing dot, a reserved Windows name) is a property of the store and is
/// decided by [`NameRules`](crate::NameRules), not by this type: Ferry must
/// be able to list and read a file whose name it would refuse to create.
///
/// The text is kept exactly as it was found. SPEC §3 says names are compared
/// in Unicode NFC form and written as found, so equality on `RelPath` is
/// byte equality and [`RelPath::key`] gives the form to compare by.
///
/// Cloning is cheap (a reference count).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(Arc<str>);

impl RelPath {
    /// The location's root: the empty path.
    #[must_use]
    pub fn root() -> Self {
        Self(Arc::from(""))
    }

    /// Checks and wraps a path. The empty string is the root.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) with
    /// [`Reason::InvalidPath`] when the text is not a well-formed relative
    /// path.
    pub fn new(path: impl AsRef<str>) -> Result<Self> {
        let path = path.as_ref();
        if path.is_empty() {
            return Ok(Self::root());
        }
        for segment in path.split('/') {
            check_segment(segment).map_err(|why| invalid(path, why))?;
        }
        Ok(Self(Arc::from(path)))
    }

    /// Builds a path from segments, checking each.
    ///
    /// # Errors
    ///
    /// As [`RelPath::new`]; also when a segment contains `/`.
    pub fn from_segments<I, S>(segments: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut text = String::new();
        for segment in segments {
            let segment = segment.as_ref();
            check_name(segment).map_err(|why| invalid(segment, why))?;
            if !text.is_empty() {
                text.push('/');
            }
            text.push_str(segment);
        }
        Ok(Self(Arc::from(text)))
    }

    /// The path as text: `""` for the root, otherwise `a/b/c`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is the location's root.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The last segment, or `""` for the root.
    #[must_use]
    pub fn name(&self) -> &str {
        match self.0.rfind('/') {
            Some(at) => &self.0[at + 1..],
            None => &self.0,
        }
    }

    /// The folder holding this path. `None` for the root.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        Some(match self.0.rfind('/') {
            Some(at) => Self(Arc::from(&self.0[..at])),
            None => Self::root(),
        })
    }

    /// This path with one more segment.
    ///
    /// # Errors
    ///
    /// When `name` is empty, is `.` or `..`, or contains `/` or NUL.
    pub fn join(&self, name: impl AsRef<str>) -> Result<Self> {
        let name = name.as_ref();
        check_name(name).map_err(|why| invalid(name, why))?;
        Ok(self.join_unchecked(name))
    }

    /// This path followed by every segment of `tail`.
    #[must_use]
    pub fn join_path(&self, tail: &RelPath) -> Self {
        if self.is_root() {
            tail.clone()
        } else if tail.is_root() {
            self.clone()
        } else {
            Self(Arc::from(format!("{}/{}", self.0, tail.0)))
        }
    }

    /// Joins a segment the caller has already checked.
    pub(crate) fn join_unchecked(&self, name: &str) -> Self {
        if self.is_root() {
            Self(Arc::from(name))
        } else {
            Self(Arc::from(format!("{}/{name}", self.0)))
        }
    }

    /// The segments, outermost first. The root has none.
    pub fn segments(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.split('/').filter(|segment| !segment.is_empty())
    }

    /// How many segments the path has. The root has zero.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.segments().count()
    }

    /// Whether `self` is `ancestor` or lies below it. Compared byte for
    /// byte; use [`RelPath::key`] on both first to compare as a store would.
    #[must_use]
    pub fn starts_with(&self, ancestor: &RelPath) -> bool {
        self.strip_prefix(ancestor).is_some()
    }

    /// The rest of the path below `ancestor`, when `self` is `ancestor`
    /// (giving the root) or lies below it.
    #[must_use]
    pub fn strip_prefix(&self, ancestor: &RelPath) -> Option<Self> {
        if ancestor.is_root() {
            return Some(self.clone());
        }
        let rest = self.0.strip_prefix(&*ancestor.0)?;
        if rest.is_empty() {
            Some(Self::root())
        } else {
            rest.strip_prefix('/').map(|rest| Self(Arc::from(rest)))
        }
    }

    /// The path in the form names are compared by (SPEC §3, §6.5).
    ///
    /// Always Unicode NFC. With `case_sensitive` false the result is also
    /// case-folded, which is how a path is matched on a store that ignores
    /// case. Two paths name the same file on such a store exactly when their
    /// keys are equal.
    #[must_use]
    pub fn key(&self, case_sensitive: bool) -> Self {
        if case_sensitive && is_nfc(&self.0) {
            return self.clone();
        }
        Self(Arc::from(fold_name(&self.0, case_sensitive, false)))
    }
}

/// One name (or a whole path) in comparison form: NFC, unless the store
/// tells composed and decomposed forms apart, and case-folded when the store
/// ignores case.
///
/// Folding is `char::to_lowercase` after normalising: simple, locale-free
/// and stable. It is not full Unicode case folding (`ß` and `ss` stay
/// distinct), which errs towards treating two names as different; that is
/// the safe direction, because a missed collision is caught by the store
/// itself and reported, while an invented one would skip a file.
#[must_use]
pub fn fold_name(name: &str, case_sensitive: bool, normalization_sensitive: bool) -> String {
    let normalized: String = if normalization_sensitive {
        name.to_owned()
    } else {
        name.nfc().collect()
    };
    if case_sensitive {
        normalized
    } else {
        // Lowercasing can denormalise in rare cases; normalise once more so
        // the key is a fixed point.
        let lowered: String = normalized.chars().flat_map(char::to_lowercase).collect();
        if normalization_sensitive {
            lowered
        } else {
            lowered.nfc().collect()
        }
    }
}

fn check_segment(segment: &str) -> std::result::Result<(), &'static str> {
    match segment {
        "" => Err("a path has no leading, trailing or doubled separator"),
        "." | ".." => Err("a path has no `.` or `..` segment"),
        _ if segment.contains('\0') => Err("a path has no NUL character"),
        _ => Ok(()),
    }
}

fn check_name(name: &str) -> std::result::Result<(), &'static str> {
    if name.contains('/') {
        return Err("a name has no separator");
    }
    check_segment(name)
}

fn invalid(what: &str, why: &'static str) -> Error {
    // The offending text is not a valid RelPath, so it travels in the
    // message (for the log) rather than in the error's path field.
    Error::unsupported(format!("{why}: {what:?}")).with_reason(Reason::InvalidPath)
}

impl fmt::Debug for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", &*self.0)
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for RelPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for RelPath {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl Default for RelPath {
    fn default() -> Self {
        Self::root()
    }
}

impl std::str::FromStr for RelPath {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::new(s)
    }
}

impl TryFrom<&str> for RelPath {
    type Error = Error;

    fn try_from(s: &str) -> Result<Self> {
        Self::new(s)
    }
}

impl TryFrom<String> for RelPath {
    type Error = Error;

    fn try_from(s: String) -> Result<Self> {
        Self::new(s)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use proptest::prelude::*;

    use super::*;
    use crate::ErrorKind;

    fn p(s: &str) -> RelPath {
        RelPath::new(s).unwrap()
    }

    #[test]
    fn the_root_is_the_empty_path() {
        let root = RelPath::root();
        assert!(root.is_root());
        assert_eq!(root.as_str(), "");
        assert_eq!(root.name(), "");
        assert_eq!(root.parent(), None);
        assert_eq!(root.depth(), 0);
        assert_eq!(p(""), root);
        assert_eq!(RelPath::default(), root);
    }

    #[test]
    fn malformed_paths_are_refused() {
        for bad in [
            "/a", "a/", "a//b", ".", "..", "a/./b", "a/../b", "a\0b", "/",
        ] {
            let err = RelPath::new(bad).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Unsupported, "{bad:?}");
            assert_eq!(err.reason(), Some(Reason::InvalidPath), "{bad:?}");
        }
    }

    #[test]
    fn names_a_store_might_refuse_are_still_paths() {
        // Ferry must be able to list what it would not create (SPEC §6.5).
        for odd in [
            "a:b",
            "trailing.",
            "trailing ",
            "CON",
            "a\\b",
            "...",
            " ",
            "\u{7}",
        ] {
            assert_eq!(p(odd).as_str(), odd);
        }
    }

    #[test]
    fn parent_name_and_join_agree() {
        let path = p("a/b/c.txt");
        assert_eq!(path.name(), "c.txt");
        assert_eq!(path.parent().unwrap(), p("a/b"));
        assert_eq!(p("a").parent().unwrap(), RelPath::root());
        assert_eq!(p("a/b").join("c.txt").unwrap(), path);
        assert_eq!(RelPath::root().join("a").unwrap(), p("a"));
        assert!(path.join("x/y").is_err());
        assert!(path.join("..").is_err());
        assert!(path.join("").is_err());
        assert_eq!(p("a").join_path(&p("b/c")), p("a/b/c"));
        assert_eq!(RelPath::root().join_path(&p("b")), p("b"));
        assert_eq!(p("a").join_path(&RelPath::root()), p("a"));
        assert_eq!(RelPath::from_segments(["a", "b"]).unwrap(), p("a/b"));
        assert!(RelPath::from_segments(["a/b"]).is_err());
        assert_eq!(
            RelPath::from_segments(Vec::<&str>::new()).unwrap(),
            RelPath::root()
        );
    }

    #[test]
    fn prefixes_respect_segment_boundaries() {
        assert!(p("a/b").starts_with(&p("a")));
        assert!(p("a/b").starts_with(&p("a/b")));
        assert!(p("a/b").starts_with(&RelPath::root()));
        assert!(!p("ab/c").starts_with(&p("a")));
        assert_eq!(p("a/b/c").strip_prefix(&p("a")).unwrap(), p("b/c"));
        assert_eq!(p("a").strip_prefix(&p("a")).unwrap(), RelPath::root());
        assert_eq!(p("ab").strip_prefix(&p("a")), None);
    }

    #[test]
    fn keys_compare_unicode_forms_and_optionally_case() {
        let composed = p("caf\u{e9}/R\u{e9}sum\u{e9}.txt");
        let decomposed = p("cafe\u{301}/Re\u{301}sume\u{301}.txt");
        assert_ne!(composed, decomposed, "written as found");
        assert_eq!(composed.key(true), decomposed.key(true));
        assert_ne!(p("A/b").key(true), p("a/B").key(true));
        assert_eq!(p("A/b").key(false), p("a/B").key(false));
        assert_eq!(
            composed.key(false).as_str(),
            "caf\u{e9}/r\u{e9}sum\u{e9}.txt"
        );
    }

    #[test]
    fn fold_name_honours_both_switches() {
        assert_eq!(fold_name("Cafe\u{301}", true, true), "Cafe\u{301}");
        assert_eq!(fold_name("Cafe\u{301}", true, false), "Caf\u{e9}");
        assert_eq!(fold_name("Cafe\u{301}", false, true), "cafe\u{301}");
        assert_eq!(fold_name("Cafe\u{301}", false, false), "caf\u{e9}");
    }

    fn segment() -> impl Strategy<Value = String> {
        "[^/\0]{1,12}".prop_filter("not a dot segment", |s| s != "." && s != "..")
    }

    proptest! {
        #[test]
        fn joining_segments_round_trips(segments in prop::collection::vec(segment(), 0..6)) {
            let path = RelPath::from_segments(&segments).unwrap();
            prop_assert_eq!(path.segments().collect::<Vec<_>>(), segments.iter().map(String::as_str).collect::<Vec<_>>());
            prop_assert_eq!(path.depth(), segments.len());
            prop_assert_eq!(RelPath::new(path.as_str()).unwrap(), path.clone());
            if let Some(last) = segments.last() {
                prop_assert_eq!(path.name(), last.as_str());
                let parent = path.parent().unwrap();
                prop_assert_eq!(parent.join(last).unwrap(), path.clone());
                prop_assert!(path.starts_with(&parent));
                let below = path.strip_prefix(&parent).unwrap();
                prop_assert_eq!(below.as_str(), last.as_str());
            }
        }

        #[test]
        fn keys_are_a_fixed_point(segments in prop::collection::vec(segment(), 1..4), case in any::<bool>()) {
            let path = RelPath::from_segments(&segments).unwrap();
            let key = path.key(case);
            prop_assert_eq!(key.key(case), key.clone());
            prop_assert_eq!(key.depth(), path.depth());
        }

        #[test]
        fn arbitrary_text_never_yields_an_escaping_path(text in ".{0,24}") {
            if let Ok(path) = RelPath::new(&text) {
                prop_assert!(path.segments().all(|s| s != ".." && s != "." && !s.is_empty()));
                prop_assert!(!path.as_str().starts_with('/'));
            }
        }
    }
}

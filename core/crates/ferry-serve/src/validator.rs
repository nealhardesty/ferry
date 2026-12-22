//! Validators and conditional requests (RFC 9110 §8.8, §13).
//!
//! A file's validator is derived from what the store says about it: its
//! size, its modified time and, where the store has one, its version tag
//! (SPEC §12.3). A player that reconnects sends the validator back in
//! `If-Range`, and gets the rest of the *same* file or the whole of the
//! new one, never a splice of the two.

use std::fmt::Write as _;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ferry_store::Entry;
use http::HeaderMap;
use http::header::{
    IF_MATCH, IF_MODIFIED_SINCE, IF_NONE_MATCH, IF_RANGE, IF_UNMODIFIED_SINCE, RANGE,
};
use sha2::{Digest, Sha256};

use crate::range::{self, Requested};

/// What the server knows about a file when it answers for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileFacts {
    /// The size, where the store reports one. Without it there are no
    /// ranges and no `Content-Length`.
    pub(crate) size: Option<u64>,
    /// The modified time in whole seconds since 1970, where the store has
    /// one that HTTP can express.
    pub(crate) modified_secs: Option<u64>,
    /// The entity tag, quotes included. Always strong.
    pub(crate) etag: String,
}

impl FileFacts {
    /// Derives the facts from a store's entry.
    ///
    /// The tag is a hash so that a store's own version tag or identity is
    /// never shown to a client, and so that it is always valid header text.
    pub(crate) fn of(entry: &Entry) -> Self {
        let mut hasher = Sha256::new();
        let mut field = |tag: u8, bytes: &[u8]| {
            hasher.update([tag]);
            hasher.update((bytes.len() as u64).to_be_bytes());
            hasher.update(bytes);
        };
        if let Some(size) = entry.size {
            field(1, &size.to_be_bytes());
        }
        if let Some(modified) = entry.modified {
            field(2, &modified.as_millis().to_be_bytes());
        }
        if let Some(version) = &entry.version {
            field(3, version.as_str().as_bytes());
        }
        if let Some(id) = &entry.store_id {
            field(4, id.as_str().as_bytes());
        }
        let digest = hasher.finalize();
        let mut etag = String::with_capacity(34);
        etag.push('"');
        for byte in &digest[..16] {
            let _ = write!(etag, "{byte:02x}");
        }
        etag.push('"');
        Self {
            size: entry.size,
            modified_secs: entry
                .modified
                .and_then(|time| u64::try_from(time.as_millis().div_euclid(1_000)).ok()),
            etag,
        }
    }

    /// The `Last-Modified` header's text.
    pub(crate) fn last_modified(&self) -> Option<String> {
        let secs = self.modified_secs?;
        let time = UNIX_EPOCH.checked_add(Duration::from_secs(secs))?;
        // HTTP dates have four-digit years.
        (secs < 253_402_300_800).then(|| httpdate::fmt_http_date(time))
    }
}

/// What the preconditions and the range of a `GET` or `HEAD` come to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// 412: `If-Match` or `If-Unmodified-Since` did not hold.
    PreconditionFailed,
    /// 304: the client's copy is current.
    NotModified,
    /// 200: the whole file.
    Whole,
    /// 206: `start..end`.
    Part {
        /// The first byte.
        start: u64,
        /// One past the last byte.
        end: u64,
    },
    /// 416: the range holds no byte of the file.
    Unsatisfiable,
}

/// Evaluates a request's conditional headers in the order RFC 9110 §13.2.2
/// gives, then its range.
pub(crate) fn decide(headers: &HeaderMap, facts: &FileFacts) -> Decision {
    let text = |name| single(headers, name);

    // 1 and 2: If-Match, else If-Unmodified-Since.
    if headers.contains_key(IF_MATCH) {
        if !any_tag(headers, IF_MATCH, |tag| strong_match(tag, &facts.etag)) {
            return Decision::PreconditionFailed;
        }
    } else if let (Some(since), Some(modified)) = (
        text(IF_UNMODIFIED_SINCE).and_then(http_date),
        facts.modified_secs,
    ) && modified > since
    {
        return Decision::PreconditionFailed;
    }

    // 3 and 4: If-None-Match, else If-Modified-Since.
    if headers.contains_key(IF_NONE_MATCH) {
        if any_tag(headers, IF_NONE_MATCH, |tag| weak_match(tag, &facts.etag)) {
            return Decision::NotModified;
        }
    } else if let (Some(since), Some(modified)) = (
        text(IF_MODIFIED_SINCE).and_then(http_date),
        facts.modified_secs,
    ) && modified <= since
    {
        return Decision::NotModified;
    }

    // 5: Range, unless If-Range says the client's part is of another file.
    let Some(size) = facts.size else {
        return Decision::Whole;
    };
    if headers.get_all(RANGE).iter().count() != 1 {
        return Decision::Whole;
    }
    if headers.contains_key(IF_RANGE) {
        let holds = text(IF_RANGE).is_some_and(|value| {
            if value.starts_with('"') || value.starts_with("W/") {
                strong_match(value, &facts.etag)
            } else {
                // A date must be the exact one this server sent.
                http_date(value).is_some_and(|date| facts.modified_secs == Some(date))
            }
        });
        if !holds {
            return Decision::Whole;
        }
    }
    match range::resolve(text(RANGE), size) {
        Requested::Whole => Decision::Whole,
        Requested::Part { start, end } => Decision::Part { start, end },
        Requested::Unsatisfiable => Decision::Unsatisfiable,
    }
}

/// A header that appears once and is plain text.
fn single(headers: &HeaderMap, name: http::HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return None;
    };
    value.to_str().ok().map(str::trim)
}

/// Whether any tag in a list header satisfies `matches`. `*` matches any
/// file that exists, and this one does.
fn any_tag(headers: &HeaderMap, name: http::HeaderName, matches: impl Fn(&str) -> bool) -> bool {
    headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || matches(tag))
}

/// Strong comparison: both strong and identical.
fn strong_match(theirs: &str, ours: &str) -> bool {
    theirs == ours
}

/// Weak comparison: identical once any `W/` is set aside.
fn weak_match(theirs: &str, ours: &str) -> bool {
    theirs.strip_prefix("W/").unwrap_or(theirs) == ours
}

/// An HTTP date as whole seconds since 1970.
fn http_date(text: &str) -> Option<u64> {
    let time: SystemTime = httpdate::parse_http_date(text).ok()?;
    time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use ferry_store::{RelPath, Timestamp, Version};
    use http::HeaderValue;

    use super::*;

    fn facts() -> FileFacts {
        let entry = Entry::file(RelPath::new("a.mp4").unwrap(), 100)
            .with_modified(Some(Timestamp::from_secs(1_700_000_000)));
        FileFacts::of(&entry)
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn the_tag_follows_size_time_and_version() {
        let path = RelPath::new("a").unwrap();
        let base = Entry::file(path.clone(), 100).with_modified(Some(Timestamp::from_secs(5)));
        let tag = |entry: &Entry| FileFacts::of(entry).etag;
        assert_eq!(tag(&base), tag(&base.clone()));
        assert_ne!(
            tag(&base),
            tag(&Entry::file(path.clone(), 101).with_modified(base.modified))
        );
        assert_ne!(
            tag(&base),
            tag(&base.clone().with_modified(Some(Timestamp::from_secs(6))))
        );
        assert_ne!(
            tag(&base),
            tag(&base.clone().with_version(Some(Version::new("v2"))))
        );
        let shown = tag(&base.clone().with_version(Some(Version::new("secret-tag"))));
        assert!(!shown.contains("secret-tag"));
        assert!(shown.starts_with('"') && shown.ends_with('"') && shown.len() == 34);
    }

    #[test]
    fn last_modified_is_an_http_date() {
        assert_eq!(
            facts().last_modified().as_deref(),
            Some("Tue, 14 Nov 2023 22:13:20 GMT")
        );
        let path = RelPath::new("a").unwrap();
        let before_1970 =
            Entry::file(path.clone(), 1).with_modified(Some(Timestamp::from_secs(-5)));
        assert_eq!(FileFacts::of(&before_1970).last_modified(), None);
        let far =
            Entry::file(path.clone(), 1).with_modified(Some(Timestamp::from_millis(i64::MAX)));
        assert_eq!(FileFacts::of(&far).last_modified(), None);
        assert_eq!(FileFacts::of(&Entry::file(path, 1)).last_modified(), None);
    }

    #[test]
    fn no_conditions_means_the_range_or_the_whole() {
        let facts = facts();
        assert_eq!(decide(&headers(&[]), &facts), Decision::Whole);
        assert_eq!(
            decide(&headers(&[("range", "bytes=10-19")]), &facts),
            Decision::Part { start: 10, end: 20 }
        );
        assert_eq!(
            decide(&headers(&[("range", "bytes=100-")]), &facts),
            Decision::Unsatisfiable
        );
        // Two Range headers are not one range.
        assert_eq!(
            decide(
                &headers(&[("range", "bytes=0-1"), ("range", "bytes=2-3")]),
                &facts
            ),
            Decision::Whole
        );
    }

    #[test]
    fn if_none_match_and_if_modified_since_give_304() {
        let facts = facts();
        let etag = facts.etag.clone();
        let date = facts.last_modified().unwrap();
        for value in [
            etag.clone(),
            format!("W/{etag}"),
            format!("\"x\", {etag}"),
            "*".into(),
        ] {
            assert_eq!(
                decide(&headers(&[("if-none-match", &value)]), &facts),
                Decision::NotModified,
                "{value}"
            );
        }
        assert_eq!(
            decide(&headers(&[("if-none-match", "\"other\"")]), &facts),
            Decision::Whole
        );
        assert_eq!(
            decide(&headers(&[("if-modified-since", &date)]), &facts),
            Decision::NotModified
        );
        assert_eq!(
            decide(
                &headers(&[("if-modified-since", "Tue, 14 Nov 2023 22:13:19 GMT")]),
                &facts
            ),
            Decision::Whole
        );
        // If-None-Match outranks If-Modified-Since.
        assert_eq!(
            decide(
                &headers(&[("if-none-match", "\"other\""), ("if-modified-since", &date)]),
                &facts
            ),
            Decision::Whole
        );
        assert_eq!(
            decide(&headers(&[("if-modified-since", "yesterday")]), &facts),
            Decision::Whole
        );
    }

    #[test]
    fn if_match_and_if_unmodified_since_give_412() {
        let facts = facts();
        let etag = facts.etag.clone();
        assert_eq!(
            decide(&headers(&[("if-match", &etag)]), &facts),
            Decision::Whole
        );
        assert_eq!(
            decide(&headers(&[("if-match", "*")]), &facts),
            Decision::Whole
        );
        assert_eq!(
            decide(&headers(&[("if-match", "\"other\"")]), &facts),
            Decision::PreconditionFailed
        );
        // A weak tag never satisfies If-Match.
        assert_eq!(
            decide(&headers(&[("if-match", &format!("W/{etag}"))]), &facts),
            Decision::PreconditionFailed
        );
        assert_eq!(
            decide(
                &headers(&[("if-unmodified-since", "Tue, 14 Nov 2023 22:13:19 GMT")]),
                &facts
            ),
            Decision::PreconditionFailed
        );
        assert_eq!(
            decide(
                &headers(&[("if-unmodified-since", "Tue, 14 Nov 2023 22:13:20 GMT")]),
                &facts
            ),
            Decision::Whole
        );
    }

    #[test]
    fn if_range_decides_between_the_part_and_the_whole() {
        let facts = facts();
        let etag = facts.etag.clone();
        let date = facts.last_modified().unwrap();
        let range = ("range", "bytes=10-19");
        let part = Decision::Part { start: 10, end: 20 };
        assert_eq!(
            decide(&headers(&[range, ("if-range", &etag)]), &facts),
            part
        );
        assert_eq!(
            decide(&headers(&[range, ("if-range", &date)]), &facts),
            part
        );
        for stale in [
            "\"other\"".to_owned(),
            format!("W/{etag}"),
            "Tue, 14 Nov 2023 22:13:19 GMT".to_owned(),
            "Tue, 14 Nov 2023 22:13:21 GMT".to_owned(),
            "nonsense".to_owned(),
        ] {
            assert_eq!(
                decide(&headers(&[range, ("if-range", &stale)]), &facts),
                Decision::Whole,
                "{stale}"
            );
        }
        // If-Range without Range changes nothing.
        assert_eq!(
            decide(&headers(&[("if-range", &etag)]), &facts),
            Decision::Whole
        );
    }

    #[test]
    fn a_file_of_unknown_size_has_no_ranges() {
        let entry = Entry::new(RelPath::new("doc").unwrap(), ferry_store::EntryKind::File);
        let facts = FileFacts::of(&entry);
        assert_eq!(
            decide(&headers(&[("range", "bytes=0-1")]), &facts),
            Decision::Whole
        );
    }
}

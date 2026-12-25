//! The share model the phase 6 server is built on (SPEC §12).
//!
//! **Nothing in this module is reachable from a socket.** It exists so
//! that the loopback player of phase 2 and the web shares of phase 6 are
//! one design: the same site and routes (`site.rs`), the same file serving
//! (`file.rs`), the same request records. What is here is the
//! part that can be written and tested without listening on a network:
//! reading an address (SPEC §12.2) and resolving a path inside a share's
//! root (SPEC §12.3). **It has not had a security review and must have one
//! before a route is mounted on it.**
//!
//! A share's settings are the [`ferry_db::Share`] row. This module adds
//! nothing to them.

use ferry_db::{Share, ShareAccess};
use ferry_store::RelPath;

use crate::address::{RESERVED, decode_segment};

/// Why a path was refused. All of them are a 404 to the client: a share
/// never says which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PathRefusal {
    /// A segment was not a plain name: a parent step, an escaped
    /// separator, a malformed escape, a control character.
    NotPlain,
    /// A hidden file or folder in a share that leaves them out.
    Hidden,
    /// The share is of one file, and the path names something below it.
    BelowAFile,
    /// The storage interface refused the path.
    Store,
}

/// Which of the addresses of SPEC §12.2 a path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Address<'a> {
    /// `/`: the entry page.
    Entry,
    /// `/<name>/...`: a share. `rest` is still encoded.
    Share {
        /// The share's name, still encoded.
        name: &'a str,
        /// What follows, without a leading `/`.
        rest: &'a str,
    },
    /// `/s/<token>/...`: a secret-link share.
    Secret {
        /// The token.
        token: &'a str,
        /// What follows.
        rest: &'a str,
    },
    /// `/dav/<name>/...`: a share over WebDAV.
    Dav {
        /// The share's name, still encoded.
        name: &'a str,
        /// What follows.
        rest: &'a str,
    },
    /// `/_ferry/...`: the server's own addresses.
    Internal {
        /// What follows `/_ferry/`.
        rest: &'a str,
    },
}

impl<'a> Address<'a> {
    /// Reads a request path. `None` when it is not an absolute path.
    #[must_use]
    pub fn classify(path: &'a str) -> Option<Self> {
        let below = path.strip_prefix('/')?;
        if below.is_empty() {
            return Some(Self::Entry);
        }
        if let Some(rest) = path.strip_prefix(RESERVED) {
            return Some(Self::Internal { rest });
        }
        let (first, rest) = below.split_once('/').unwrap_or((below, ""));
        let two = |rest: &'a str| rest.split_once('/').unwrap_or((rest, ""));
        Some(match first {
            "_ferry" => Self::Internal { rest },
            "s" => {
                let (token, rest) = two(rest);
                Self::Secret { token, rest }
            }
            "dav" => {
                let (name, rest) = two(rest);
                Self::Dav { name, rest }
            }
            name => Self::Share { name, rest },
        })
    }
}

/// Whether a share's name can be used in an address (SPEC §12.2): one to
/// 64 letters, digits, `-`, `.` or `_`, not starting with `.` or `_`, and
/// not one of the names the server keeps for itself.
#[must_use]
pub fn is_valid_share_name(name: &str) -> bool {
    let plain = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
    plain
        && (1..=64).contains(&name.len())
        && !name.starts_with(['.', '_'])
        && !["s", "dav"].contains(&name.to_ascii_lowercase().as_str())
}

/// Whether a share is listed on the entry page (SPEC §12.2): secret-link
/// shares never are.
#[must_use]
pub fn is_listed(share: &Share) -> bool {
    share.enabled && share.access != ShareAccess::SecretLink
}

/// Resolves the part of an address after a share's name to a path in the
/// share's location (SPEC §12.3).
///
/// Each segment is decoded exactly once and must then be a plain name.
/// Parent steps are refused, not resolved, so the result is always the
/// share's root or below it; `tests::a_resolved_path_never_leaves_the_root`
/// checks that for generated input. Links are not followed because the
/// storage interface never follows them.
///
/// # Errors
///
/// A [`PathRefusal`]; see its variants.
pub fn resolve_in_share(share: &Share, rest: &str) -> Result<RelPath, PathRefusal> {
    let root = RelPath::new(&share.path).map_err(|_| PathRefusal::Store)?;
    let mut names = Vec::new();
    // One trailing slash is a folder's address; an empty segment anywhere
    // else is not a name.
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if !rest.is_empty() {
        for raw in rest.split('/') {
            let name = decode_segment(raw).ok_or(PathRefusal::NotPlain)?;
            if name.starts_with('.') && !share.hidden_files {
                return Err(PathRefusal::Hidden);
            }
            names.push(name);
        }
    }
    if names.is_empty() {
        return Ok(root);
    }
    if share.is_file {
        return Err(PathRefusal::BelowAFile);
    }
    let tail = RelPath::from_segments(&names).map_err(|_| PathRefusal::Store)?;
    Ok(root.join_path(&tail))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use ferry_db::{Db, LocationSpec, ShareSpec};
    use proptest::prelude::*;

    use super::*;

    fn share(path: &str, change: impl FnOnce(&mut ShareSpec)) -> Share {
        let db = Db::open_in_memory().unwrap();
        let location = db
            .create_location(&LocationSpec::device("Files", "/files"), 1)
            .unwrap();
        let mut spec = ShareSpec::new(location.id, path, "films");
        change(&mut spec);
        db.create_share(&spec, 2).unwrap()
    }

    #[test]
    fn addresses_are_told_apart() {
        use Address::{Dav, Entry, Internal, Secret, Share};
        assert_eq!(Address::classify("/"), Some(Entry));
        assert_eq!(Address::classify(""), None);
        assert_eq!(Address::classify("films"), None);
        assert_eq!(
            Address::classify("/films"),
            Some(Share {
                name: "films",
                rest: ""
            })
        );
        assert_eq!(
            Address::classify("/films/a/b.mp4"),
            Some(Share {
                name: "films",
                rest: "a/b.mp4"
            })
        );
        assert_eq!(
            Address::classify("/s/tok/a.mp4"),
            Some(Secret {
                token: "tok",
                rest: "a.mp4"
            })
        );
        assert_eq!(
            Address::classify("/dav/films/a"),
            Some(Dav {
                name: "films",
                rest: "a"
            })
        );
        assert_eq!(
            Address::classify("/_ferry/shares.json"),
            Some(Internal {
                rest: "shares.json"
            })
        );
        assert_eq!(Address::classify("/_ferry"), Some(Internal { rest: "" }));
    }

    #[test]
    fn share_names_cannot_shadow_the_servers_own() {
        for good in ["films", "Photos-2026", "a.b_c", "x"] {
            assert!(is_valid_share_name(good), "{good}");
        }
        for bad in [
            "",
            "s",
            "S",
            "dav",
            "_ferry",
            ".hidden",
            "a/b",
            "a b",
            "é",
            &"x".repeat(65),
        ] {
            assert!(!is_valid_share_name(bad), "{bad}");
        }
    }

    #[test]
    fn paths_resolve_inside_the_root() {
        let films = share("media/films", |_| {});
        let at = |rest| resolve_in_share(&films, rest).map(|p| p.as_str().to_owned());
        assert_eq!(at("").as_deref(), Ok("media/films"));
        assert_eq!(at("a.mp4").as_deref(), Ok("media/films/a.mp4"));
        assert_eq!(
            at("2026/a%20b.mp4").as_deref(),
            Ok("media/films/2026/a b.mp4")
        );
        assert_eq!(at("2026/").as_deref(), Ok("media/films/2026"));
        for escape in [
            "..",
            "../x",
            "a/../../x",
            "%2e%2e/x",
            "a/%2E%2E",
            "a//b",
            "/a",
            "a%2F..%2Fb",
            "a\\..\\b",
            "a%5C..",
            "./a",
            "a/%00",
        ] {
            assert_eq!(at(escape), Err(PathRefusal::NotPlain), "{escape}");
        }
    }

    #[test]
    fn hidden_files_are_refused_unless_the_share_includes_them() {
        let closed = share("docs", |_| {});
        assert_eq!(
            resolve_in_share(&closed, ".git/config"),
            Err(PathRefusal::Hidden)
        );
        assert_eq!(
            resolve_in_share(&closed, "a/.env"),
            Err(PathRefusal::Hidden)
        );
        assert_eq!(
            resolve_in_share(&closed, "a/%2Eenv"),
            Err(PathRefusal::Hidden)
        );
        let open = share("docs", |spec| spec.hidden_files = true);
        assert_eq!(
            resolve_in_share(&open, "a/.env").unwrap().as_str(),
            "docs/a/.env"
        );
        // Including hidden files does not include parent steps.
        assert_eq!(resolve_in_share(&open, ".."), Err(PathRefusal::NotPlain));
    }

    #[test]
    fn a_file_share_is_one_file() {
        let one = share("docs/report.pdf", |spec| spec.is_file = true);
        assert_eq!(
            resolve_in_share(&one, "").unwrap().as_str(),
            "docs/report.pdf"
        );
        assert_eq!(resolve_in_share(&one, "x"), Err(PathRefusal::BelowAFile));
    }

    #[test]
    fn listing_leaves_out_secret_links_and_disabled_shares() {
        assert!(is_listed(&share("a", |_| {})));
        assert!(!is_listed(
            &share("a", |s| s.access = ShareAccess::SecretLink)
        ));
        assert!(!is_listed(&share("a", |s| s.enabled = false)));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]

        #[test]
        fn a_resolved_path_never_leaves_the_root(
            rest in proptest::collection::vec(
                prop_oneof![
                    Just("..".to_owned()), Just(".".to_owned()), Just("%2e%2e".to_owned()),
                    Just("%2F".to_owned()), Just("%5c".to_owned()), Just(String::new()),
                    Just("%2e".to_owned()), Just("..%2f..".to_owned()),
                    "[a-z.%/\\\\0-9]{0,6}",
                ],
                0..6,
            ).prop_map(|parts| parts.join("/")),
            hidden in any::<bool>(),
        ) {
            static SHARES: std::sync::LazyLock<[Share; 2]> = std::sync::LazyLock::new(|| {
                [false, true].map(|hidden| share("root/inner", |spec| spec.hidden_files = hidden))
            });
            let share = &SHARES[usize::from(hidden)];
            let root = RelPath::new("root/inner").unwrap();
            if let Ok(path) = resolve_in_share(share, &rest) {
                prop_assert!(path.starts_with(&root), "{rest:?} -> {path}");
                prop_assert!(path.segments().all(|s| s != ".." && s != "." && !s.is_empty()));
            }
        }
    }
}

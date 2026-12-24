//! Drive's records as they travel, and how they become Ferry's.
//!
//! Only the fields Ferry reads are asked for (`fields=`), which is what
//! Google recommends and what keeps a listing of a large folder small.

use std::cmp::Ordering;

use serde::Deserialize;

use super::mime;
use super::time::parse_rfc3339;
use crate::entry::{ContentHash, Entry, EntryKind, HashAlgorithm, StoreId, Timestamp, Version};
use crate::path::RelPath;

/// The fields of a file Ferry reads, for `files.get`, `files.create`,
/// `files.update` and `files.copy`.
pub(crate) const FILE_FIELDS: &str = "id,name,mimeType,parents,size,modifiedTime,createdTime,\
md5Checksum,headRevisionId,version,trashed,webViewLink,ownedByMe,\
shortcutDetails(targetId,targetMimeType),capabilities(canEdit,canTrash,canDownload,canAddChildren)";

/// The same, wrapped for `files.list`.
pub(crate) fn list_fields() -> String {
    format!("nextPageToken,incompleteSearch,files({FILE_FIELDS})")
}

/// The same, wrapped for `changes.list`.
pub(crate) fn change_fields() -> String {
    format!(
        "nextPageToken,newStartPageToken,changes(fileId,removed,changeType,file({FILE_FIELDS}))"
    )
}

/// One file, folder, shortcut or Google document, as Drive describes it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileResource {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) mime_type: String,
    #[serde(default)]
    pub(crate) parents: Vec<String>,
    /// Drive writes 64-bit numbers as text.
    pub(crate) size: Option<String>,
    pub(crate) modified_time: Option<String>,
    pub(crate) created_time: Option<String>,
    pub(crate) md5_checksum: Option<String>,
    pub(crate) head_revision_id: Option<String>,
    pub(crate) version: Option<String>,
    #[serde(default)]
    pub(crate) trashed: bool,
    pub(crate) web_view_link: Option<String>,
    pub(crate) owned_by_me: Option<bool>,
    pub(crate) shortcut_details: Option<ShortcutDetails>,
    pub(crate) capabilities: Option<Capabilities>,
}

/// What `files.get` says about a file's picture: asked for by itself,
/// when a thumbnail is wanted, and never with a listing. The link is
/// good for hours at most, so it is not something to keep.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ThumbnailFields {
    pub(crate) has_thumbnail: Option<bool>,
    pub(crate) thumbnail_link: Option<String>,
}

/// The fields of [`ThumbnailFields`].
pub(crate) const THUMBNAIL_FIELDS: &str = "hasThumbnail,thumbnailLink";

/// A thumbnail link asking for a picture of at most `pixels` on its
/// longest side. Drive's links end in `=s220`, a size; that ending is
/// replaced. A link of any other shape is used as it came, at whatever
/// size Drive chose.
pub(crate) fn sized_thumbnail_link(link: &str, pixels: u32) -> String {
    if let Some((head, size)) = link.rsplit_once("=s")
        && !size.is_empty()
        && size.bytes().all(|byte| byte.is_ascii_digit())
    {
        return format!("{head}=s{}", pixels.clamp(16, 1600));
    }
    link.to_owned()
}

/// Where a shortcut points.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShortcutDetails {
    pub(crate) target_id: Option<String>,
    pub(crate) target_mime_type: Option<String>,
}

/// What the signed-in user may do with a file.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Capabilities {
    pub(crate) can_edit: Option<bool>,
    pub(crate) can_trash: Option<bool>,
    pub(crate) can_download: Option<bool>,
    pub(crate) can_add_children: Option<bool>,
}

/// One page of `files.list`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileList {
    pub(crate) next_page_token: Option<String>,
    #[serde(default)]
    pub(crate) files: Vec<FileResource>,
}

/// One page of `changes.list`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangeList {
    pub(crate) next_page_token: Option<String>,
    pub(crate) new_start_page_token: Option<String>,
    #[serde(default)]
    pub(crate) changes: Vec<ChangeResource>,
}

/// One change to one file.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangeResource {
    pub(crate) file_id: Option<String>,
    #[serde(default)]
    pub(crate) removed: bool,
    /// `file` or `drive`. Absent in old answers, which were all files.
    pub(crate) change_type: Option<String>,
    pub(crate) file: Option<FileResource>,
}

/// `changes.getStartPageToken`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartPageToken {
    pub(crate) start_page_token: String,
}

/// `about.get`, the part Ferry reads.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct About {
    #[serde(default)]
    pub(crate) storage_quota: StorageQuota,
    pub(crate) user: Option<AboutUser>,
}

/// The account's space. Every number is text; `limit` is absent for an
/// account with no limit.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StorageQuota {
    pub(crate) limit: Option<String>,
    pub(crate) usage: Option<String>,
}

/// Who is signed in.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AboutUser {
    pub(crate) display_name: Option<String>,
    pub(crate) email_address: Option<String>,
}

/// What kind of thing a Drive item is, as far as Ferry cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum DriveKind {
    /// A folder.
    Folder,
    /// A file with bytes.
    File,
    /// A shortcut to another item. Listed as a link, never followed
    /// (SPEC §8.5).
    Shortcut,
    /// A Google Doc, Sheet, Slide, Form or other item that lives only in
    /// Google's editors and has no bytes to copy (SPEC §6.5, §8.5).
    GoogleDocument,
}

impl FileResource {
    pub(crate) fn kind(&self) -> DriveKind {
        if self.mime_type == mime::FOLDER {
            DriveKind::Folder
        } else if self.mime_type == mime::SHORTCUT {
            DriveKind::Shortcut
        } else if self.mime_type.starts_with(mime::NATIVE_PREFIX) {
            DriveKind::GoogleDocument
        } else {
            DriveKind::File
        }
    }

    pub(crate) fn is_folder(&self) -> bool {
        self.kind() == DriveKind::Folder
    }

    pub(crate) fn size(&self) -> Option<u64> {
        self.size.as_deref().and_then(|size| size.parse().ok())
    }

    pub(crate) fn modified(&self) -> Option<Timestamp> {
        self.modified_time.as_deref().and_then(parse_rfc3339)
    }

    pub(crate) fn created(&self) -> Option<Timestamp> {
        self.created_time.as_deref().and_then(parse_rfc3339)
    }

    /// The MD5 Drive holds for every file with bytes (SPEC §8.5).
    pub(crate) fn md5(&self) -> Option<ContentHash> {
        let hex = self.md5_checksum.as_deref()?;
        let digest = data_encoding::HEXLOWER_PERMISSIVE
            .decode(hex.as_bytes())
            .ok()?;
        (digest.len() == 16).then(|| ContentHash::new(HashAlgorithm::Md5, digest))
    }

    /// The tag that changes when the content does.
    ///
    /// `headRevisionId` names the current revision of the bytes, and only
    /// an upload changes it. Drive's `version` counts *every* change,
    /// renames and changes of time included, so as a content tag it would
    /// report a change where SPEC §6.1 must see none. It is the fallback
    /// for a file with no revision, prefixed so the two never compare equal.
    pub(crate) fn version_tag(&self) -> Option<Version> {
        match (&self.head_revision_id, &self.version) {
            (Some(revision), _) if !revision.is_empty() => Some(Version::new(revision)),
            (_, Some(version)) if !version.is_empty() => Some(Version::new(format!("v{version}"))),
            _ => None,
        }
    }

    /// This item as the entry at `path`.
    pub(crate) fn to_entry(&self, path: RelPath) -> Entry {
        let hidden = self.name.starts_with('.');
        let read_only = self
            .capabilities
            .as_ref()
            .and_then(|can| can.can_edit)
            .is_some_and(|can_edit| !can_edit);
        let base = match self.kind() {
            DriveKind::Folder => Entry::folder(path),
            DriveKind::Shortcut => Entry::new(path, EntryKind::Link),
            DriveKind::GoogleDocument => Entry::new(path, EntryKind::Other),
            DriveKind::File => {
                // A record without a size is passed on as "size unknown",
                // never as an empty file.
                let mut file = Entry::new(path, EntryKind::File);
                file.size = self.size();
                file.with_version(self.version_tag()).with_hash(self.md5())
            }
        };
        base.with_modified(self.modified())
            .with_store_id(Some(StoreId::new(&self.id)))
            .with_hidden(hidden)
            .with_read_only(read_only)
    }
}

/// Orders items that share one name in one folder, the one a path means
/// first (SPEC §6.5, §8.5: Drive allows duplicate names).
///
/// * A folder comes before anything else, since it holds a tree, and of two
///   folders the **oldest**: a folder's modified time moves whenever its
///   contents do, so "newest" would let a path flip between two trees from
///   one run to the next.
/// * Then files with bytes, **newest first** by modified time (SPEC §6.5).
/// * Then shortcuts and Google documents, which sync skips anyway, so one
///   never hides a file of the same name.
///
/// Ties fall to the creation time and then the ID, so the answer never
/// depends on the order Drive happened to list them in.
pub(crate) fn precedence(a: &FileResource, b: &FileResource) -> Ordering {
    fn class(kind: DriveKind) -> u8 {
        match kind {
            DriveKind::Folder => 0,
            DriveKind::File => 1,
            DriveKind::Shortcut => 2,
            DriveKind::GoogleDocument => 3,
        }
    }
    let (ka, kb) = (a.kind(), b.kind());
    class(ka)
        .cmp(&class(kb))
        .then_with(|| match ka {
            DriveKind::Folder => a.created().cmp(&b.created()),
            _ => b
                .modified()
                .cmp(&a.modified())
                .then_with(|| b.created().cmp(&a.created())),
        })
        .then_with(|| a.id.cmp(&b.id))
}

/// Whether a Drive name can be one segment of a Ferry path. Drive allows
/// `/` in a name, and names such as `.` and `..`; a path cannot say them.
/// Such items are left out of listings and reported by
/// [`DriveStore::list_items`](super::DriveStore::list_items); Ferry never
/// rewrites a name to make it fit (SPEC §6.5).
pub(crate) fn is_path_segment(name: &str) -> bool {
    !(name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0'))
}

/// Quotes a value for a `q=` search string: Drive wants `\` and `'`
/// escaped with a backslash.
pub(crate) fn quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for c in value.chars() {
        if matches!(c, '\\' | '\'') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn item(json: &str) -> FileResource {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_file_becomes_an_entry() {
        // The shape of a real `files.get` answer for a small text file.
        let file = item(
            r#"{
              "id": "1AbCdEfGhIjKlMnOpQrStUvWxYz012345",
              "name": "notes.txt",
              "mimeType": "text/plain",
              "parents": ["0AJ1x2y3z4w5vUk9PVA"],
              "size": "11",
              "modifiedTime": "2026-12-22T10:11:12.345Z",
              "createdTime": "2026-12-20T08:00:00.000Z",
              "md5Checksum": "5eb63bbbe01eeed093cb22bb8f5acdc3",
              "headRevisionId": "0B0x1y2z3w4v5dTBsY1hLMEpEQkZPcnRwS2hRPQ",
              "version": "7",
              "trashed": false,
              "ownedByMe": true,
              "capabilities": {"canEdit": true, "canTrash": true, "canDownload": true}
            }"#,
        );
        assert_eq!(file.kind(), DriveKind::File);
        let entry = file.to_entry(RelPath::new("docs/notes.txt").unwrap());
        assert_eq!(entry.kind, EntryKind::File);
        assert_eq!(entry.size, Some(11));
        assert_eq!(entry.modified, parse_rfc3339("2026-12-22T10:11:12.345Z"));
        assert!(entry.modified.is_some());
        assert_eq!(
            entry.version.unwrap().as_str(),
            "0B0x1y2z3w4v5dTBsY1hLMEpEQkZPcnRwS2hRPQ"
        );
        assert_eq!(
            entry.store_id.unwrap().as_str(),
            "1AbCdEfGhIjKlMnOpQrStUvWxYz012345"
        );
        let hash = entry.hash.unwrap();
        assert_eq!(hash.algorithm, HashAlgorithm::Md5);
        assert_eq!(hash.to_hex(), "5eb63bbbe01eeed093cb22bb8f5acdc3");
        assert!(!entry.hidden && !entry.read_only);
    }

    #[test]
    fn folders_shortcuts_and_google_documents_have_no_bytes() {
        let folder = item(
            r#"{"id":"f1","name":"Photos","mimeType":"application/vnd.google-apps.folder",
                "modifiedTime":"2026-01-01T00:00:00.000Z"}"#,
        );
        let entry = folder.to_entry(RelPath::new("Photos").unwrap());
        assert_eq!(
            (
                entry.kind,
                entry.size,
                entry.version.clone(),
                entry.hash.clone()
            ),
            (EntryKind::Folder, None, None, None)
        );
        assert!(entry.modified.is_some() && entry.store_id.is_some());

        let shortcut = item(
            r#"{"id":"s1","name":"Budget","mimeType":"application/vnd.google-apps.shortcut",
                "shortcutDetails":{"targetId":"t1","targetMimeType":"application/pdf"}}"#,
        );
        assert_eq!(shortcut.kind(), DriveKind::Shortcut);
        assert_eq!(
            shortcut.to_entry(RelPath::new("Budget").unwrap()).kind,
            EntryKind::Link
        );

        for mime in [
            "application/vnd.google-apps.document",
            "application/vnd.google-apps.spreadsheet",
            "application/vnd.google-apps.presentation",
            "application/vnd.google-apps.form",
            "application/vnd.google-apps.drawing",
            "application/vnd.google-apps.jam",
        ] {
            let doc = item(&format!(
                r#"{{"id":"d1","name":"Plan","mimeType":"{mime}"}}"#
            ));
            assert_eq!(doc.kind(), DriveKind::GoogleDocument, "{mime}");
            let entry = doc.to_entry(RelPath::new("Plan").unwrap());
            assert_eq!((entry.kind, entry.size), (EntryKind::Other, None));
        }
    }

    #[test]
    fn flags_and_fallbacks() {
        let file = item(
            r#"{"id":"a","name":".secret","mimeType":"text/plain","size":"3","version":"12",
                "capabilities":{"canEdit":false}}"#,
        );
        let entry = file.to_entry(RelPath::new(".secret").unwrap());
        assert!(entry.hidden && entry.read_only);
        // No revision: the change counter stands in, marked as such.
        assert_eq!(entry.version.unwrap().as_str(), "v12");
        assert_eq!(entry.hash, None);
        // A checksum that is not an MD5 is not passed on as one.
        let odd = item(r#"{"id":"a","name":"x","mimeType":"text/plain","md5Checksum":"zz"}"#);
        assert_eq!(odd.md5(), None);
    }

    #[test]
    fn the_item_a_path_means_is_chosen_the_same_way_every_time() {
        let old_file = item(
            r#"{"id":"b","name":"n","mimeType":"text/plain","modifiedTime":"2026-01-01T00:00:00Z"}"#,
        );
        let new_file = item(
            r#"{"id":"c","name":"n","mimeType":"text/plain","modifiedTime":"2026-06-01T00:00:00Z"}"#,
        );
        let same_time = item(
            r#"{"id":"a","name":"n","mimeType":"text/plain","modifiedTime":"2026-06-01T00:00:00Z"}"#,
        );
        let old_folder = item(
            r#"{"id":"z","name":"n","mimeType":"application/vnd.google-apps.folder",
                "createdTime":"2020-01-01T00:00:00Z","modifiedTime":"2026-12-01T00:00:00Z"}"#,
        );
        let new_folder = item(
            r#"{"id":"y","name":"n","mimeType":"application/vnd.google-apps.folder",
                "createdTime":"2025-01-01T00:00:00Z","modifiedTime":"2026-01-01T00:00:00Z"}"#,
        );
        let doc = item(
            r#"{"id":"0","name":"n","mimeType":"application/vnd.google-apps.document",
                "modifiedTime":"2027-01-01T00:00:00Z"}"#,
        );
        let shortcut = item(
            r#"{"id":"1","name":"n","mimeType":"application/vnd.google-apps.shortcut",
                "modifiedTime":"2027-01-01T00:00:00Z"}"#,
        );
        let mut all = [
            doc, old_file, new_folder, shortcut, same_time, new_file, old_folder,
        ];
        all.sort_by(precedence);
        let order: Vec<String> = all.iter().map(|f| f.id.clone()).collect();
        // Oldest folder, the other folder, newest file (ID breaks the tie),
        // the older file, the shortcut, the Google document.
        assert_eq!(order, ["z", "y", "a", "c", "b", "1", "0"]);
        all.reverse();
        all.sort_by(precedence);
        let again: Vec<String> = all.iter().map(|f| f.id.clone()).collect();
        assert_eq!(again, order);
    }

    #[test]
    fn search_values_are_quoted() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote("it's"), r"'it\'s'");
        assert_eq!(quote(r"back\slash"), r"'back\\slash'");
        assert_eq!(quote(r"\'"), r"'\\\''");
    }

    #[test]
    fn names_a_path_cannot_say() {
        for bad in ["", ".", "..", "a/b", "/", "nul\0"] {
            assert!(!is_path_segment(bad), "{bad:?}");
        }
        for good in ["a", ".hidden", "a b", "caf\u{e9}", "con", "a\\b", "..."] {
            assert!(is_path_segment(good), "{good:?}");
        }
    }

    #[test]
    fn pages_parse() {
        let list: FileList = serde_json::from_str(
            r#"{"nextPageToken":"~!!~AI9FV7Q","incompleteSearch":false,
                "files":[{"id":"1","name":"a","mimeType":"text/plain"}]}"#,
        )
        .unwrap();
        assert_eq!(list.next_page_token.as_deref(), Some("~!!~AI9FV7Q"));
        assert_eq!(list.files.len(), 1);
        let empty: FileList = serde_json::from_str("{}").unwrap();
        assert!(empty.files.is_empty() && empty.next_page_token.is_none());

        let changes: ChangeList = serde_json::from_str(
            r#"{"newStartPageToken":"9042","changes":[
                {"changeType":"file","fileId":"1","removed":true},
                {"changeType":"file","fileId":"2","removed":false,
                 "file":{"id":"2","name":"b","mimeType":"text/plain","trashed":true}}]}"#,
        )
        .unwrap();
        assert_eq!(changes.new_start_page_token.as_deref(), Some("9042"));
        assert!(changes.changes[0].removed && changes.changes[0].file.is_none());
        assert!(changes.changes[1].file.as_ref().unwrap().trashed);

        let about: About = serde_json::from_str(
            r#"{"storageQuota":{"limit":"16106127360","usage":"1024","usageInDrive":"512"},
                "user":{"displayName":"T","emailAddress":"t@example.com"}}"#,
        )
        .unwrap();
        assert_eq!(about.storage_quota.limit.as_deref(), Some("16106127360"));
        let unlimited: About = serde_json::from_str(r#"{"storageQuota":{"usage":"5"}}"#).unwrap();
        assert!(unlimited.storage_quota.limit.is_none());
    }

    #[test]
    fn a_thumbnail_link_is_asked_for_at_the_size_wanted() {
        let link = "https://lh3.googleusercontent.com/drive-storage/AJQWtBP=w1-h2=s220";
        assert_eq!(
            sized_thumbnail_link(link, 256),
            "https://lh3.googleusercontent.com/drive-storage/AJQWtBP=w1-h2=s256"
        );
        // Never absurd, whatever is asked.
        assert!(sized_thumbnail_link(link, 0).ends_with("=s16"));
        assert!(sized_thumbnail_link(link, 100_000).ends_with("=s1600"));
        // A shape this code does not know is left alone.
        for other in [
            "https://example.invalid/thumb?id=1",
            "https://example.invalid/t=sabc",
            "https://example.invalid/t=s",
        ] {
            assert_eq!(sized_thumbnail_link(other, 256), other);
        }
        let fields: ThumbnailFields =
            serde_json::from_str(r#"{"hasThumbnail":true,"thumbnailLink":"https://x/y=s220"}"#)
                .unwrap();
        assert_eq!(fields.has_thumbnail, Some(true));
        assert_eq!(fields.thumbnail_link.as_deref(), Some("https://x/y=s220"));
        let none: ThumbnailFields = serde_json::from_str("{}").unwrap();
        assert_eq!(none, ThumbnailFields::default());
    }
}

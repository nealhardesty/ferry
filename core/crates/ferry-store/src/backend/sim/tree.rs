//! The simulated store's file tree and every rule about it, with no
//! concurrency and no I/O: plain functions over plain data, so that the
//! behaviour the conformance suite pins down is easy to read here.
//!
//! The tree is persistent: a folder's children are behind a reference
//! count, a snapshot is one pointer copy, and a change copies only the
//! folders on the path to it.

use std::collections::BTreeMap;
use std::sync::Arc;

use bytes::Bytes;
use sha2::{Digest, Sha256};

use crate::ability::{Abilities, Ability};
use crate::entry::{ContentHash, Entry, EntryKind, HashAlgorithm, StoreId, Timestamp, Version};
use crate::error::{Error, Reason, Result};
use crate::path::{RelPath, fold_name};
use crate::store::{Precondition, WriteOptions};

#[derive(Clone, Debug, Default)]
pub(super) struct Dir {
    /// Children by comparison key: the name as the store matches it.
    pub(super) children: BTreeMap<String, Node>,
}

#[derive(Clone, Debug)]
pub(super) struct Node {
    /// The name as written.
    pub(super) name: Arc<str>,
    pub(super) id: u64,
    pub(super) modified: Timestamp,
    pub(super) hidden: bool,
    pub(super) read_only: bool,
    pub(super) kind: NodeKind,
}

#[derive(Clone, Debug)]
pub(super) enum NodeKind {
    File {
        content: Bytes,
        version: u64,
        hash: Option<Arc<[u8]>>,
    },
    Dir(Arc<Dir>),
    Link,
    Other,
}

impl Node {
    fn is_dir(&self) -> bool {
        matches!(self.kind, NodeKind::Dir(_))
    }

    fn size(&self) -> u64 {
        match &self.kind {
            NodeKind::File { content, .. } => content.len() as u64,
            _ => 0,
        }
    }

    /// The bytes in this node and everything below it.
    fn total(&self) -> u64 {
        fn below(dir: &Dir) -> u64 {
            dir.children.values().map(Node::total).sum()
        }
        match &self.kind {
            NodeKind::Dir(dir) => below(dir),
            _ => self.size(),
        }
    }
}

/// What the change feed remembers about one change. Entries are looked up
/// when the feed is read, as a real feed reports a file's current state.
#[derive(Clone, Debug)]
pub(super) enum FeedItem {
    Upserted(RelPath),
    Removed(RelPath, u64),
}

/// A point-in-time copy of a simulated store's files: what
/// [`SimStore::snapshot`](super::SimStore::snapshot) returns and
/// [`SimStore::restore`](super::SimStore::restore) takes. Costs one pointer
/// to take and to keep.
#[derive(Clone, Debug)]
pub struct SimSnapshot {
    pub(super) root: Arc<Dir>,
    pub(super) used: u64,
}

/// One item of a simulated store's tree, as tests see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimItem {
    /// What it is.
    pub kind: EntryKind,
    /// A file's content.
    pub content: Option<Bytes>,
    /// Its modified time, whatever the store's abilities say.
    pub modified: Timestamp,
    /// Its identity, whatever the store's abilities say.
    pub id: u64,
}

impl SimSnapshot {
    /// Every file's content by path. Folders, links and special files are
    /// left out: this is the "same data" view two synced sides are compared
    /// by.
    #[must_use]
    pub fn files(&self) -> BTreeMap<String, Bytes> {
        self.tree()
            .into_iter()
            .filter_map(|(path, item)| {
                item.content
                    .map(|content| (path.as_str().to_owned(), content))
            })
            .collect()
    }

    /// Everything in the tree by path, as written.
    #[must_use]
    pub fn tree(&self) -> BTreeMap<RelPath, SimItem> {
        fn visit(dir: &Dir, at: &RelPath, out: &mut BTreeMap<RelPath, SimItem>) {
            for node in dir.children.values() {
                let path = at.join_unchecked(&node.name);
                let (kind, content) = match &node.kind {
                    NodeKind::File { content, .. } => (EntryKind::File, Some(content.clone())),
                    NodeKind::Dir(_) => (EntryKind::Folder, None),
                    NodeKind::Link => (EntryKind::Link, None),
                    NodeKind::Other => (EntryKind::Other, None),
                };
                out.insert(
                    path.clone(),
                    SimItem {
                        kind,
                        content,
                        modified: node.modified,
                        id: node.id,
                    },
                );
                if let NodeKind::Dir(child) = &node.kind {
                    visit(child, &path, out);
                }
            }
        }
        let mut out = BTreeMap::new();
        visit(&self.root, &RelPath::root(), &mut out);
        out
    }

    /// The number of bytes in all files.
    #[must_use]
    pub fn used(&self) -> u64 {
        self.used
    }
}

#[derive(Clone, Debug)]
pub(super) struct Tree {
    pub(super) root: Arc<Dir>,
    pub(super) abilities: Abilities,
    /// The simulated clock, in milliseconds since 1970.
    pub(super) clock: i64,
    /// How far the clock moves at each change.
    pub(super) tick_ms: i64,
    pub(super) next_id: u64,
    /// The stable ID of the top folder itself (SPEC §6.19).
    pub(super) root_id: u64,
    pub(super) next_version: u64,
    pub(super) used: u64,
    pub(super) capacity: Option<u64>,
    pub(super) feed: Vec<FeedItem>,
    /// Feed items discarded from the front: cursors below this are stale.
    pub(super) feed_base: u64,
}

/// 2023-11-14T22:13:20Z: a fixed start, so runs are reproducible.
const CLOCK_START_MS: i64 = 1_700_000_000_000;
/// Longer than the 2-second tolerance of SPEC §3, so two changes in a row
/// are always told apart by time unless a test asks otherwise.
const DEFAULT_TICK_MS: i64 = 5_000;
const ROOT_ID: u64 = 1;

impl Tree {
    pub(super) fn new(abilities: Abilities) -> Self {
        Self {
            root: Arc::new(Dir::default()),
            abilities,
            clock: CLOCK_START_MS,
            tick_ms: DEFAULT_TICK_MS,
            next_id: ROOT_ID + 1,
            root_id: ROOT_ID,
            next_version: 1,
            used: 0,
            capacity: None,
            feed: Vec::new(),
            feed_base: 0,
        }
    }

    // ---- small helpers -------------------------------------------------

    fn has(&self, ability: Ability) -> bool {
        self.abilities.has(ability)
    }

    fn key(&self, name: &str) -> String {
        fold_name(
            name,
            self.has(Ability::CaseSensitive),
            self.has(Ability::NormalizationSensitive),
        )
    }

    fn keys(&self, path: &RelPath) -> Vec<String> {
        path.segments().map(|name| self.key(name)).collect()
    }

    fn tick(&mut self) -> Timestamp {
        self.clock += self.tick_ms;
        self.stamp(Timestamp::from_millis(self.clock))
    }

    fn stamp(&self, time: Timestamp) -> Timestamp {
        time.truncated_to(self.abilities.modified_precision_ms)
    }

    fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn fresh_version(&mut self) -> u64 {
        let version = self.next_version;
        self.next_version += 1;
        version
    }

    fn note(&mut self, item: FeedItem) {
        if self.has(Ability::ChangeFeed) {
            self.feed.push(item);
        }
    }

    fn need(&self, ability: Ability, what: &str) -> Result<()> {
        if self.has(ability) {
            Ok(())
        } else {
            Err(Error::missing_ability(what))
        }
    }

    fn writable(&self) -> Result<()> {
        if self.has(Ability::Write) {
            Ok(())
        } else {
            Err(Error::permission("this location is read-only"))
        }
    }

    // ---- looking -------------------------------------------------------

    /// The node at `path`, or `None` when nothing is there or the path
    /// reaches through something that is not a folder. Never the root.
    pub(super) fn node(&self, path: &RelPath) -> Option<&Node> {
        let mut dir: &Dir = &self.root;
        let mut found = None;
        let mut segments = path.segments().peekable();
        while let Some(name) = segments.next() {
            let node = dir.children.get(&self.key(name))?;
            if segments.peek().is_some() {
                match &node.kind {
                    NodeKind::Dir(child) => dir = child,
                    _ => return None,
                }
            }
            found = Some(node);
        }
        found
    }

    fn dir(&self, path: &RelPath) -> Result<&Dir> {
        if path.is_root() {
            return Ok(&self.root);
        }
        match self.node(path) {
            Some(Node {
                kind: NodeKind::Dir(dir),
                ..
            }) => Ok(&**dir),
            Some(_) => Err(Error::conflict("not a folder").with_reason(Reason::NotAFolder)),
            None => Err(Error::not_found_at(path)),
        }
        .map_err(|error: Error| error.or_path(path))
    }

    /// The entry a caller sees for `node` at `path`, with only the fields
    /// the abilities allow.
    pub(super) fn entry(&self, path: RelPath, node: &Node) -> Entry {
        let hidden = node.hidden || node.name.starts_with('.');
        let mut entry = match &node.kind {
            NodeKind::File {
                content,
                version,
                hash,
            } => {
                let mut entry = Entry::file(path, content.len() as u64);
                if self.has(Ability::VersionTags) {
                    entry.version = Some(Version::new(format!("v{version}")));
                }
                if self.has(Ability::ContentHash) {
                    entry.hash = hash
                        .as_ref()
                        .map(|digest| ContentHash::new(HashAlgorithm::Sha256, digest));
                }
                entry
            }
            NodeKind::Dir(_) => Entry::folder(path),
            NodeKind::Link => Entry::new(path, EntryKind::Link),
            NodeKind::Other => Entry::new(path, EntryKind::Other),
        };
        if self.has(Ability::ModifiedTimes) {
            entry.modified = Some(node.modified);
        }
        if self.has(Ability::StableIds) {
            entry.store_id = Some(StoreId::new(node.id.to_string()));
        }
        entry.hidden = hidden;
        entry.read_only = node.read_only;
        entry
    }

    pub(super) fn stat(&self, path: &RelPath) -> Result<Entry> {
        if path.is_root() {
            let mut root = Entry::folder(RelPath::root());
            if self.has(Ability::StableIds) {
                root.store_id = Some(StoreId::new(self.root_id.to_string()));
            }
            return Ok(root);
        }
        let node = self.node(path).ok_or_else(|| Error::not_found_at(path))?;
        Ok(self.entry(path.clone(), node))
    }

    pub(super) fn list(&self, path: &RelPath) -> Result<Vec<Entry>> {
        let dir = self.dir(path)?;
        Ok(dir
            .children
            .values()
            .map(|node| self.entry(path.join_unchecked(&node.name), node))
            .collect())
    }

    pub(super) fn walk(&self, path: &RelPath) -> Result<Vec<Entry>> {
        fn visit(tree: &Tree, dir: &Dir, at: &RelPath, out: &mut Vec<Entry>) {
            for node in dir.children.values() {
                let path = at.join_unchecked(&node.name);
                out.push(tree.entry(path.clone(), node));
                if let NodeKind::Dir(child) = &node.kind {
                    visit(tree, child, &path, out);
                }
            }
        }
        let dir = self.dir(path)?;
        let mut out = Vec::new();
        visit(self, dir, path, &mut out);
        Ok(out)
    }

    pub(super) fn content(&self, path: &RelPath) -> Result<Bytes> {
        match self.node(path).map(|node| &node.kind) {
            Some(NodeKind::File { content, .. }) => Ok(content.clone()),
            Some(NodeKind::Dir(_)) => {
                Err(Error::conflict("a folder has no content").with_reason(Reason::IsAFolder))
            }
            Some(NodeKind::Link) => {
                Err(Error::unsupported("links are not followed").with_reason(Reason::IsALink))
            }
            Some(NodeKind::Other) => Err(Error::unsupported("not a regular file")),
            None if path.is_root() => {
                Err(Error::conflict("a folder has no content").with_reason(Reason::IsAFolder))
            }
            None => Err(Error::not_found("no such file or folder")),
        }
        .map_err(|error| error.or_path(path))
    }

    // ---- changing ------------------------------------------------------

    /// The folder at `keys`, for changing. Every component must already be
    /// a folder.
    fn dir_mut<'a>(root: &'a mut Arc<Dir>, keys: &[String]) -> Option<&'a mut Dir> {
        let mut dir = Arc::make_mut(root);
        for key in keys {
            match dir.children.get_mut(key) {
                Some(Node {
                    kind: NodeKind::Dir(child),
                    ..
                }) => dir = Arc::make_mut(child),
                _ => return None,
            }
        }
        Some(dir)
    }

    fn internal(what: &str) -> Error {
        Error::internal(format!("simulated store: {what}"))
    }

    /// Checks that every folder on the way to `path` exists or could be
    /// created, without changing anything.
    fn check_parents(&self, path: &RelPath) -> Result<()> {
        let mut dir: Option<&Dir> = Some(&self.root);
        let mut at = RelPath::root();
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        for name in parent.segments() {
            at = at.join_unchecked(name);
            let Some(here) = dir else { break };
            match here.children.get(&self.key(name)) {
                Some(Node {
                    kind: NodeKind::Dir(child),
                    ..
                }) => dir = Some(child),
                Some(_) => {
                    return Err(Error::conflict("a parent is not a folder")
                        .with_reason(Reason::NotAFolder)
                        .with_path(&at));
                }
                None => dir = None,
            }
        }
        Ok(())
    }

    /// Creates every missing folder down to and including `path`.
    /// `check_parents` (and a check of `path` itself) must have passed.
    fn make_dirs(&mut self, path: &RelPath) -> Result<()> {
        let mut at = RelPath::root();
        let mut keys = Vec::new();
        for name in path.segments() {
            let key = self.key(name);
            let here = at.join_unchecked(name);
            let exists = Self::dir_mut(&mut self.root, &keys)
                .ok_or_else(|| Self::internal("parent vanished"))?
                .children
                .contains_key(&key);
            if !exists {
                let id = self.fresh_id();
                let modified = self.tick();
                let node = Node {
                    name: Arc::from(name),
                    id,
                    modified,
                    hidden: false,
                    read_only: false,
                    kind: NodeKind::Dir(Arc::new(Dir::default())),
                };
                Self::dir_mut(&mut self.root, &keys)
                    .ok_or_else(|| Self::internal("parent vanished"))?
                    .children
                    .insert(key.clone(), node);
                self.note(FeedItem::Upserted(here.clone()));
            }
            keys.push(key);
            at = here;
        }
        Ok(())
    }

    /// On a store without empty folders, removes `path` and each parent
    /// above it for as long as they are empty.
    fn prune(&mut self, path: Option<RelPath>) {
        if self.has(Ability::EmptyFolders) {
            return;
        }
        let mut at = path;
        while let Some(here) = at.filter(|here| !here.is_root()) {
            let empty = matches!(
                self.node(&here),
                Some(Node { kind: NodeKind::Dir(dir), .. }) if dir.children.is_empty()
            );
            if !empty {
                break;
            }
            let parent = here.parent().unwrap_or_default();
            let key = self.key(here.name());
            let keys = self.keys(&parent);
            if let Some(dir) = Self::dir_mut(&mut self.root, &keys) {
                dir.children.remove(&key);
            }
            at = Some(parent);
        }
    }

    /// Sweeps away every empty folder: used when a test switches empty
    /// folders off on a tree that has some.
    pub(super) fn prune_all(&mut self) {
        fn sweep(dir: &mut Arc<Dir>) {
            let dir = Arc::make_mut(dir);
            dir.children.retain(|_, node| match &mut node.kind {
                NodeKind::Dir(child) => {
                    sweep(child);
                    !child.children.is_empty()
                }
                _ => true,
            });
        }
        if !self.has(Ability::EmptyFolders) {
            sweep(&mut self.root);
        }
    }

    /// Rebuilds every comparison key: used when a test switches case or
    /// normalisation sensitivity on a tree that has content. Where two
    /// names now collide, the first in sort order stays (SPEC §6.5).
    pub(super) fn rekey(&mut self) {
        fn rebuild(tree: &Tree, dir: &Dir) -> (Dir, u64) {
            let mut out = Dir::default();
            let mut used = 0;
            let mut nodes: Vec<&Node> = dir.children.values().collect();
            nodes.sort_by(|a, b| a.name.cmp(&b.name));
            for node in nodes {
                let key = tree.key(&node.name);
                if out.children.contains_key(&key) {
                    continue;
                }
                let mut node = node.clone();
                if let NodeKind::Dir(child) = &node.kind {
                    let (child, below) = rebuild(tree, child);
                    used += below;
                    node.kind = NodeKind::Dir(Arc::new(child));
                } else {
                    used += node.size();
                }
                out.children.insert(key, node);
            }
            (out, used)
        }
        let (root, used) = rebuild(self, &self.root);
        self.root = Arc::new(root);
        self.used = used;
    }

    pub(super) fn recount(&mut self) {
        self.used = self.root.children.values().map(Node::total).sum();
    }

    /// Everything `write` must check before a single byte is accepted.
    pub(super) fn check_write(&self, path: &RelPath, options: &WriteOptions) -> Result<()> {
        self.writable()?;
        if path.is_root() {
            return Err(Error::conflict("the root is a folder").with_reason(Reason::IsAFolder));
        }
        if options.modified.is_some() {
            self.need(Ability::SetModified, "set a modified time")?;
        }
        self.check_parents(path)?;
        let existing = self.node(path);
        match existing {
            Some(node) if node.is_dir() => {
                return Err(Error::conflict("a folder is in the way")
                    .with_reason(Reason::IsAFolder)
                    .with_path(path));
            }
            Some(node) if node.read_only => {
                return Err(Error::permission("the file is read-only").with_path(path));
            }
            _ => {}
        }
        match &options.precondition {
            Precondition::None => {}
            Precondition::Absent => {
                self.need(Ability::WriteIfAbsent, "write only if absent")?;
                if existing.is_some() {
                    return Err(Error::conflict("something is already there")
                        .with_reason(Reason::AlreadyExists)
                        .with_path(path));
                }
            }
            Precondition::Version(wanted) => {
                self.need(Ability::WriteIfVersion, "write only if the version matches")?;
                let current = existing.and_then(|node| match &node.kind {
                    NodeKind::File { version, .. } => Some(format!("v{version}")),
                    _ => None,
                });
                if current.as_deref() != Some(wanted.as_str()) {
                    return Err(Error::conflict("the file changed underneath")
                        .with_reason(Reason::VersionMismatch)
                        .with_path(path));
                }
            }
        }
        Ok(())
    }

    /// Puts `content` at `path`, creating parents, keeping the identity of
    /// a file it replaces. No checks beyond space: callers run
    /// `check_write` first.
    pub(super) fn put(
        &mut self,
        path: &RelPath,
        content: Bytes,
        modified: Option<Timestamp>,
    ) -> Result<Entry> {
        let old_size = match self.node(path) {
            Some(node) if node.is_dir() => {
                return Err(Error::conflict("a folder is in the way")
                    .with_reason(Reason::IsAFolder)
                    .with_path(path));
            }
            Some(node) => node.size(),
            None => 0,
        };
        let new_used = self.used - old_size + content.len() as u64;
        if self.capacity.is_some_and(|capacity| new_used > capacity) {
            return Err(Error::quota("the store is full")
                .with_retryable(false)
                .with_path(path));
        }
        let parent = path.parent().unwrap_or_default();
        self.check_parents(path)?;
        self.make_dirs(&parent)?;

        let name = path.name();
        let key = self.key(name);
        let version = self.fresh_version();
        let hash = self
            .has(Ability::ContentHash)
            .then(|| Arc::from(&Sha256::digest(&content)[..]));
        let stamp = match modified {
            Some(time) => {
                // The clock still moves: something happened.
                self.tick();
                self.stamp(time)
            }
            None => self.tick(),
        };
        let new_id = self.fresh_id();
        let keys = self.keys(&parent);
        let dir = Self::dir_mut(&mut self.root, &keys)
            .ok_or_else(|| Self::internal("parent vanished"))?;
        let kind = NodeKind::File {
            content,
            version,
            hash,
        };
        match dir.children.get_mut(&key) {
            Some(node) => {
                // Replacing keeps the identity and the name as first
                // written, as overwriting a file in place does.
                node.kind = kind;
                node.modified = stamp;
            }
            None => {
                dir.children.insert(
                    key,
                    Node {
                        name: Arc::from(name),
                        id: new_id,
                        modified: stamp,
                        hidden: false,
                        read_only: false,
                        kind,
                    },
                );
            }
        }
        self.used = new_used;
        self.note(FeedItem::Upserted(path.clone()));
        self.stat(path)
    }

    pub(super) fn create_dir(&mut self, path: &RelPath) -> Result<()> {
        self.writable()?;
        if path.is_root() {
            return Ok(());
        }
        self.check_parents(path)?;
        match self.node(path) {
            Some(node) if node.is_dir() => return Ok(()),
            Some(_) => {
                return Err(Error::conflict("something that is not a folder is there")
                    .with_reason(Reason::NotAFolder)
                    .with_path(path));
            }
            None => {}
        }
        if !self.has(Ability::EmptyFolders) {
            // Folders exist only while they hold something: there is
            // nothing to create, and that is not a failure.
            return Ok(());
        }
        self.make_dirs(path)
    }

    pub(super) fn delete(&mut self, path: &RelPath) -> Result<()> {
        self.writable()?;
        if path.is_root() {
            return Err(Error::unsupported(
                "the root of a location cannot be deleted",
            ));
        }
        let node = self.node(path).ok_or_else(|| Error::not_found_at(path))?;
        if let NodeKind::Dir(dir) = &node.kind
            && !dir.children.is_empty()
        {
            return Err(Error::conflict("the folder is not empty")
                .with_reason(Reason::FolderNotEmpty)
                .with_path(path));
        }
        if node.read_only {
            return Err(Error::permission("read-only").with_path(path));
        }
        self.remove(path);
        Ok(())
    }

    /// Removes whatever is at `path`, with everything below it. No checks.
    pub(super) fn remove(&mut self, path: &RelPath) -> bool {
        let Some(parent) = path.parent() else {
            return false;
        };
        let key = self.key(path.name());
        let keys = self.keys(&parent);
        let Some(dir) = Self::dir_mut(&mut self.root, &keys) else {
            return false;
        };
        let Some(node) = dir.children.remove(&key) else {
            return false;
        };
        self.used -= node.total();
        self.note(FeedItem::Removed(path.clone(), node.id));
        self.prune(Some(parent));
        true
    }

    /// Everything `rename` and `copy` check about where they are going.
    /// Returns whether `to` names the very node at `from` (a change of
    /// case on a store that ignores case, or no change at all).
    fn check_destination(&self, from: &RelPath, to: &RelPath) -> Result<bool> {
        if to.is_root() {
            return Err(Error::conflict("the root is taken").with_reason(Reason::AlreadyExists));
        }
        self.check_parents(to)?;
        let same = self.keys(from) == self.keys(to);
        if !same && self.node(to).is_some() {
            return Err(Error::conflict("the destination already exists")
                .with_reason(Reason::AlreadyExists)
                .with_path(to));
        }
        Ok(same)
    }

    /// Whether nothing but the disk it is on stands in a rename's way.
    pub(super) fn can_go(&self, from: &RelPath, to: &RelPath) -> bool {
        let inside = {
            let (from, to) = (self.keys(from), self.keys(to));
            to.len() > from.len() && to[..from.len()] == from[..]
        };
        self.writable().is_ok()
            && self.need(Ability::Rename, "rename").is_ok()
            && !from.is_root()
            && !inside
            && self.node(from).is_some()
            && matches!(self.check_destination(from, to), Ok(false))
    }

    /// The first half of a rename: every check, and the appearance of the
    /// new name. On a store that renames in one step both halves run with
    /// nothing in between.
    pub(super) fn rename_arrive(&mut self, from: &RelPath, to: &RelPath) -> Result<()> {
        self.writable()?;
        self.need(Ability::Rename, "rename")?;
        if from.is_root() {
            return Err(Error::unsupported(
                "the root of a location cannot be renamed",
            ));
        }
        let node = self
            .node(from)
            .ok_or_else(|| Error::not_found_at(from))?
            .clone();
        let from_keys = self.keys(from);
        let to_keys = self.keys(to);
        if to_keys.len() > from_keys.len() && to_keys[..from_keys.len()] == from_keys[..] {
            return Err(Error::unsupported("a folder cannot be moved into itself").with_path(to));
        }
        let same = self.check_destination(from, to)?;
        if same && from == to {
            // Asked to rename something to exactly itself: nothing to do.
            return Ok(());
        }
        if same {
            // Only the written form of the name can differ.
            let parent = from.parent().unwrap_or_default();
            let keys = self.keys(&parent);
            let key = to_keys.last().cloned().unwrap_or_default();
            if let Some(found) =
                Self::dir_mut(&mut self.root, &keys).and_then(|dir| dir.children.get_mut(&key))
            {
                found.name = Arc::from(to.name());
            }
            return Ok(());
        }
        let to_parent = to.parent().unwrap_or_default();
        self.make_dirs(&to_parent)?;
        let mut arriving = node;
        arriving.name = Arc::from(to.name());
        let size = arriving.total();
        let keys = self.keys(&to_parent);
        let key = self.key(to.name());
        Self::dir_mut(&mut self.root, &keys)
            .ok_or_else(|| Self::internal("parent vanished"))?
            .children
            .insert(key, arriving);
        // Until the old name goes, the bytes are counted twice, as they
        // are on a store that copies and then deletes.
        self.used += size;
        Ok(())
    }

    /// The second half of a rename: the old name goes.
    pub(super) fn rename_depart(&mut self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if self.keys(from) != self.keys(to) {
            let parent = from.parent().unwrap_or_default();
            let keys = self.keys(&parent);
            let key = self.key(from.name());
            let removed =
                Self::dir_mut(&mut self.root, &keys).and_then(|dir| dir.children.remove(&key));
            if let Some(node) = removed {
                self.used -= node.total();
                self.note(FeedItem::Removed(from.clone(), node.id));
            }
            self.prune(Some(parent));
        }
        self.tick();
        self.note(FeedItem::Upserted(to.clone()));
        self.stat(to)
    }

    pub(super) fn copy(&mut self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.writable()?;
        self.need(Ability::Copy, "copy inside the store")?;
        let node = match self.node(from) {
            Some(node) => node.clone(),
            None if from.is_root() => {
                return Err(
                    Error::conflict("a folder cannot be copied").with_reason(Reason::IsAFolder)
                );
            }
            None => return Err(Error::not_found_at(from)),
        };
        let content = match &node.kind {
            NodeKind::File { content, .. } => content.clone(),
            NodeKind::Dir(_) => {
                return Err(Error::conflict("a folder cannot be copied")
                    .with_reason(Reason::IsAFolder)
                    .with_path(from));
            }
            _ => return Err(Error::unsupported("only files can be copied").with_path(from)),
        };
        if self.check_destination(from, to)? {
            return Err(Error::conflict("the destination already exists")
                .with_reason(Reason::AlreadyExists)
                .with_path(to));
        }
        // A copy carries the source's time where the store can set one;
        // elsewhere it is a new file made now.
        let modified = self.has(Ability::SetModified).then_some(node.modified);
        self.put(to, content, modified)
    }

    pub(super) fn set_modified(&mut self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.writable()?;
        self.need(Ability::SetModified, "set a modified time")?;
        if path.is_root() {
            return Err(Error::unsupported("the root has no modified time to set"));
        }
        let stamp = self.stamp(time);
        let parent = path.parent().unwrap_or_default();
        let key = self.key(path.name());
        let keys = self.keys(&parent);
        let node = Self::dir_mut(&mut self.root, &keys)
            .and_then(|dir| dir.children.get_mut(&key))
            .ok_or_else(|| Error::not_found_at(path))?;
        node.modified = stamp;
        self.note(FeedItem::Upserted(path.clone()));
        self.stat(path)
    }

    /// Changes a node in place, for the test-side setters.
    pub(super) fn edit(&mut self, path: &RelPath, change: impl FnOnce(&mut Node)) -> bool {
        let Some(parent) = path.parent() else {
            return false;
        };
        let key = self.key(path.name());
        let keys = self.keys(&parent);
        match Self::dir_mut(&mut self.root, &keys).and_then(|dir| dir.children.get_mut(&key)) {
            Some(node) => {
                change(node);
                // An edit from outside is a change like any other: a
                // store with a feed reports it.
                self.note(FeedItem::Upserted(path.clone()));
                true
            }
            None => false,
        }
    }

    /// Plants a link or a special file, creating parents.
    pub(super) fn plant(&mut self, path: &RelPath, kind: NodeKind) -> Result<()> {
        let Some(parent) = path.parent() else {
            return Err(Error::conflict("the root is a folder"));
        };
        self.check_parents(path)?;
        self.make_dirs(&parent)?;
        self.remove(path);
        self.make_dirs(&parent)?;
        let id = self.fresh_id();
        let modified = self.tick();
        let node = Node {
            name: Arc::from(path.name()),
            id,
            modified,
            hidden: false,
            read_only: false,
            kind,
        };
        let keys = self.keys(&parent);
        let key = self.key(path.name());
        Self::dir_mut(&mut self.root, &keys)
            .ok_or_else(|| Self::internal("parent vanished"))?
            .children
            .insert(key, node);
        self.note(FeedItem::Upserted(path.clone()));
        Ok(())
    }
}

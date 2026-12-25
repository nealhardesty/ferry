//! What a store can do (ARCHITECTURE §6.3) and which names it can hold
//! (SPEC §6.5).

use std::fmt;

use crate::error::NameViolation;
use crate::path::RelPath;

/// One thing a store may or may not be able to do.
///
/// **The engine chooses its method from these flags and never from a
/// store's name** (ARCHITECTURE §6.3). Each flag is a claim the conformance
/// suite checks against real behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Ability {
    /// The location accepts writes at all. Off for a read-only share.
    Write,
    /// Entries carry a modified time.
    ModifiedTimes,
    /// `set_modified` works, and `write` honours the time it is asked to
    /// set.
    SetModified,
    /// File entries carry a version tag that changes with the content.
    VersionTags,
    /// File entries carry a content hash the store produced without reading
    /// the file.
    ContentHash,
    /// Entries carry an identity that survives renames.
    StableIds,
    /// `rename` works.
    Rename,
    /// `rename` happens in one step: a reader sees the old name or the new,
    /// never both and never neither. Off where the backend renames by
    /// copying and deleting (S3).
    AtomicRename,
    /// `copy` works, inside the store, without downloading.
    Copy,
    /// `changes` works.
    ChangeFeed,
    /// A folder can exist with nothing in it. Where this is off, folders
    /// exist only while they hold something, and an absent folder is never
    /// read as a deletion (SPEC §6.3).
    EmptyFolders,
    /// `a` and `A` are different names. Where this is off the store keeps
    /// the case it was given but matches names without it.
    CaseSensitive,
    /// A name in composed and in decomposed Unicode form are different
    /// names. Either way Ferry treats them as one path (SPEC §6.5).
    NormalizationSensitive,
    /// A write appears only when complete. Where this is off a reader can
    /// see a partial file and a failed write can leave one, so the engine
    /// writes to a temporary name and renames (SPEC §6.6).
    AtomicWrites,
    /// `write` honours [`Precondition::Absent`](crate::Precondition::Absent).
    WriteIfAbsent,
    /// `write` honours
    /// [`Precondition::Version`](crate::Precondition::Version).
    WriteIfVersion,
    /// `read` honours a byte range without fetching the whole file.
    RangeReads,
    /// `usage` reports numbers.
    Usage,
}

impl Ability {
    /// Every ability, in a stable order.
    pub const ALL: [Self; 18] = [
        Self::Write,
        Self::ModifiedTimes,
        Self::SetModified,
        Self::VersionTags,
        Self::ContentHash,
        Self::StableIds,
        Self::Rename,
        Self::AtomicRename,
        Self::Copy,
        Self::ChangeFeed,
        Self::EmptyFolders,
        Self::CaseSensitive,
        Self::NormalizationSensitive,
        Self::AtomicWrites,
        Self::WriteIfAbsent,
        Self::WriteIfVersion,
        Self::RangeReads,
        Self::Usage,
    ];

    /// A stable name for the ability, as stored with a probed location and
    /// shown in diagnostics.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::ModifiedTimes => "modified_times",
            Self::SetModified => "set_modified",
            Self::VersionTags => "version_tags",
            Self::ContentHash => "content_hash",
            Self::StableIds => "stable_ids",
            Self::Rename => "rename",
            Self::AtomicRename => "atomic_rename",
            Self::Copy => "copy",
            Self::ChangeFeed => "change_feed",
            Self::EmptyFolders => "empty_folders",
            Self::CaseSensitive => "case_sensitive",
            Self::NormalizationSensitive => "normalization_sensitive",
            Self::AtomicWrites => "atomic_writes",
            Self::WriteIfAbsent => "write_if_absent",
            Self::WriteIfVersion => "write_if_version",
            Self::RangeReads => "range_reads",
            Self::Usage => "usage",
        }
    }

    /// The ability with this stable name.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ability| ability.code() == code)
    }

    const fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

impl fmt::Display for Ability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// Everything a store declares about itself (ARCHITECTURE §6.3): a set of
/// [`Ability`] flags, how fine its modified times are, and which names it
/// can hold.
///
/// A backend returns what it *believes* from
/// [`Store::abilities`](crate::Store::abilities); [`Store::probe`](crate::Store::probe)
/// returns what was *observed* on this server or
/// volume. The observed set is what Ferry stores with the location.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Abilities {
    flags: u32,
    /// The step, in milliseconds, of the modified times the store keeps:
    /// 1 for a store that keeps milliseconds or finer, 1000 for whole
    /// seconds, 2000 for FAT. Meaningless without
    /// [`Ability::ModifiedTimes`].
    pub modified_precision_ms: u32,
    /// Which names the store can hold.
    pub names: NameRules,
    /// The store's listings may leave out entries that are there: a vault
    /// unlocked to skip what it cannot read (SPEC §10.4). Not something a
    /// backend declares and not kept with a location: it is how this
    /// handle was opened. An entry left out of a listing looks deleted, so
    /// a sync does not run through such a store (SPEC §6.9).
    pub partial_listings: bool,
    /// The store keeps pictures of some of its files and
    /// [`Store::thumbnail`](crate::Store::thumbnail) can fetch one
    /// (SPEC §9.6): Google Drive. Where this is off the call answers
    /// `None` for every file and is not worth making.
    ///
    /// A field and not an [`Ability`]: the flags are claims the probe and
    /// the conformance suite test by doing, and whether a store *will*
    /// have a picture of a file cannot be tested from outside (Drive
    /// makes them in its own time, for the types it chooses). Not kept
    /// with a location, for the same reason as
    /// [`partial_listings`](Self::partial_listings): it is what the live
    /// store says. Off for anything read *through* another store
    /// ([`intersect`](Self::intersect)), which is what keeps a vault from
    /// ever offering the pictures of the store under it.
    pub thumbnails: bool,
}

impl Abilities {
    /// A store that can do nothing optional: read-only, no times, no
    /// rename, case-blind. The safe starting point for a new backend, which
    /// then turns on what it has.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            flags: 0,
            modified_precision_ms: 1,
            names: NameRules::unrestricted(),
            partial_listings: false,
            thumbnails: false,
        }
    }

    /// A store that can do everything. The simulated store's default.
    #[must_use]
    pub const fn all() -> Self {
        let mut flags = 0;
        let mut i = 0;
        while i < Ability::ALL.len() {
            flags |= Ability::ALL[i].bit();
            i += 1;
        }
        Self {
            flags,
            modified_precision_ms: 1,
            names: NameRules::unrestricted(),
            partial_listings: false,
            thumbnails: false,
        }
    }

    /// Whether the store has `ability`.
    #[must_use]
    pub const fn has(&self, ability: Ability) -> bool {
        self.flags & ability.bit() != 0
    }

    /// Turns one ability on or off.
    pub const fn set(&mut self, ability: Ability, on: bool) {
        if on {
            self.flags |= ability.bit();
        } else {
            self.flags &= !ability.bit();
        }
    }

    /// This set with `ability` on.
    #[must_use]
    pub const fn with(mut self, ability: Ability) -> Self {
        self.set(ability, true);
        self
    }

    /// This set with `ability` off.
    #[must_use]
    pub const fn without(mut self, ability: Ability) -> Self {
        self.set(ability, false);
        self
    }

    /// This set with a different modified-time step.
    #[must_use]
    pub const fn with_modified_precision_ms(mut self, step: u32) -> Self {
        self.modified_precision_ms = step;
        self
    }

    /// This set with different name rules.
    #[must_use]
    pub const fn with_names(mut self, names: NameRules) -> Self {
        self.names = names;
        self
    }

    /// This set, saying whether its listings may leave entries out
    /// ([`partial_listings`](Self::partial_listings)).
    #[must_use]
    pub const fn with_partial_listings(mut self, partial: bool) -> Self {
        self.partial_listings = partial;
        self
    }

    /// This set, saying whether the store keeps pictures of its files
    /// ([`thumbnails`](Self::thumbnails)).
    #[must_use]
    pub const fn with_thumbnails(mut self, thumbnails: bool) -> Self {
        self.thumbnails = thumbnails;
        self
    }

    /// This set with every ability that cannot stand alone switched off
    /// where the one it rests on is missing:
    ///
    /// * [`Ability::SetModified`] needs [`Ability::ModifiedTimes`]: a time
    ///   that can be set but never seen is no use;
    /// * [`Ability::WriteIfVersion`] needs [`Ability::VersionTags`];
    /// * [`Ability::AtomicRename`] needs [`Ability::Rename`].
    ///
    /// A backend's declaration must already be coherent; the conformance
    /// suite checks.
    #[must_use]
    pub const fn coherent(mut self) -> Self {
        if !self.has(Ability::ModifiedTimes) {
            self.set(Ability::SetModified, false);
        }
        if !self.has(Ability::VersionTags) {
            self.set(Ability::WriteIfVersion, false);
        }
        if !self.has(Ability::Rename) {
            self.set(Ability::AtomicRename, false);
        }
        self
    }

    /// Whether no ability is declared without the one it rests on
    /// ([`coherent`](Self::coherent)).
    #[must_use]
    pub fn is_coherent(&self) -> bool {
        self.coherent() == *self
    }

    /// The abilities that are on, in [`Ability::ALL`] order.
    pub fn iter(&self) -> impl Iterator<Item = Ability> + '_ {
        Ability::ALL
            .into_iter()
            .filter(|ability| self.has(*ability))
    }

    /// The abilities `self` and `other` both have, with the coarser time
    /// step and the stricter name rules: what can be relied on when data
    /// passes through both, as it does for a vault over another location.
    /// Listings are partial if either's are. Neither's own pictures
    /// ([`thumbnails`](Self::thumbnails)) survive: a store's picture of a
    /// file is not a picture of what another layer made of that file.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self {
            flags: self.flags & other.flags,
            modified_precision_ms: self.modified_precision_ms.max(other.modified_precision_ms),
            names: self.names.intersect(&other.names),
            partial_listings: self.partial_listings || other.partial_listings,
            thumbnails: false,
        }
    }
}

impl Default for Abilities {
    fn default() -> Self {
        Self::none()
    }
}

impl fmt::Debug for Abilities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Abilities")
            .field("flags", &self.iter().map(Ability::code).collect::<Vec<_>>())
            .field("modified_precision_ms", &self.modified_precision_ms)
            .field("names", &self.names)
            .field("partial_listings", &self.partial_listings)
            .field("thumbnails", &self.thumbnails)
            .finish()
    }
}

/// Which names a store can hold (SPEC §6.5).
///
/// **Ferry never rewrites a name to make it fit.** A name that breaks a rule
/// is refused with a [`NameViolation`], and the engine skips the file and
/// reports it once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct NameRules {
    /// Refuse `\ / : * ? " < > |`.
    pub forbid_reserved_characters: bool,
    /// Refuse control characters (U+0000 to U+001F, and U+007F).
    pub forbid_control_characters: bool,
    /// Refuse a name ending in a dot or a space.
    pub forbid_trailing_dot_or_space: bool,
    /// Refuse the reserved Windows device names: `CON`, `PRN`, `AUX`,
    /// `NUL`, `COM1` to `COM9` and `LPT1` to `LPT9`, with or without an
    /// extension, in any case.
    pub forbid_reserved_names: bool,
    /// The longest name, in UTF-8 bytes. Zero means no limit.
    pub max_name_bytes: u32,
    /// The longest name, in UTF-16 code units. Zero means no limit.
    pub max_name_utf16: u32,
    /// The longest path below the location root, in UTF-8 bytes. Zero
    /// means no limit.
    pub max_path_bytes: u32,
}

impl NameRules {
    /// No rule at all beyond what makes a [`RelPath`].
    #[must_use]
    pub const fn unrestricted() -> Self {
        Self {
            forbid_reserved_characters: false,
            forbid_control_characters: false,
            forbid_trailing_dot_or_space: false,
            forbid_reserved_names: false,
            max_name_bytes: 0,
            max_name_utf16: 0,
            max_path_bytes: 0,
        }
    }

    /// A Unix file system: any name of up to 255 bytes.
    #[must_use]
    pub const fn posix() -> Self {
        Self {
            max_name_bytes: 255,
            ..Self::unrestricted()
        }
    }

    /// The full table of SPEC §6.5: what a Windows file server holds, and
    /// so what is safe on SMB shares and on anything a Windows machine will
    /// later read. Names of up to 255 UTF-16 units.
    #[must_use]
    pub const fn portable() -> Self {
        Self {
            forbid_reserved_characters: true,
            forbid_control_characters: true,
            forbid_trailing_dot_or_space: true,
            forbid_reserved_names: true,
            max_name_bytes: 0,
            max_name_utf16: 255,
            max_path_bytes: 0,
        }
    }

    /// Object stores: keys of up to 1024 bytes, any characters.
    #[must_use]
    pub const fn object_key() -> Self {
        Self {
            max_path_bytes: 1024,
            ..Self::unrestricted()
        }
    }

    /// These rules with a different path limit.
    #[must_use]
    pub const fn with_max_path_bytes(mut self, max: u32) -> Self {
        self.max_path_bytes = max;
        self
    }

    /// These rules with a different name limit in bytes.
    #[must_use]
    pub const fn with_max_name_bytes(mut self, max: u32) -> Self {
        self.max_name_bytes = max;
        self
    }

    /// The rules that satisfy both `self` and `other`.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        fn tighter(a: u32, b: u32) -> u32 {
            match (a, b) {
                (0, n) | (n, 0) => n,
                (a, b) => a.min(b),
            }
        }
        Self {
            forbid_reserved_characters: self.forbid_reserved_characters
                || other.forbid_reserved_characters,
            forbid_control_characters: self.forbid_control_characters
                || other.forbid_control_characters,
            forbid_trailing_dot_or_space: self.forbid_trailing_dot_or_space
                || other.forbid_trailing_dot_or_space,
            forbid_reserved_names: self.forbid_reserved_names || other.forbid_reserved_names,
            max_name_bytes: tighter(self.max_name_bytes, other.max_name_bytes),
            max_name_utf16: tighter(self.max_name_utf16, other.max_name_utf16),
            max_path_bytes: tighter(self.max_path_bytes, other.max_path_bytes),
        }
    }

    /// Checks one name.
    ///
    /// # Errors
    ///
    /// The first rule the name breaks.
    pub fn check_name(&self, name: &str) -> Result<(), NameViolation> {
        if self.forbid_control_characters && name.chars().any(char::is_control) {
            return Err(NameViolation::ControlCharacter);
        }
        if self.forbid_reserved_characters
            && name
                .chars()
                .any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return Err(NameViolation::ForbiddenCharacter);
        }
        if self.forbid_trailing_dot_or_space {
            if name.ends_with('.') {
                return Err(NameViolation::TrailingDot);
            }
            if name.ends_with(' ') {
                return Err(NameViolation::TrailingSpace);
            }
        }
        if self.forbid_reserved_names && is_reserved_windows_name(name) {
            return Err(NameViolation::ReservedName);
        }
        if self.max_name_bytes != 0 && name.len() > self.max_name_bytes as usize {
            return Err(NameViolation::NameTooLong);
        }
        if self.max_name_utf16 != 0 && name.encode_utf16().count() > self.max_name_utf16 as usize {
            return Err(NameViolation::NameTooLong);
        }
        Ok(())
    }

    /// Checks every name in a path, and the path's length.
    ///
    /// # Errors
    ///
    /// The first rule the path breaks.
    pub fn check_path(&self, path: &RelPath) -> Result<(), NameViolation> {
        for name in path.segments() {
            self.check_name(name)?;
        }
        if self.max_path_bytes != 0 && path.as_str().len() > self.max_path_bytes as usize {
            return Err(NameViolation::PathTooLong);
        }
        Ok(())
    }
}

impl Default for NameRules {
    fn default() -> Self {
        Self::unrestricted()
    }
}

/// Whether Windows reserves `name` for a device. The part before the first
/// dot decides, ignoring case and trailing spaces: `con`, `CON.txt` and
/// `Con .tar.gz` are all reserved; `CONSOLE` and `COM10` are not.
fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let mut chars = upper.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    if prefix != "COM" && prefix != "LPT" {
        return false;
    }
    // One digit 1 to 9, or one of the superscript digits Windows also
    // reserves.
    matches!(
        (chars.next(), chars.next()),
        (Some('1'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::HashSet;

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn flags_switch_one_by_one() {
        let mut abilities = Abilities::none();
        for ability in Ability::ALL {
            assert!(!abilities.has(ability));
            abilities.set(ability, true);
            assert!(abilities.has(ability));
            assert_eq!(abilities.iter().count(), 1, "{ability}");
            abilities.set(ability, false);
        }
        assert_eq!(abilities, Abilities::none());
        let all = Abilities::all();
        assert_eq!(all.iter().count(), Ability::ALL.len());
        assert!(!all.without(Ability::Rename).has(Ability::Rename));
        assert!(Abilities::none().with(Ability::Copy).has(Ability::Copy));
    }

    #[test]
    fn ability_codes_are_unique_and_round_trip() {
        let codes: HashSet<_> = Ability::ALL.iter().map(|a| a.code()).collect();
        assert_eq!(codes.len(), Ability::ALL.len());
        for ability in Ability::ALL {
            assert_eq!(Ability::from_code(ability.code()), Some(ability));
        }
    }

    #[test]
    fn intersection_keeps_only_what_both_have() {
        let a = Abilities::all()
            .with_modified_precision_ms(1)
            .with_names(NameRules::posix());
        let b = Abilities::none()
            .with(Ability::Write)
            .with(Ability::Rename)
            .with_modified_precision_ms(2_000)
            .with_names(NameRules::portable());
        let both = a.intersect(&b);
        assert_eq!(
            both.iter().collect::<Vec<_>>(),
            vec![Ability::Write, Ability::Rename]
        );
        assert_eq!(both.modified_precision_ms, 2_000);
        assert!(both.names.forbid_reserved_characters);
        assert_eq!(both.names.max_name_bytes, 255);
        assert_eq!(both.names.max_name_utf16, 255);
    }

    #[test]
    fn the_portable_rules_are_the_table_in_the_specification() {
        let rules = NameRules::portable();
        // SPEC §6.5, first row, character by character.
        for c in ['\\', '/', ':', '*', '?', '"', '<', '>', '|'] {
            assert_eq!(
                rules.check_name(&format!("a{c}b")),
                Err(NameViolation::ForbiddenCharacter),
                "{c}"
            );
        }
        for c in ['\u{0}', '\u{1}', '\t', '\n', '\u{1f}', '\u{7f}'] {
            assert_eq!(
                rules.check_name(&format!("a{c}b")),
                Err(NameViolation::ControlCharacter),
                "{c:?}"
            );
        }
        assert_eq!(rules.check_name("notes."), Err(NameViolation::TrailingDot));
        assert_eq!(
            rules.check_name("notes "),
            Err(NameViolation::TrailingSpace)
        );
        for reserved in [
            "CON",
            "con",
            "Con.txt",
            "PRN",
            "AUX",
            "NUL",
            "nul.tar.gz",
            "COM1",
            "com9",
            "LPT1",
            "lpt9.log",
            "COM\u{b9}",
            "AUX .txt",
        ] {
            assert_eq!(
                rules.check_name(reserved),
                Err(NameViolation::ReservedName),
                "{reserved}"
            );
        }
        for fine in [
            "CONSOLE",
            "COM10",
            "COM0",
            "LPT",
            "com",
            "a.CON",
            "nulls",
            ".hidden",
            "a b",
            "a.b.c",
            "caf\u{e9}",
            "\u{1f600}",
            " leading",
            "..a",
        ] {
            assert_eq!(rules.check_name(fine), Ok(()), "{fine}");
        }
        assert_eq!(rules.check_name(&"x".repeat(255)), Ok(()));
        assert_eq!(
            rules.check_name(&"x".repeat(256)),
            Err(NameViolation::NameTooLong)
        );
        // 255 UTF-16 units, not bytes: 255 two-byte letters fit.
        assert_eq!(rules.check_name(&"\u{e9}".repeat(255)), Ok(()));
        // An astral character is two units.
        assert_eq!(
            rules.check_name(&"\u{1f600}".repeat(128)),
            Err(NameViolation::NameTooLong)
        );
    }

    #[test]
    fn posix_rules_limit_only_length() {
        let rules = NameRules::posix();
        for fine in ["a:b", "CON", "trailing.", "trailing ", "a\\b", "tab\there"] {
            assert_eq!(rules.check_name(fine), Ok(()), "{fine}");
        }
        assert_eq!(rules.check_name(&"\u{e9}".repeat(127)), Ok(()));
        assert_eq!(
            rules.check_name(&"\u{e9}".repeat(128)),
            Err(NameViolation::NameTooLong)
        );
    }

    #[test]
    fn a_path_is_checked_name_by_name_and_as_a_whole() {
        let rules = NameRules::portable().with_max_path_bytes(10);
        assert_eq!(rules.check_path(&RelPath::root()), Ok(()));
        assert_eq!(rules.check_path(&RelPath::new("ok/fine").unwrap()), Ok(()));
        assert_eq!(
            rules.check_path(&RelPath::new("ok/bad:name").unwrap()),
            Err(NameViolation::ForbiddenCharacter)
        );
        assert_eq!(
            rules.check_path(&RelPath::new("aaaa/bbbb/cc").unwrap()),
            Err(NameViolation::PathTooLong)
        );
        assert_eq!(
            NameRules::object_key().check_path(&RelPath::new("x".repeat(1025)).unwrap()),
            Err(NameViolation::PathTooLong)
        );
    }

    proptest! {
        #[test]
        fn unrestricted_rules_accept_every_path(name in "[^/\0]{1,40}") {
            prop_assume!(name != "." && name != "..");
            prop_assert_eq!(NameRules::unrestricted().check_name(&name), Ok(()));
        }

        #[test]
        fn what_portable_accepts_is_safe(name in "\\PC{1,40}") {
            if NameRules::portable().check_name(&name).is_ok() {
                prop_assert!(!name.ends_with('.') && !name.ends_with(' '));
                prop_assert!(!name.chars().any(|c| "\\/:*?\"<>|".contains(c) || c.is_control()));
                // Stricter rules never accept what looser ones refuse.
                prop_assert_eq!(NameRules::unrestricted().check_name(&name), Ok(()));
            }
        }

        #[test]
        fn intersecting_never_loosens(name in "\\PC{1,40}") {
            let both = NameRules::portable().intersect(&NameRules::posix());
            if both.check_name(&name).is_ok() {
                prop_assert_eq!(NameRules::portable().check_name(&name), Ok(()));
                prop_assert_eq!(NameRules::posix().check_name(&name), Ok(()));
            }
        }
    }
}

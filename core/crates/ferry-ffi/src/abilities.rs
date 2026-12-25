//! What a location can do, as the apps see it and as the database keeps it
//! (ARCHITECTURE §6.3).
//!
//! `ferry-store` has the abilities as flags; the apps want a list they can
//! show, and the `location` table wants JSON. Both forms are made here.
//! The JSON form is this crate's to define (ARCHITECTURE §8: "JSON columns
//! belong to the crate that reads them"): the stable codes of
//! [`ferry_store::Ability`], the time step, and the name rules.

use ferry_store::{Abilities, Ability, NameRules};
use serde::{Deserialize, Serialize};

/// One thing a store may or may not be able to do (ARCHITECTURE §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum StoreAbility {
    /// The location accepts writes at all.
    Write,
    /// Entries carry a modified time.
    ModifiedTimes,
    /// A file's modified time can be set.
    SetModified,
    /// Files carry a tag that changes with their content.
    VersionTags,
    /// Files carry a content hash the store made without reading them.
    ContentHash,
    /// Entries carry an identity that survives renames.
    StableIds,
    /// Renaming works.
    Rename,
    /// A rename happens in one step.
    AtomicRename,
    /// Copying inside the store works, without downloading.
    Copy,
    /// The store can say what changed since last time.
    ChangeFeed,
    /// A folder can exist with nothing in it.
    EmptyFolders,
    /// `a` and `A` are different names.
    CaseSensitive,
    /// The two Unicode forms of a name are different names.
    NormalizationSensitive,
    /// A write appears only when complete.
    AtomicWrites,
    /// A write can be refused when something is already there.
    WriteIfAbsent,
    /// A write can be refused when the file changed underneath.
    WriteIfVersion,
    /// Part of a file can be read without fetching all of it.
    RangeReads,
    /// The store reports space used and free.
    Usage,
}

const PAIRS: [(StoreAbility, Ability); 18] = [
    (StoreAbility::Write, Ability::Write),
    (StoreAbility::ModifiedTimes, Ability::ModifiedTimes),
    (StoreAbility::SetModified, Ability::SetModified),
    (StoreAbility::VersionTags, Ability::VersionTags),
    (StoreAbility::ContentHash, Ability::ContentHash),
    (StoreAbility::StableIds, Ability::StableIds),
    (StoreAbility::Rename, Ability::Rename),
    (StoreAbility::AtomicRename, Ability::AtomicRename),
    (StoreAbility::Copy, Ability::Copy),
    (StoreAbility::ChangeFeed, Ability::ChangeFeed),
    (StoreAbility::EmptyFolders, Ability::EmptyFolders),
    (StoreAbility::CaseSensitive, Ability::CaseSensitive),
    (
        StoreAbility::NormalizationSensitive,
        Ability::NormalizationSensitive,
    ),
    (StoreAbility::AtomicWrites, Ability::AtomicWrites),
    (StoreAbility::WriteIfAbsent, Ability::WriteIfAbsent),
    (StoreAbility::WriteIfVersion, Ability::WriteIfVersion),
    (StoreAbility::RangeReads, Ability::RangeReads),
    (StoreAbility::Usage, Ability::Usage),
];

impl StoreAbility {
    pub(crate) fn from_store(ability: Ability) -> Option<Self> {
        PAIRS
            .iter()
            .find(|(_, theirs)| *theirs == ability)
            .map(|(ours, _)| *ours)
    }
}

/// Which names a location can hold (SPEC §6.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NameLimits {
    /// `\ / : * ? " < > |` are refused.
    pub forbid_reserved_characters: bool,
    /// Control characters are refused.
    pub forbid_control_characters: bool,
    /// A name ending in a dot or a space is refused.
    pub forbid_trailing_dot_or_space: bool,
    /// The reserved Windows device names are refused.
    pub forbid_reserved_names: bool,
    /// The longest name in UTF-8 bytes. Zero: no limit.
    pub max_name_bytes: u32,
    /// The longest name in UTF-16 code units. Zero: no limit.
    pub max_name_utf16: u32,
    /// The longest path below the root in UTF-8 bytes. Zero: no limit.
    pub max_path_bytes: u32,
}

impl From<NameRules> for NameLimits {
    fn from(rules: NameRules) -> Self {
        Self {
            forbid_reserved_characters: rules.forbid_reserved_characters,
            forbid_control_characters: rules.forbid_control_characters,
            forbid_trailing_dot_or_space: rules.forbid_trailing_dot_or_space,
            forbid_reserved_names: rules.forbid_reserved_names,
            max_name_bytes: rules.max_name_bytes,
            max_name_utf16: rules.max_name_utf16,
            max_path_bytes: rules.max_path_bytes,
        }
    }
}

impl NameLimits {
    fn to_rules(self) -> NameRules {
        // `NameRules` is non-exhaustive: start from the loosest and set
        // what this build knows about.
        let mut rules = NameRules::unrestricted();
        rules.forbid_reserved_characters = self.forbid_reserved_characters;
        rules.forbid_control_characters = self.forbid_control_characters;
        rules.forbid_trailing_dot_or_space = self.forbid_trailing_dot_or_space;
        rules.forbid_reserved_names = self.forbid_reserved_names;
        rules.max_name_bytes = self.max_name_bytes;
        rules.max_name_utf16 = self.max_name_utf16;
        rules.max_path_bytes = self.max_path_bytes;
        rules
    }
}

/// What a location can do, as found by its last probe, or as its backend
/// declares when it has not been probed (ARCHITECTURE §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct LocationAbilities {
    /// Everything it can do. What is not listed, it cannot.
    pub abilities: Vec<StoreAbility>,
    /// The step of the modified times it keeps, in milliseconds: 1, 1000
    /// for whole seconds, 2000 for FAT.
    pub modified_precision_ms: u32,
    /// Which names it can hold.
    pub names: NameLimits,
}

impl From<Abilities> for LocationAbilities {
    fn from(abilities: Abilities) -> Self {
        Self {
            abilities: abilities
                .iter()
                .filter_map(StoreAbility::from_store)
                .collect(),
            modified_precision_ms: abilities.modified_precision_ms,
            names: abilities.names.into(),
        }
    }
}

#[uniffi::export]
impl LocationAbilities {
    /// Whether the location can do this.
    #[must_use]
    pub fn has(&self, ability: StoreAbility) -> bool {
        self.abilities.contains(&ability)
    }

    /// Whether files can be written, renamed and deleted here.
    #[must_use]
    pub fn is_writable(&self) -> bool {
        self.has(StoreAbility::Write)
    }
}

/// The form the `location.abilities` column holds.
#[derive(Serialize, Deserialize)]
struct Stored {
    abilities: Vec<String>,
    modified_precision_ms: u32,
    names: NameLimits,
}

/// Abilities as the JSON kept with a location.
pub(crate) fn to_json(abilities: &Abilities) -> serde_json::Value {
    let stored = Stored {
        abilities: abilities.iter().map(|a| a.code().to_owned()).collect(),
        modified_precision_ms: abilities.modified_precision_ms,
        names: abilities.names.into(),
    };
    serde_json::to_value(stored).unwrap_or(serde_json::Value::Null)
}

/// The abilities kept with a location, or `None` when the JSON is not in a
/// form this build wrote. A code this build does not know is left out: an
/// ability nobody here can use is not one.
pub(crate) fn from_json(value: &serde_json::Value) -> Option<Abilities> {
    let stored: Stored = serde_json::from_value(value.clone()).ok()?;
    let mut abilities = Abilities::none()
        .with_modified_precision_ms(stored.modified_precision_ms.max(1))
        .with_names(stored.names.to_rules());
    for code in &stored.abilities {
        if let Some(ability) = Ability::from_code(code) {
            abilities.set(ability, true);
        }
    }
    Some(abilities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_storage_ability_has_a_boundary_name() {
        for ability in Ability::ALL {
            assert!(
                StoreAbility::from_store(ability).is_some(),
                "{ability:?} has no StoreAbility"
            );
        }
        assert_eq!(PAIRS.len(), Ability::ALL.len());
    }

    #[test]
    fn abilities_survive_the_database() {
        let original = Abilities::none()
            .with(Ability::Write)
            .with(Ability::Rename)
            .with(Ability::RangeReads)
            .with_modified_precision_ms(2000)
            .with_names(NameRules::portable());
        let json = to_json(&original);
        assert_eq!(from_json(&json), Some(original));
        assert_eq!(json["abilities"][0], "write");
    }

    #[test]
    fn json_from_elsewhere_is_not_believed() {
        assert_eq!(from_json(&serde_json::json!({"write": true})), None);
        assert_eq!(from_json(&serde_json::Value::Null), None);
    }

    #[test]
    fn an_unknown_code_is_left_out() {
        let mut json = to_json(&Abilities::none().with(Ability::Write));
        json["abilities"]
            .as_array_mut()
            .unwrap()
            .push("teleport".into());
        let read = from_json(&json).unwrap();
        assert!(read.has(Ability::Write));
        assert_eq!(read.iter().count(), 1);
    }

    #[test]
    fn the_record_answers_questions() {
        let record: LocationAbilities = Abilities::none().with(Ability::Write).into();
        assert!(record.is_writable());
        assert!(!record.has(StoreAbility::Rename));
    }
}

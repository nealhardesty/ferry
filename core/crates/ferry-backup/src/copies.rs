//! What a copy is called, and which old copies go.
//!
//! `ferry-backup-anns-iphone-3fa9c1-20270101-091500.json`, and with
//! `.age` behind it when it is encrypted. The name says whose it is and
//! sorts by time; it has only letters, digits and `-`, so that every store
//! takes it. The six digits tell this installation from another device of
//! the same name that keeps its copies in the same folder: neither ever
//! removes one of the other's.

/// A moment as the person's clock shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    /// The year.
    pub year: i64,
    /// The month, 1 to 12.
    pub month: u32,
    /// The day, 1 to 31.
    pub day: u32,
    /// The hour, 0 to 23.
    pub hour: u32,
    /// The minute.
    pub minute: u32,
    /// The second.
    pub second: u32,
}

/// The longest a device's name may be in the name of a file.
const MAX_DEVICE: usize = 40;

fn plain(name: &str) -> String {
    let mut out = String::new();
    for letter in name.chars() {
        if letter.is_ascii_alphanumeric() {
            out.push(letter.to_ascii_lowercase());
        } else if !matches!(letter, '\'' | '\u{2019}') && !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= MAX_DEVICE {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "device".to_owned()
    } else {
        out.to_owned()
    }
}

/// The name of a copy made now. `mark` tells this installation from
/// another; its first six letters are used.
#[must_use]
pub fn file_name(device: Option<&str>, mark: &str, at: Stamp, encrypted: bool) -> String {
    format!(
        "ferry-backup-{}-{}-{:04}{:02}{:02}-{:02}{:02}{:02}.json{}",
        plain(device.unwrap_or_default()),
        short(mark),
        at.year.clamp(0, 9999),
        at.month,
        at.day,
        at.hour,
        at.minute,
        at.second,
        if encrypted { ".age" } else { "" }
    )
}

fn short(mark: &str) -> String {
    mark.chars()
        .filter(char::is_ascii_alphanumeric)
        .take(6)
        .collect()
}

/// The moment in the name, if it is a copy of this installation's. The
/// device may have been renamed since, so its name is not looked at.
fn moment<'a>(name: &'a str, mark: &str) -> Option<&'a str> {
    let rest = name.strip_prefix("ferry-backup-")?;
    let rest = rest.strip_suffix(".age").unwrap_or(rest);
    let rest = rest.strip_suffix(".json")?;
    // From the end: -MARK-YYYYMMDD-HHMMSS.
    let at = rest.len().checked_sub(15)?;
    let (before, moment) = (rest.get(..at)?, rest.get(at..)?);
    let digits = moment.bytes().enumerate().all(|(index, byte)| {
        if index == 8 {
            byte == b'-'
        } else {
            byte.is_ascii_digit()
        }
    });
    let mine = before
        .strip_suffix('-')?
        .strip_suffix(&short(mark))?
        .ends_with('-');
    (digits && mine).then_some(moment)
}

/// Of the names in the folder of the copies, those to remove so that the
/// newest `keep` of this installation stay. Every other file, and every
/// copy of another device, is left alone. At least one always stays.
#[must_use]
pub fn old_copies(names: &[String], mark: &str, keep: usize) -> Vec<String> {
    if short(mark).len() < 6 {
        return Vec::new();
    }
    let mut mine: Vec<(&str, &String)> = names
        .iter()
        .filter_map(|name| Some((moment(name, mark)?, name)))
        .collect();
    mine.sort_unstable_by(|a, b| b.cmp(a));
    mine.into_iter()
        .skip(keep.max(1))
        .map(|(_, name)| name.clone())
        .collect()
}

//! Changing a setup file without touching what is not changed: comments,
//! order and blank lines stay (SPEC §28.4).

use std::collections::BTreeMap;

use toml_edit::{Array, DocumentMut, Item, Key, RawString, Table, TableLike, Value as Toml};

use crate::place::Home;
use crate::read::{Mistake, names_secret, read};
use crate::setup::{Kind, Setting, Setup, Value};

/// What a file that `ferry` begins has at its top.
const BEGINNING: &str = "\
# Ferry's setup. Change it here, or with 'ferry' commands: they keep your
# comments and your order. No password or key belongs in it.

version = 1
";

/// One change to the file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Edit {
    /// A new table, with these lines.
    Add(Kind, String, Vec<Setting>),
    /// A table that goes, with its own comments.
    Remove(Kind, String),
    /// A table's name.
    Rename(Kind, String, String),
    /// A line of a table; `None` takes it out.
    Set(Kind, String, &'static str, Option<Value>),
}

/// What makes `before` into `after`. `renamed` are the old names of what has
/// a new one.
pub(crate) fn difference(
    before: &Setup,
    after: &Setup,
    renamed: &BTreeMap<(Kind, String), String>,
    home: &Home,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    for kind in Kind::ALL {
        for name in before.names(kind) {
            let has_gone = !after.has(kind, name)
                && !renamed
                    .iter()
                    .any(|((of, _), old)| *of == kind && old == name);
            if has_gone {
                edits.push(Edit::Remove(kind, name.clone()));
            }
        }
        for name in after.names(kind) {
            let new = after.settings(kind, name, home);
            let old_name = renamed.get(&(kind, name.clone())).unwrap_or(name);
            if !before.has(kind, old_name) {
                edits.push(Edit::Add(kind, name.clone(), new));
                continue;
            }
            if old_name != name {
                edits.push(Edit::Rename(kind, old_name.clone(), name.clone()));
            }
            let old = before.settings(kind, old_name, home);
            for setting in &new {
                let was = old.iter().find(|was| was.key == setting.key);
                if was.and_then(Setting::written) != setting.written() {
                    edits.push(Edit::Set(
                        kind,
                        name.clone(),
                        setting.key,
                        setting.written().cloned(),
                    ));
                }
            }
            for gone in old.iter().filter(|was| {
                was.written().is_some() && !new.iter().any(|setting| setting.key == was.key)
            }) {
                edits.push(Edit::Set(kind, name.clone(), gone.key, None));
            }
        }
    }
    edits
}

/// Why a change could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotWritten {
    /// The file has mistakes.
    Mistakes(Vec<Mistake>),
    /// It would not have said what was meant.
    Unclear,
}

/// The text with the changes made. The result is read again, and given back
/// only if it says what was meant.
pub(crate) fn change(text: &str, edits: &[Edit], home: &Home) -> Result<String, NotWritten> {
    let text = if text.trim().is_empty() {
        BEGINNING
    } else {
        text
    };
    let before = read(text, home).map_err(NotWritten::Mistakes)?;
    // Every line ends one way while it is changed.
    let mut document: DocumentMut = text
        .replace("\r\n", "\n")
        .parse()
        .map_err(|_| NotWritten::Unclear)?;
    for edit in edits {
        make(&mut document, edit);
    }
    let written = like(text, document.to_string());
    let after = read(&written, home).map_err(|_| NotWritten::Unclear)?;
    if says(&before, &after, edits, home) {
        Ok(written)
    } else {
        Err(NotWritten::Unclear)
    }
}

/// The line ends and the mark at the start of a file are as they were.
fn like(before: &str, after: String) -> String {
    let after = match before.find('\n') {
        Some(end) if before[..end].ends_with('\r') => after.replace('\n', "\r\n"),
        _ => after,
    };
    if before.starts_with('\u{feff}') {
        format!("\u{feff}{after}")
    } else {
        after
    }
}

/// Whether `after` is `before` with the edits made, and nothing else.
fn says(before: &Setup, after: &Setup, edits: &[Edit], home: &Home) -> bool {
    type Lines = BTreeMap<&'static str, Value>;
    let all = |setup: &Setup| -> BTreeMap<(Kind, String), Lines> {
        Kind::ALL
            .iter()
            .flat_map(|kind| {
                setup
                    .names(*kind)
                    .into_iter()
                    .map(|name| (*kind, name.clone()))
            })
            .map(|(kind, name)| {
                let lines = setup.settings(kind, &name, home);
                let lines = lines
                    .iter()
                    .filter_map(|line| Some((line.key, line.written()?.clone())))
                    .collect();
                ((kind, name), lines)
            })
            .collect()
    };
    let mut wanted = all(before);
    for edit in edits {
        match edit {
            Edit::Add(kind, name, lines) => {
                let lines = lines
                    .iter()
                    .filter_map(|line| Some((line.key, line.written()?.clone())))
                    .collect();
                wanted.insert((*kind, name.clone()), lines);
            }
            Edit::Remove(kind, name) => {
                wanted.remove(&(*kind, name.clone()));
            }
            Edit::Rename(kind, old, new) => {
                if let Some(lines) = wanted.remove(&(*kind, old.clone())) {
                    wanted.insert((*kind, new.clone()), lines);
                }
                if is_place(*kind) {
                    for ((of, _), lines) in &mut wanted {
                        if *of == Kind::Connection {
                            continue;
                        }
                        for key in PLACES {
                            match lines.get_mut(key) {
                                Some(Value::Text(text)) => {
                                    if let Some(now) = called(text, old, new) {
                                        *text = now;
                                    }
                                }
                                Some(Value::List(list)) => {
                                    for text in list {
                                        if let Some(now) = called(text, old, new) {
                                            *text = now;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            Edit::Set(kind, name, key, value) => {
                let Some(lines) = wanted.get_mut(&(*kind, name.clone())) else {
                    return false;
                };
                match value {
                    Some(value) => lines.insert(key, value.clone()),
                    None => lines.remove(key),
                };
            }
        }
    }
    wanted == all(after) && before.keep_wsl_running == after.keep_wsl_running
}

fn make(document: &mut DocumentMut, edit: &Edit) {
    match edit {
        Edit::Add(kind, name, lines) => {
            let mut table = Table::new();
            for line in lines {
                if let Some(value) = line.written() {
                    table.insert(line.key, Item::Value(toml(value)));
                }
            }
            // A blank line before it, as between the others.
            table.decor_mut().set_prefix("\n");
            let parent = document.entry(kind.word()).or_insert_with(|| {
                let mut parent = Table::new();
                parent.set_implicit(true);
                Item::Table(parent)
            });
            if let Some(inline) = parent.as_inline_table_mut() {
                inline.insert(name, Toml::InlineTable(table.into_inline_table()));
            } else if let Some(parent) = parent.as_table_mut() {
                parent.insert(name, Item::Table(table));
            }
        }
        Edit::Remove(kind, name) => {
            let Some(parent) = tables(document, *kind) else {
                return;
            };
            let gone = parent.remove(name);
            let empty = parent.is_empty();
            if let Some(Item::Table(gone)) = gone {
                keep_comments(document, &gone);
            }
            if empty {
                document.remove(kind.word());
            }
        }
        Edit::Rename(kind, old, new) => {
            if let Some(parent) = tables(document, *kind)
                && let Some(item) = parent.remove(old)
            {
                // Its place in the file goes with it.
                parent.insert(new, item);
            }
            follow_name(document, *kind, old, new);
        }
        Edit::Set(kind, name, key, value) => {
            let Some(table) = tables(document, *kind)
                .and_then(|parent| parent.get_mut(name))
                .and_then(Item::as_table_like_mut)
            else {
                return;
            };
            set_line(table, key, value.as_ref());
        }
    }
}

/// Puts a value into a line of a table, or takes the line out.
fn set_line(table: &mut dyn TableLike, key: &str, value: Option<&Value>) {
    match (value, table.get_mut(key)) {
        (None, _) => {
            table.remove(key);
        }
        (Some(Value::List(list)), Some(Item::Value(Toml::Array(array)))) => {
            set_list(array, list);
        }
        (Some(value), Some(Item::Value(old))) => {
            let decor = old.decor().clone();
            *old = toml(value);
            *old.decor_mut() = decor;
        }
        (Some(value), _) => {
            table.insert(key, Item::Value(toml(value)));
        }
    }
}

/// A file with lines put into one entry, which is made when it is not
/// there.
pub(crate) struct Put {
    /// The whole file.
    pub text: String,
    /// The entry as it stands in it.
    pub lines: Vec<String>,
}

/// Puts lines into the entry `name`. Whether the file is right afterwards
/// is for the caller to ask: here is only made sure that no other entry has
/// changed. `None` as a value takes a line out.
pub(crate) fn put(
    text: &str,
    kind: Kind,
    name: &str,
    lines: &[(String, Option<Value>)],
    home: &Home,
) -> Result<Put, NotWritten> {
    let text = if text.trim().is_empty() {
        BEGINNING
    } else {
        text
    };
    let before = read(text, home).map_err(NotWritten::Mistakes)?;
    let mut document: DocumentMut = text
        .replace("\r\n", "\n")
        .parse()
        .map_err(|_| NotWritten::Unclear)?;
    if !before.has(kind, name) {
        make(&mut document, &Edit::Add(kind, name.to_owned(), Vec::new()));
    }
    let Some(table) = tables(&mut document, kind)
        .and_then(|parent| parent.get_mut(name))
        .and_then(Item::as_table_like_mut)
    else {
        return Err(NotWritten::Unclear);
    };
    for (key, value) in lines {
        set_line(table, key, value.as_ref());
    }
    let mut shown = vec![format!("[{}.{}]", kind.word(), Key::new(name))];
    shown.extend(table.iter().filter_map(|(key, item)| {
        if names_secret(key) {
            // It was typed where it does not belong; it is not said again.
            return Some(format!("{} = (not shown)", Key::new(key)));
        }
        let value = item.as_value()?.clone().decorated("", "");
        Some(format!("{} = {value}", Key::new(key)))
    }));
    let text = like(text, document.to_string());
    if let Ok(after) = read(&text, home) {
        let others = |setup: &Setup| -> Vec<(Kind, String, Vec<Setting>)> {
            Kind::ALL
                .iter()
                .flat_map(|kind| setup.names(*kind).into_iter().map(|name| (*kind, name)))
                .filter(|(of, has)| (*of, has.as_str()) != (kind, name))
                .map(|(kind, name)| (kind, name.clone(), setup.settings(kind, name, home)))
                .collect()
        };
        if others(&before) != others(&after) {
            return Err(NotWritten::Unclear);
        }
    }
    Ok(Put { text, lines: shown })
}

/// The keys that hold a folder.
const PLACES: [&str; 3] = ["folders", "folder", "in"];

/// Whether folders are written with the name of one of these.
fn is_place(kind: Kind) -> bool {
    matches!(kind, Kind::Connection | Kind::Location | Kind::Vault)
}

/// The folder `text` when what was called `old` is called `new`.
fn called(text: &str, old: &str, new: &str) -> Option<String> {
    let path = text.strip_prefix(old)?.strip_prefix(':')?;
    Some(format!("{new}:{path}"))
}

/// Every folder written with an old name gets the new one, in tables too
/// that nothing else changes.
fn follow_name(document: &mut DocumentMut, kind: Kind, old: &str, new: &str) {
    if !is_place(kind) {
        return;
    }
    let rename = |value: &mut Toml| {
        if let Some(now) = value.as_str().and_then(|text| called(text, old, new)) {
            let decor = value.decor().clone();
            *value = Toml::from(now);
            *value.decor_mut() = decor;
        }
    };
    for kind in Kind::ALL {
        let Some(parent) = tables(document, kind) else {
            continue;
        };
        for (_, item) in parent.iter_mut() {
            let Some(table) = item.as_table_like_mut() else {
                continue;
            };
            // `folder` of a connection is a path on its computer.
            for key in PLACES.iter().filter(|_| kind != Kind::Connection) {
                match table.get_mut(key) {
                    Some(Item::Value(Toml::Array(array))) => array.iter_mut().for_each(rename),
                    Some(Item::Value(value)) => rename(value),
                    _ => {}
                }
            }
        }
    }
}

fn tables(document: &mut DocumentMut, kind: Kind) -> Option<&mut dyn TableLike> {
    document.get_mut(kind.word())?.as_table_like_mut()
}

fn toml(value: &Value) -> Toml {
    match value {
        Value::Text(text) => Toml::from(text.as_str()),
        Value::Switch(on) => Toml::from(*on),
        Value::Number(number) => Toml::from(*number),
        Value::List(list) => Toml::Array(list.iter().map(String::as_str).collect()),
    }
}

/// Changes the entries of a list that are different, and leaves the others
/// with their comments.
fn set_list(array: &mut Array, list: &[String]) {
    let text = |array: &Array, at: usize| array.get(at).and_then(Toml::as_str).map(str::to_owned);
    for (at, wanted) in list.iter().enumerate() {
        // What stands here and is not wanted from here on goes.
        while text(array, at).is_some_and(|has| !list[at..].contains(&has)) {
            let more = array.len() > list.len();
            if !more {
                break;
            }
            remove_entry(array, at);
        }
        match text(array, at) {
            Some(has) if has == *wanted => {}
            Some(has) if list[at..].contains(&has) => {
                let before = indent(array, at);
                let mut value = Toml::from(wanted.as_str());
                value.decor_mut().set_prefix(match (&before, at) {
                    (Some(indent), _) => indent.as_str(),
                    (None, 0) => "",
                    (None, _) => " ",
                });
                if let Some(next) = array.get_mut(at)
                    && at == 0
                    && before.is_none()
                {
                    next.decor_mut().set_prefix(" ");
                }
                array.insert_formatted(at, value);
            }
            Some(_) => {
                array.replace(at, wanted.as_str());
            }
            None => match at.checked_sub(1).and_then(|last| indent(array, last)) {
                Some(indent) => {
                    let mut value = Toml::from(wanted.as_str());
                    value.decor_mut().set_prefix(indent);
                    array.push_formatted(value);
                }
                None => array.push(wanted.as_str()),
            },
        }
    }
    while array.len() > list.len() {
        remove_entry(array, array.len() - 1);
    }
    // Entries that were given twice can end up in another order: then it is
    // written anew.
    if !array
        .iter()
        .map(Toml::as_str)
        .eq(list.iter().map(|text| Some(text.as_str())))
    {
        array.clear();
        array.extend(list.iter().map(String::as_str));
    }
}

/// The line break and the spaces before an entry, in a list with a line for
/// each.
fn indent(array: &Array, at: usize) -> Option<String> {
    let prefix = array.get(at)?.decor().prefix()?.as_str()?;
    Some(prefix[prefix.rfind('\n')?..].to_owned())
}

/// Takes an entry out. What stands between it and the one before it, a
/// comment beside that one, stays.
fn remove_entry(array: &mut Array, at: usize) {
    let gone = array.remove(at);
    let kept = gone
        .decor()
        .prefix()
        .and_then(RawString::as_str)
        .and_then(|prefix| prefix.rsplit_once('\n'))
        .map(|(kept, _)| kept.to_owned())
        .filter(|kept| !kept.trim().is_empty());
    let Some(kept) = kept else {
        return;
    };
    // A comment ends with its line.
    let joined = |own: &str| {
        if own.contains('\n') {
            format!("{kept}{own}")
        } else {
            format!("{kept}\n{own}")
        }
    };
    if let Some(next) = array.get_mut(at) {
        let own = next.decor().prefix().and_then(RawString::as_str);
        let own = joined(own.unwrap_or_default());
        next.decor_mut().set_prefix(own);
    } else {
        let own = joined(array.trailing().as_str().unwrap_or_default());
        array.set_trailing(own);
    }
}

/// The comments before a table that has gone stay, all but those directly
/// above it, which were about it.
fn keep_comments(document: &mut DocumentMut, gone: &Table) {
    let Some(prefix) = gone.decor().prefix().and_then(RawString::as_str) else {
        return;
    };
    let Some((kept, _)) = prefix.rsplit_once("\n\n") else {
        return;
    };
    if kept.trim().is_empty() {
        return;
    }
    let kept = format!("{kept}\n");
    let after = gone.position();
    let mut next: Option<(isize, &mut Table)> = None;
    for (_, item) in document.iter_mut() {
        let Some(parent) = item.as_table_mut() else {
            continue;
        };
        for (_, item) in parent.iter_mut() {
            if let Some(table) = item.as_table_mut()
                && let Some(position) = table.position()
                && Some(position) > after
                && next.as_ref().is_none_or(|(nearest, _)| position < *nearest)
            {
                next = Some((position, table));
            }
        }
    }
    match next {
        Some((_, table)) => {
            let own = table
                .decor()
                .prefix()
                .and_then(RawString::as_str)
                .unwrap_or_default()
                .to_owned();
            table.decor_mut().set_prefix(format!("{kept}{own}"));
        }
        None => {
            let own = document.trailing().as_str().unwrap_or_default().to_owned();
            document.set_trailing(format!("{kept}{own}"));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

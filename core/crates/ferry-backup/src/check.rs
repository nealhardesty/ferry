//! What must be true of a file before anything in it is used: its lists
//! and texts have a length that makes sense, and what refers to something
//! refers to something that is there, and not to itself by a detour.
//!
//! Whether a single item can be used (a schedule that makes no sense, a
//! connection without an address) is `ferry-ffi`'s to say, item by item:
//! one that cannot does not take the others with it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::{FORMAT, KIND, Setup};

/// The most items in one list.
pub const MAX_ITEMS: usize = 10_000;
/// The longest name, in characters.
pub const MAX_NAME: usize = 255;
/// The longest path, filter or other text, in bytes. A secret too: an SSH
/// key is the longest there is.
pub const MAX_TEXT: usize = 64 * 1024;

/// The longest setup file of a computer, in bytes.
const MAX_SETUP_FILE: usize = 1024 * 1024;

type Checked = Result<(), String>;

/// Collects where in the file something is, for the error.
struct At<'a> {
    list: &'a str,
    index: usize,
}

impl At<'_> {
    fn no(&self, what: &str) -> Checked {
        Err(format!("{}[{}]: {what}", self.list, self.index))
    }

    fn name(&self, name: &str) -> Checked {
        if name.chars().count() > MAX_NAME {
            return self.no("its name is too long");
        }
        if name.chars().any(char::is_control) {
            return self.no("its name has a control character");
        }
        Ok(())
    }

    fn text(&self, text: &str) -> Checked {
        if text.len() > MAX_TEXT {
            return self.no("a text in it is too long");
        }
        if text.contains('\0') {
            return self.no("a text in it has a null character");
        }
        Ok(())
    }

    fn maybe(&self, text: Option<&str>) -> Checked {
        text.map_or(Ok(()), |text| self.text(text))
    }

    fn value(&self, value: &Value) -> Checked {
        if value_len(value) > MAX_TEXT {
            return self.no("a value in it is too long");
        }
        Ok(())
    }

    /// A path inside a location: relative, and without a way out.
    fn path(&self, path: &str) -> Checked {
        self.text(path)?;
        if path.is_empty() {
            return Ok(());
        }
        if path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return self.no("its path is not one inside a folder");
        }
        Ok(())
    }

    fn refers(&self, to: u32, known: &BTreeSet<u32>, what: &str) -> Checked {
        if known.contains(&to) {
            Ok(())
        } else {
            self.no(&format!("it names {what} {to}, which is not in the file"))
        }
    }
}

/// How long a value is, roughly, in bytes. Reading stopped at a depth of
/// 128 already, so this ends.
fn value_len(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => 8,
        Value::String(text) => text.len(),
        Value::Array(list) => list.iter().map(value_len).sum::<usize>() + list.len(),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| key.len() + value_len(value))
            .sum(),
    }
}

/// The numbers of a list, each once.
fn ids(list: &'static str, ids: impl Iterator<Item = u32>) -> Result<BTreeSet<u32>, String> {
    let mut known = BTreeSet::new();
    for (index, id) in ids.enumerate() {
        if !known.insert(id) {
            return Err(format!("{list}[{index}]: the number {id} is used twice"));
        }
    }
    Ok(known)
}

fn each<T>(
    list: &'static str,
    items: &[T],
    mut check: impl FnMut(&At<'_>, &T) -> Checked,
) -> Checked {
    if items.len() > MAX_ITEMS {
        return Err(format!("{list}: more than {MAX_ITEMS} items"));
    }
    for (index, item) in items.iter().enumerate() {
        check(&At { list, index }, item)?;
    }
    Ok(())
}

pub(crate) fn check(setup: &Setup) -> Checked {
    if let Some(text) = &setup.setup_file
        && (text.len() > MAX_SETUP_FILE || text.contains('\0'))
    {
        return Err("setup_file: it is too long or no text".to_owned());
    }
    if setup.ferry != KIND || setup.format == 0 || setup.format > FORMAT {
        return Err("its kind or format".to_owned());
    }
    let head = At {
        list: "made_by",
        index: 0,
    };
    head.name(&setup.made_by.version)?;
    head.name(setup.made_by.device_name.as_deref().unwrap_or_default())?;
    each(
        "will_be_asked_for",
        &setup.will_be_asked_for,
        |at, asked| at.name(&asked.name),
    )?;
    let clients: Vec<_> = setup.google_client_ids.iter().collect();
    each("google_client_ids", &clients, |at, (kind, id)| {
        at.name(kind)?;
        at.name(id)
    })?;
    let settings: Vec<_> = setup.settings.iter().collect();
    each("settings", &settings, |at, (key, value)| {
        at.name(key)?;
        at.value(value)
    })?;

    let accounts = ids("accounts", setup.accounts.iter().map(|item| item.id))?;
    let connections = ids("connections", setup.connections.iter().map(|item| item.id))?;
    let locations = ids("locations", setup.locations.iter().map(|item| item.id))?;
    let vaults = ids("vaults", setup.vaults.iter().map(|item| item.id))?;
    ids("syncs", setup.syncs.iter().map(|item| item.id))?;

    each("accounts", &setup.accounts, |at, account| {
        at.name(&account.name)?;
        at.name(account.login.as_deref().unwrap_or_default())?;
        at.name(account.commit_email.as_deref().unwrap_or_default())?;
        if account.scopes.len() > 100 {
            return at.no("too many scopes");
        }
        account.scopes.iter().try_for_each(|scope| at.text(scope))?;
        at.maybe(account.token.as_ref().map(crate::Secret::expose))?;
        at.maybe(account.client.as_ref().map(crate::Secret::expose))
    })?;
    each("connections", &setup.connections, |at, connection| {
        at.name(&connection.name)?;
        at.value(&connection.settings)?;
        at.maybe(connection.secret.as_ref().map(crate::Secret::expose))?;
        connection
            .account
            .map_or(Ok(()), |id| at.refers(id, &accounts, "account"))
    })?;
    each("locations", &setup.locations, |at, location| {
        at.name(&location.name)?;
        at.path(location.path.as_deref().unwrap_or_default())?;
        at.path(location.parent_path.as_deref().unwrap_or_default())?;
        at.maybe(location.was.as_deref())?;
        at.name(location.origin.as_deref().unwrap_or_default())?;
        if location.parent.is_some() != location.parent_path.is_some() {
            return at.no("a folder of another location needs both that and its path there");
        }
        let fits = match location.kind.as_str() {
            "device" => location.connection.is_none() && location.vault.is_none(),
            "remote" => location.connection.is_some() && location.vault.is_none(),
            "vault" => location.connection.is_none() && location.vault.is_some(),
            _ => return at.no("a kind of location that is not known"),
        };
        if !fits {
            return at.no("its kind does not go with what it is on");
        }
        for (id, known, what) in [
            (location.connection, &connections, "connection"),
            (location.vault, &vaults, "vault"),
            (location.parent, &locations, "location"),
        ] {
            if let Some(id) = id {
                at.refers(id, known, what)?;
            }
        }
        Ok(())
    })?;
    each("vaults", &setup.vaults, |at, vault| {
        at.name(&vault.name)?;
        at.maybe(vault.password.as_ref().map(crate::Secret::expose))?;
        at.refers(vault.location, &locations, "location")
    })?;
    no_circle(setup)?;
    each("syncs", &setup.syncs, |at, sync| {
        at.name(&sync.name)?;
        at.text(&sync.filter)?;
        at.value(&sync.triggers)?;
        at.value(sync.conditions.as_ref().unwrap_or(&Value::Null))?;
        at.refers(sync.hub, &locations, "location")?;
        let mut own = BTreeSet::new();
        for target in &sync.targets {
            at.refers(target.location, &locations, "location")?;
            if target.location == sync.hub || !own.insert(target.location) {
                return at.no("a folder is in it twice");
            }
        }
        if own.is_empty() {
            return at.no("it has no second folder");
        }
        if sync.exclusions.len() > MAX_ITEMS {
            return at.no("too much is left out of it");
        }
        for exclusion in &sync.exclusions {
            at.path(&exclusion.path)?;
            if let Some(target) = exclusion.target {
                at.refers(target, &own, "its target")?;
            }
        }
        Ok(())
    })?;
    each("favorites", &setup.favorites, |at, favorite| {
        at.name(&favorite.name)?;
        at.path(&favorite.path)?;
        at.refers(favorite.location, &locations, "location")
    })?;
    each("shares", &setup.shares, |at, share| {
        at.name(&share.name)?;
        at.path(&share.path)?;
        at.maybe(share.secret.as_ref().map(crate::Secret::expose))?;
        at.refers(share.location, &locations, "location")
    })?;
    each("repositories", &setup.repositories, |at, repository| {
        at.name(&repository.name)?;
        at.text(&repository.address)?;
        at.name(&repository.branch)?;
        at.name(repository.user_name.as_deref().unwrap_or_default())?;
        at.maybe(repository.pinned_certificate.as_deref())?;
        at.maybe(repository.token.as_ref().map(crate::Secret::expose))?;
        repository
            .account
            .map_or(Ok(()), |id| at.refers(id, &accounts, "account"))
    })
}

/// A vault is in a location, which may be the inside of another vault, and
/// so on down to a folder or a server. A file could claim a circle.
fn no_circle(setup: &Setup) -> Checked {
    let vaults: BTreeMap<u32, u32> = setup
        .vaults
        .iter()
        .map(|vault| (vault.id, vault.location))
        .collect();
    // Each location rests on at most two others: where its vault is, and
    // the one it is a folder of.
    let rests_on: BTreeMap<u32, [Option<u32>; 2]> = setup
        .locations
        .iter()
        .map(|location| {
            let below = location.vault.and_then(|vault| vaults.get(&vault).copied());
            (location.id, [below, location.parent])
        })
        .collect();
    // Take away, again and again, what rests on nothing that is left.
    let mut waiting: BTreeMap<u32, usize> = BTreeMap::new();
    let mut above: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (id, below) in &rests_on {
        waiting.insert(*id, below.iter().flatten().count());
        for under in below.iter().flatten() {
            above.entry(*under).or_default().push(*id);
        }
    }
    let mut free: Vec<u32> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut settled = 0;
    while let Some(id) = free.pop() {
        settled += 1;
        for user in above.get(&id).into_iter().flatten() {
            if let Some(count) = waiting.get_mut(user) {
                *count -= 1;
                if *count == 0 {
                    free.push(*user);
                }
            }
        }
    }
    if settled == rests_on.len() {
        Ok(())
    } else {
        Err("locations: some are inside themselves".to_owned())
    }
}

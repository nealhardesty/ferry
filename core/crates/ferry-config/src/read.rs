//! Reading a setup file, and saying what is wrong with one: the line, the
//! column and what would be right (SPEC §28.4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use ferry_ffi::{
    ConflictRule, ConnectionSettings, DriveSettings, S3Settings, SmbSettings, SmbSignIn,
    SshSettings, SshSignIn, SshTerminal, SyncMode, SyncTrigger, WebDavSettings,
};
use serde::{Deserialize, Serialize};
use toml_edit::{Document, Item, TableLike};

use crate::place::{Home, Place, name_problem};
use crate::setup::{
    CONFLICTS, Connection, Kind, MODES, Repository, Setup, Sync, Vault, holds_secret, trigger_of,
    usual_repository_when,
};

/// The form of the file this version reads and writes.
pub(crate) const VERSION: i64 = 1;

/// Something in the file that is not right.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Mistake {
    /// The line, from 1. 0: the file as a whole.
    pub line: usize,
    /// The column, from 1, in letters.
    pub column: usize,
    /// What is wrong and what would be right, in words.
    pub what: String,
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.what)
        } else {
            write!(
                f,
                "line {}, column {}: {}",
                self.line, self.column, self.what
            )
        }
    }
}

/// `; did you mean "…"?` when one of `known` is close.
pub(crate) fn nearest<'a>(word: &str, known: impl Iterator<Item = &'a str>) -> String {
    let word = word.to_lowercase();
    known
        .map(|known| (steps(&word, &known.to_lowercase()), known))
        .min()
        .filter(|(steps, known)| *steps <= 2 && *steps < known.chars().count())
        .map_or_else(String::new, |(_, known)| {
            format!("; did you mean \"{known}\"?")
        })
}

/// How many letters have to change to make one word the other.
fn steps(one: &str, two: &str) -> usize {
    let two: Vec<char> = two.chars().collect();
    let mut row: Vec<usize> = (0..=two.len()).collect();
    for (i, a) in one.chars().enumerate() {
        let mut diagonal = i;
        row[0] = i + 1;
        for (j, b) in two.iter().enumerate() {
            let change = diagonal + usize::from(a != *b);
            diagonal = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[two.len()]
}

/// Words that are the name of a secret, whole or as a part of a key.
const SECRETS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "pass",
    "secret",
    "token",
    "private_key",
    "identity",
];

pub(crate) fn names_secret(key: &str) -> bool {
    let key = key.to_lowercase().replace('-', "_");
    SECRETS
        .iter()
        .any(|word| key == *word || (*word != "pass" && *word != "identity" && key.contains(word)))
}

struct Reader<'a> {
    text: &'a str,
    home: &'a Home,
    names: BTreeSet<String>,
    /// What each of those names is of.
    kinds: BTreeMap<String, Kind>,
    mistakes: Vec<Mistake>,
}

/// One table being read: each key that is asked for is known, and what is
/// left at the end is not.
struct Fields<'a> {
    kind: Kind,
    name: &'a str,
    table: &'a dyn TableLike,
    /// Where the table begins, for what is missing from it.
    at: Option<Range<usize>>,
    known: Vec<&'static str>,
}

/// Reads a setup file.
///
/// # Errors
///
/// Every mistake in it, in the order they stand.
pub fn read(text: &str, home: &Home) -> Result<Setup, Vec<Mistake>> {
    let mut reader = Reader {
        text,
        home,
        names: BTreeSet::new(),
        kinds: BTreeMap::new(),
        mistakes: Vec::new(),
    };
    let setup = reader.file();
    if reader.mistakes.is_empty() {
        Ok(setup)
    } else {
        reader.mistakes.sort();
        reader.mistakes.dedup();
        Err(reader.mistakes)
    }
}

impl<'a> Reader<'a> {
    fn place_of(&self, at: Option<Range<usize>>) -> (usize, usize) {
        let Some(at) = at else { return (0, 0) };
        let before = self.text.get(..at.start).unwrap_or(self.text);
        let line = before.matches('\n').count() + 1;
        let start = before.rfind('\n').map_or(0, |end| end + 1);
        (line, before[start..].chars().count() + 1)
    }

    fn wrong(&mut self, at: Option<Range<usize>>, what: impl Into<String>) {
        let (line, column) = self.place_of(at);
        self.mistakes.push(Mistake {
            line,
            column,
            what: what.into(),
        });
    }

    fn file(&mut self) -> Setup {
        let mut setup = Setup::default();
        let document = match Document::parse(self.text) {
            Ok(document) => document,
            Err(error) => {
                self.wrong(
                    error.span().or(Some(0..0)),
                    format!("this is not written the way TOML is: {}", error.message()),
                );
                return setup;
            }
        };
        let root = document.as_table();
        for kind in [Kind::Connection, Kind::Location, Kind::Vault] {
            if let Some(tables) = root.get(kind.word()).and_then(Item::as_table_like) {
                for (name, _) in tables.iter() {
                    self.names.insert(name.to_owned());
                    self.kinds.insert(name.to_owned(), kind);
                }
            }
        }
        for (key, item) in root.iter() {
            let at = item
                .span()
                .or_else(|| root.key(key).and_then(toml_edit::Key::span));
            match key {
                "version" => match item.as_integer() {
                    Some(VERSION) => {}
                    Some(newer) if newer > VERSION => self.wrong(
                        at,
                        format!(
                            "version {newer} is from a newer ferry than this one, which reads \
                             version {VERSION}: update ferry"
                        ),
                    ),
                    _ => self.wrong(at, format!("write version = {VERSION}")),
                },
                "keep_wsl_running" => match item.as_bool() {
                    Some(on) => setup.keep_wsl_running = Some(on),
                    None => self.wrong(at, "keep_wsl_running is true or false"),
                },
                _ => match Kind::ALL.iter().find(|kind| kind.word() == key) {
                    Some(kind) => self.tables(*kind, item, at, &mut setup),
                    None => {
                        let words = Kind::ALL.iter().map(|kind| kind.word());
                        let near = nearest(key, words.chain(["version", "keep_wsl_running"]));
                        let at = root.key(key).and_then(toml_edit::Key::span).or(at);
                        self.wrong(
                            at,
                            if names_secret(key) {
                                self.no_secret(None)
                            } else {
                                format!("\"{key}\" is nothing ferry knows{near}")
                            },
                        );
                    }
                },
            }
        }
        setup
    }

    fn no_secret(&self, of: Option<(Kind, &str)>) -> String {
        let command = match of {
            Some((Kind::Vault, name)) => {
                format!(
                    "write unlock = \"stored\" here, and give 'ferry vault unlock \"{name}\" --keep'"
                )
            }
            Some((Kind::Repository, name)) => {
                format!("give 'ferry repo set \"{name}\" --user NAME'")
            }
            Some((_, name)) => format!("give 'ferry secrets ask \"{name}\"'"),
            None => "give 'ferry secrets ask'".to_owned(),
        };
        format!(
            "no password, key or token belongs in this file. Take it out, and to store it where \
             secrets are kept, {command}"
        )
    }

    fn tables(&mut self, kind: Kind, item: &Item, at: Option<Range<usize>>, setup: &mut Setup) {
        let word = kind.word();
        let Some(tables) = item.as_table_like() else {
            self.wrong(
                at,
                format!("{word} is a table for each {word}: [{word}.NAME]"),
            );
            return;
        };
        for (name, item) in tables.iter() {
            let key = tables.key(name).and_then(toml_edit::Key::span);
            let at = item.span().or_else(|| key.clone()).or_else(|| at.clone());
            let Some(table) = item.as_table_like() else {
                // `[sync]` with a key of a sync in it, or a secret there.
                self.wrong(
                    key.or(at),
                    if names_secret(name) {
                        self.no_secret(None)
                    } else {
                        format!("a {word} has a name: [{word}.NAME]")
                    },
                );
                continue;
            };
            if let Some(problem) = name_problem(name) {
                self.wrong(key.or_else(|| at.clone()), problem);
            }
            // A table that is only there by a key in it: `sync.A.mode = …`.
            let at = at.or_else(|| {
                let (first, _) = table.iter().next()?;
                table.key(first)?.span()
            });
            let (line, _) = self.place_of(at.clone());
            setup.lines.insert((kind, name.to_owned()), line);
            let mut fields = Fields {
                kind,
                name,
                table,
                at,
                known: Vec::new(),
            };
            self.entry(&mut fields, setup);
            self.unknown(&fields);
        }
        self.twice(kind, setup);
    }

    /// The same name for two kinds of place would make `name:folder` mean
    /// either.
    fn twice(&mut self, kind: Kind, setup: &Setup) {
        const PLACES: [Kind; 3] = [Kind::Connection, Kind::Location, Kind::Vault];
        if !PLACES.contains(&kind) {
            return;
        }
        for name in setup.names(kind) {
            for other in PLACES {
                if other != kind && setup.has(other, name) {
                    let line = |kind| setup.lines.get(&(kind, name.clone())).copied();
                    let (line, before) = (
                        line(kind).max(line(other)).unwrap_or(0),
                        line(kind).min(line(other)).unwrap_or(0),
                    );
                    self.mistakes.push(Mistake {
                        line,
                        column: 1,
                        what: format!(
                            "\"{name}\" is already the name of something else, on line {before}: \
                             connections, locations and vaults need a name each, or \
                             \"{name}:folder\" could mean either"
                        ),
                    });
                }
            }
        }
    }

    fn entry(&mut self, fields: &mut Fields<'_>, setup: &mut Setup) {
        let name = fields.name.to_owned();
        match fields.kind {
            Kind::Connection => {
                if let Some(connection) = self.connection(fields) {
                    setup.connections.insert(name, connection.tidied());
                }
            }
            Kind::Location => {
                let place = self.needed_place(fields, "folder");
                if let Some(place) = place
                    && self.on_its_own(fields, "folder", &place)
                {
                    setup.locations.insert(name, place);
                }
            }
            Kind::Vault => {
                let within = self.needed_place(fields, "in");
                let stored =
                    self.choice(fields, "unlock", &[("ask", false), ("stored", true)], false);
                if let Some(within) = within
                    && self.on_its_own(fields, "in", &within)
                {
                    setup.vaults.insert(name, Vault { within, stored });
                }
            }
            Kind::Sync => {
                if let Some(sync) = self.sync(fields) {
                    setup.syncs.insert(name, sync);
                }
            }
            Kind::Repository => {
                let folder = self.needed_place(fields, "folder");
                let when = self.when(fields).unwrap_or_else(usual_repository_when);
                let computers = self.texts(fields, "computers");
                let not_on = self.texts(fields, "not_on").unwrap_or_default();
                if let Some(folder) = folder {
                    let repository = Repository {
                        folder,
                        when,
                        computers,
                        not_on,
                    };
                    setup.repositories.insert(name, repository);
                }
            }
        }
    }

    /// A named location is a folder of this computer or in a connection: a
    /// location in a location would only be another name for a folder. And a
    /// vault is in anything but a vault.
    fn on_its_own(&mut self, fields: &Fields<'_>, key: &str, place: &Place) -> bool {
        let Place::In { name, .. } = place else {
            return true;
        };
        let (right, what) = match fields.kind {
            Kind::Location => (
                self.kinds.get(name) == Some(&Kind::Connection),
                "a location is a folder of this computer, or one in a connection",
            ),
            _ => (
                self.kinds.get(name) != Some(&Kind::Vault),
                "a vault cannot be in a vault",
            ),
        };
        if !right {
            self.wrong(fields.span(key), what);
        }
        right
    }

    fn unknown(&mut self, fields: &Fields<'_>) {
        for (key, item) in fields.table.iter() {
            let at = fields
                .table
                .key(key)
                .and_then(toml_edit::Key::span)
                .or_else(|| item.span());
            if fields.known.contains(&key) {
                if item.as_str().is_some_and(holds_secret) {
                    self.wrong(
                        item.span(),
                        self.no_secret(Some((fields.kind, fields.name))),
                    );
                }
            } else if names_secret(key) {
                self.wrong(at, self.no_secret(Some((fields.kind, fields.name))));
            } else {
                let near = nearest(key, fields.known.iter().copied());
                let near = if near.is_empty() {
                    format!(". It can have: {}", fields.known.join(", "))
                } else {
                    near
                };
                self.wrong(
                    at,
                    format!("a {} has no \"{key}\"{near}", fields.kind.word()),
                );
            }
        }
    }

    // --------------------------------------------------------- one value

    fn text(&mut self, fields: &mut Fields<'_>, key: &'static str) -> Option<String> {
        let item = fields.get(key)?;
        match item.as_str() {
            Some(text) if text.trim().is_empty() => None,
            Some(text) => Some(text.to_owned()),
            None => {
                self.wrong(
                    item.span(),
                    format!("{key} is text, in quotes: {key} = \"…\""),
                );
                None
            }
        }
    }

    fn needed(&mut self, fields: &mut Fields<'_>, key: &'static str, such: &str) -> Option<String> {
        let given = fields.table.contains_key(key);
        let text = self.text(fields, key);
        let is_text = fields.get(key).is_none_or(|item| item.as_str().is_some());
        if text.is_none() && (!given || is_text) {
            self.wrong(
                fields.span(key).or_else(|| fields.at.clone()),
                format!(
                    "the {} \"{}\" needs {key} = \"{such}\"",
                    fields.kind.word(),
                    fields.name
                ),
            );
        }
        text
    }

    fn switch(&mut self, fields: &mut Fields<'_>, key: &'static str, usual: bool) -> bool {
        match fields.get(key) {
            None => usual,
            Some(item) => item.as_bool().unwrap_or_else(|| {
                self.wrong(
                    item.span(),
                    format!("{key} is true or false, without quotes"),
                );
                usual
            }),
        }
    }

    fn number(
        &mut self,
        fields: &mut Fields<'_>,
        key: &'static str,
        can_be: std::ops::RangeInclusive<i64>,
    ) -> Option<i64> {
        let item = fields.get(key)?;
        let number = item.as_integer().filter(|number| can_be.contains(number));
        if number.is_none() {
            self.wrong(
                item.span(),
                if *can_be.end() == i64::MAX {
                    format!("{key} is a whole number, without quotes")
                } else {
                    format!(
                        "{key} is a number from {} to {}, without quotes",
                        can_be.start(),
                        can_be.end()
                    )
                },
            );
        }
        number
    }

    fn choice<T: Copy>(
        &mut self,
        fields: &mut Fields<'_>,
        key: &'static str,
        words: &[(&str, T)],
        usual: T,
    ) -> T {
        let Some(item) = fields.get(key) else {
            return usual;
        };
        if let Some((_, value)) = words.iter().find(|(word, _)| item.as_str() == Some(word)) {
            return *value;
        }
        let all: Vec<String> = words
            .iter()
            .map(|(word, _)| format!("\"{word}\""))
            .collect();
        self.wrong(item.span(), format!("{key} is {}", either(&all)));
        usual
    }

    /// A list of texts, each with its place. `None`: there is none.
    fn list(
        &mut self,
        fields: &mut Fields<'_>,
        key: &'static str,
    ) -> Option<Vec<(String, Option<Range<usize>>)>> {
        let item = fields.get(key)?;
        let Some(array) = item.as_array() else {
            self.wrong(item.span(), format!("{key} is a list: {key} = [\"…\"]"));
            return None;
        };
        let mut list = Vec::new();
        for value in array {
            match value.as_str() {
                Some(text) => list.push((text.to_owned(), value.span())),
                None => self.wrong(
                    value.span().or_else(|| item.span()),
                    format!("each entry of {key} is text, in quotes"),
                ),
            }
        }
        Some(list)
    }

    fn texts(&mut self, fields: &mut Fields<'_>, key: &'static str) -> Option<Vec<String>> {
        let list = self.list(fields, key)?;
        Some(list.into_iter().map(|(text, _)| text).collect())
    }

    fn place(&mut self, text: &str, at: Option<Range<usize>>) -> Option<Place> {
        match Place::read(text, self.home, &self.names) {
            Ok(place) => Some(place),
            Err(what) => {
                self.wrong(at, what);
                None
            }
        }
    }

    fn needed_place(&mut self, fields: &mut Fields<'_>, key: &'static str) -> Option<Place> {
        let text = self.needed(fields, key, "~/folder")?;
        let at = fields.span(key);
        self.place(&text, at)
    }

    /// `None`: the line is not there.
    fn when(&mut self, fields: &mut Fields<'_>) -> Option<Vec<SyncTrigger>> {
        let list = self.list(fields, "when")?;
        let mut when = Vec::new();
        for (text, at) in list {
            match trigger_of(&text) {
                Ok(trigger) => when.push(trigger),
                Err(what) => self.wrong(at, what),
            }
        }
        Some(when)
    }

    // ------------------------------------------------------------ tables

    fn connection(&mut self, fields: &mut Fields<'_>) -> Option<Connection> {
        const KINDS: &[(&str, &str)] = &[
            ("smb", "smb"),
            ("s3", "s3"),
            ("webdav", "webdav"),
            ("drive", "drive"),
            ("ssh", "ssh"),
        ];
        let kind = match fields.get("kind") {
            Some(_) => self.choice(fields, "kind", KINDS, ""),
            None => {
                self.wrong(
                    fields.at.clone(),
                    format!(
                        "the connection \"{}\" needs kind = \"smb\", \"s3\", \"webdav\", \"drive\" \
                         or \"ssh\"",
                        fields.name
                    ),
                );
                ""
            }
        };
        let port = |reader: &mut Self, fields: &mut Fields<'_>, usual: u16| {
            reader
                .number(fields, "port", 1..=65535)
                .and_then(|port| u16::try_from(port).ok())
                .unwrap_or(usual)
        };
        let settings = match kind {
            "smb" => {
                let host = self.needed(fields, "address", "nas.local");
                ConnectionSettings::Smb {
                    smb: SmbSettings {
                        away_host: self.text(fields, "away_address"),
                        port: port(self, fields, 445),
                        share: self.text(fields, "share").unwrap_or_default(),
                        user: self.text(fields, "user"),
                        domain: self.text(fields, "domain"),
                        sign_in: self.choice(
                            fields,
                            "sign_in",
                            &[
                                ("account", SmbSignIn::Account),
                                ("guest", SmbSignIn::Guest),
                                ("anonymous", SmbSignIn::Anonymous),
                            ],
                            SmbSignIn::default(),
                        ),
                        host: host.unwrap_or_default(),
                    },
                }
            }
            "s3" => ConnectionSettings::S3 {
                s3: S3Settings {
                    endpoint: self.text(fields, "address"),
                    region: self.text(fields, "region"),
                    bucket: self
                        .needed(fields, "bucket", "my-bucket")
                        .unwrap_or_default(),
                    prefix: self.text(fields, "prefix"),
                    access_key_id: self
                        .needed(fields, "key_id", "the access key's ID")
                        .unwrap_or_default(),
                    virtual_host_style: self.switch(fields, "bucket_in_address", false),
                },
            },
            "webdav" => ConnectionSettings::WebDav {
                webdav: WebDavSettings {
                    url: self
                        .needed(fields, "address", "https://dav.example.com/")
                        .unwrap_or_default(),
                    user: self.text(fields, "user"),
                    pinned_certificate: self.text(fields, "certificate"),
                },
            },
            "drive" => ConnectionSettings::GoogleDrive {
                drive: DriveSettings {
                    root_folder_id: self.text(fields, "folder_id"),
                },
            },
            "ssh" => ConnectionSettings::Ssh {
                ssh: SshSettings {
                    host: self
                        .needed(fields, "address", "server.example.com")
                        .unwrap_or_default(),
                    away_host: self.text(fields, "away_address"),
                    port: port(self, fields, 22),
                    user: self.needed(fields, "user", "sam").unwrap_or_default(),
                    sign_in: self.choice(
                        fields,
                        "sign_in",
                        &[("password", SshSignIn::Password), ("key", SshSignIn::Key)],
                        SshSignIn::default(),
                    ),
                    public_key: self.text(fields, "public_key"),
                    host_key: self.text(fields, "host_key"),
                    folder: self.text(fields, "folder"),
                    terminal: self.choice(
                        fields,
                        "terminal",
                        crate::setup::TERMINALS,
                        SshTerminal::default(),
                    ),
                    // The core finds it and keeps it (SPEC §8.12).
                    files: None,
                },
            },
            _ => {
                // What else it may have depends on the kind: only a secret
                // is worth a word now.
                fields.known.extend([
                    "address",
                    "away_address",
                    "port",
                    "share",
                    "sign_in",
                    "user",
                    "domain",
                    "region",
                    "bucket",
                    "prefix",
                    "key_id",
                    "bucket_in_address",
                    "certificate",
                    "folder_id",
                    "public_key",
                    "host_key",
                    "folder",
                    "terminal",
                    "account",
                ]);
                return None;
            }
        };
        let account = self.text(fields, "account");
        Some(Connection { settings, account })
    }

    fn sync(&mut self, fields: &mut Fields<'_>) -> Option<Sync> {
        let folders = self.folders(fields);
        let mode = match fields.get("mode") {
            Some(_) => self.choice(fields, "mode", MODES, SyncMode::TwoWay),
            // Said, because the three do very different things to files.
            None => {
                self.wrong(
                    fields.at.clone(),
                    format!(
                        "the sync \"{}\" needs mode = \"two-way\", \"mirror\" or \"add-only\"",
                        fields.name
                    ),
                );
                SyncMode::TwoWay
            }
        };
        let mut sync = Sync::new(Vec::new(), mode);
        if let Some(when) = self.when(fields) {
            sync.when = when;
        }
        sync.conflicts = self.choice(fields, "conflicts", CONFLICTS, ConflictRule::KeepBoth);
        for (pattern, at) in self.list(fields, "skip").unwrap_or_default() {
            if pattern.contains(['\n', '\r']) {
                self.wrong(at, "one entry of skip is one line");
            } else if !pattern.trim().is_empty() {
                sync.skip.push(pattern);
            }
        }
        sync.enabled = self.switch(fields, "enabled", sync.enabled);
        if let Some(percent) = self.number(fields, "guard_percent", 0..=100) {
            sync.guard_percent = u8::try_from(percent).unwrap_or(sync.guard_percent);
        }
        sync.trash = self.switch(fields, "trash", sync.trash);
        if let Some(days) = self.number(fields, "trash_days", 0..=36500) {
            sync.trash_days = u32::try_from(days).unwrap_or(sync.trash_days);
        }
        sync.review_first_run = self.switch(fields, "review_first_run", sync.review_first_run);
        sync.include_git = self.switch(fields, "include_git", sync.include_git);
        sync.max_file_size = self
            .number(fields, "max_file_size", 0..=i64::MAX)
            .and_then(|size| u64::try_from(size).ok());
        sync.conditions.charging = self.switch(fields, "only_on_power", false);
        sync.conditions.wifi_names = self.texts(fields, "only_on_networks").unwrap_or_default();
        sync.conditions.wifi_only = self.switch(fields, "only_on_wifi", false);
        sync.conditions.tailscale = self.switch(fields, "only_with_tailscale", false);
        sync.conditions.not_low_power = self.switch(fields, "not_on_low_power", false);
        sync.computers = self.texts(fields, "computers");
        sync.not_on = self.texts(fields, "not_on").unwrap_or_default();
        sync.folders = folders?;
        Some(sync)
    }

    fn folders(&mut self, fields: &mut Fields<'_>) -> Option<Vec<Place>> {
        let given = fields.table.contains_key("folders");
        let Some(list) = self.list(fields, "folders") else {
            if !given {
                self.wrong(
                    fields.at.clone(),
                    format!(
                        "the sync \"{}\" needs folders = [\"~/first\", \"name:other\"]",
                        fields.name
                    ),
                );
            }
            return None;
        };
        let count = list.len();
        let mut folders: Vec<Place> = Vec::new();
        for (text, at) in list {
            let Some(place) = self.place(&text, at.clone()) else {
                continue;
            };
            // The same folder twice, or one in the other, has no end.
            if let Some(other) = folders.iter().find(|other| overlap(other, &place)) {
                let other = other.write(self.home);
                self.wrong(
                    at,
                    format!(
                        "\"{text}\" and \"{other}\" are the same folder, or one is in the other"
                    ),
                );
                continue;
            }
            folders.push(place);
        }
        if count < 2 {
            self.wrong(
                fields.span("folders"),
                "a sync has at least two folders, the first folder first",
            );
        }
        (folders.len() == count && count >= 2).then_some(folders)
    }
}

/// Whether one folder is the other, or in it, as far as their names say.
fn overlap(one: &Place, two: &Place) -> bool {
    let within = |a: &str, b: &str| {
        let (a, b) = (a.trim_end_matches('/'), b.trim_end_matches('/'));
        a == b || a.is_empty() || b.strip_prefix(a).is_some_and(|rest| rest.starts_with('/'))
    };
    match (one, two) {
        (Place::Here(a), Place::Here(b)) => within(a, b) || within(b, a),
        (Place::In { name: a, path: x }, Place::In { name: b, path: y }) => {
            a == b && (within(x, y) || within(y, x))
        }
        _ => false,
    }
}

/// `a, b or c`.
fn either(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} or {last}", most.join(", ")),
    }
}

impl<'a> Fields<'a> {
    fn get(&mut self, key: &'static str) -> Option<&'a Item> {
        if !self.known.contains(&key) {
            self.known.push(key);
        }
        self.table.get(key)
    }

    fn span(&self, key: &str) -> Option<Range<usize>> {
        self.table.get(key).and_then(Item::span)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn home() -> Home {
        Home::new(Some("/home/sam"))
    }

    fn wrong(text: &str) -> Vec<String> {
        read(text, &home())
            .unwrap_err()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// The example of SPEC §28.4, read out of the document itself.
    #[test]
    fn the_example_in_the_specification_is_right() {
        let spec = include_str!("../../../../SPEC.md");
        let section = spec.split("### 28.4 ").nth(1).unwrap();
        let example = section.split("```toml\n").nth(1).unwrap();
        let example = example.split("```").next().unwrap();
        let setup = read(example, &home()).unwrap();
        assert_eq!(setup.connections.len(), 2);
        assert_eq!(
            setup.vaults["Private"].within.write(&home()),
            "Bucket:private"
        );
        let photos = &setup.syncs["Photos"];
        assert_eq!(photos.folders[0], Place::Here("/home/sam/Pictures".into()));
        assert_eq!(photos.when, crate::usual_when());
        let papers = &setup.syncs["Papers, encrypted"];
        assert_eq!(papers.skip, ["*.tmp", "Drafts/"]);
        assert!(papers.is_for("Mini") && !papers.is_for("server"));
        assert_eq!(setup.repositories.len(), 1);
    }

    #[test]
    fn a_mistake_says_where_it_is_and_what_would_be_right() {
        let base = "version = 1\n[connection.NAS]\nkind = \"smb\"\naddress = \"nas\"\n";
        for (text, says) in [
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS:b\"]\nmode = \"both\"\n",
                "line 7, column 8: mode is \"two-way\", \"mirror\" or \"add-only\"",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NSA:b\"]\nmode = \"mirror\"\n",
                "line 6, column 19: there is no connection, vault or location \"NSA\" in this file; did you mean \"NAS\"?",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS\"]\nmode = \"mirror\"\n",
                "write \"NAS:\" for all of NAS",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"~/a/b\"]\nmode = \"mirror\"\n",
                "one is in the other",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\"]\nmode = \"mirror\"\n",
                "at least two folders",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS:\"]\n",
                "line 5, column 1: the sync \"A\" needs mode =",
            ),
            (
                "[sync.A]\nfolder = [\"~/a\", \"NAS:\"]\nmode = \"mirror\"\n",
                "a sync has no \"folder\"; did you mean \"folders\"?",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS:\"]\nmode = \"mirror\"\nwhen = [\"every 5 minutes\"]\n",
                "line 8, column 9: the shortest is \"every 15 minutes\"",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS:\"]\nmode = \"mirror\"\nwhen = [\"cron 0 99 * * *\"]\n",
                "is not a cron time",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS:\"]\nmode = \"mirror\"\nwhen = [\"25:00\"]\n",
                "no time of day",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS:../x\"]\nmode = \"mirror\"\n",
                "without \"..\"",
            ),
            (
                "[sync.A]\nfolders = [\"~/a\", \"NAS:\"]\nmode = \"mirror\"\nenabled = \"no\"\n",
                "enabled is true or false",
            ),
            (
                "[vault.NAS]\nin = \"~/v\"\n",
                "already the name of something else, on line 2",
            ),
            ("[vault.V]\nin = \"V:x\"\n", "a vault cannot be in a vault"),
            (
                "[sinc.A]\n",
                "\"sinc\" is nothing ferry knows; did you mean \"sync\"?",
            ),
            (
                "[sync]\nmode = \"mirror\"\n",
                "a sync has a name: [sync.NAME]",
            ),
            (
                "[sync.\"a:b\"]\nfolders = [\"~/a\", \"NAS:\"]\nmode = \"mirror\"\n",
                "divides a name from a folder",
            ),
            ("[sync.A\n", "line 5, column"),
            ("[connection.NAS]\n", "line 5, column"),
        ] {
            let said = wrong(&format!("{base}{text}"));
            assert!(
                said.iter().any(|one| one.contains(says)),
                "{text}\n{said:#?}"
            );
        }
        assert!(wrong("version = 2\n")[0].contains("update ferry"));
    }

    #[test]
    fn a_secret_is_refused_and_never_repeated() {
        for (text, command) in [
            (
                "[connection.N]\nkind = \"smb\"\naddress = \"n\"\npassword = \"hunter2\"\n",
                "ferry secrets ask \"N\"",
            ),
            (
                "[connection.N]\nkind = \"s3\"\nbucket = \"b\"\nkey_id = \"i\"\nsecret_key = \"hunter2\"\n",
                "ferry secrets ask \"N\"",
            ),
            (
                "[connection.N]\nkind = \"webdav\"\naddress = \"https://sam:hunter2@dav.example.com/\"\n",
                "ferry secrets ask \"N\"",
            ),
            (
                // In two parts, or `make secrets-check` takes it for a real one.
                concat!(
                    "[connection.N]\nkind = \"ssh\"\naddress = \"n\"\nuser = \"s\"\n",
                    "public_key = \"-----BEGIN OPENSSH ",
                    "PRIVATE KEY----- hunter2\"\n"
                ),
                "ferry secrets ask \"N\"",
            ),
            (
                "[vault.V]\nin = \"~/v\"\npassphrase = \"hunter2\"\n",
                "ferry vault unlock \"V\" --keep",
            ),
            ("token = \"hunter2\"\n", "ferry secrets ask"),
            (
                "[connection]\npassword = \"hunter2\"\n",
                "ferry secrets ask",
            ),
        ] {
            let said = wrong(text);
            assert!(said.iter().any(|one| one.contains(command)), "{said:?}");
            assert!(!said.concat().contains("hunter2"), "{said:?}");
        }
    }

    #[test]
    fn tables_can_be_written_in_any_way_toml_has() {
        let one = "[sync.A]\nfolders = [\"~/a\", \"~/b\"]\nmode = \"mirror\"\n";
        let two = "sync.A.folders = [\"/home/sam/a/\", '~//b']\nsync.A.mode = 'mirror'\n";
        let three = "sync = { A = { folders = [\"~/a\", \"~/b\"], mode = \"mirror\" } }\n";
        assert_eq!(read(one, &home()), read(two, &home()));
        assert_eq!(read(one, &home()), read(three, &home()));
    }
}

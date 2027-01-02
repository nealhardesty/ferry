//! The forms: one page each, with what is usual filled in (SPEC §28.9).
//!
//! A form is a list of fields and one function that makes the command from
//! them. What the command would write into the setup file, and what is wrong
//! with it, the daemon says ([`Form::check`]); nothing is decided here.

use serde_json::Value;

use crate::words::{command_line, count};

/// What a field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// Text.
    Text,
    /// Several, with commas between them.
    List,
    /// A folder: typed, or chosen by looking.
    Folder,
    /// One of these: what is written, and what is shown.
    Choice(&'static [(&'static str, &'static str)]),
    /// Yes or no.
    Switch,
}

/// One field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// What it is called in the setup file, or in the command.
    pub key: &'static str,
    /// What it is called on the screen.
    pub label: &'static str,
    /// One line about it.
    pub help: &'static str,
    /// What it takes.
    pub takes: Takes,
    /// What is in it.
    pub value: String,
    /// What was in it when the form opened, or is usual: then the command
    /// does not mention it.
    pub usual: String,
    /// Shown with the options only.
    pub option: bool,
    /// For these kinds of connection only. Empty: always.
    pub only: &'static [&'static str],
    /// It cannot be left empty.
    pub must: bool,
}

impl Field {
    fn new(key: &'static str, label: &'static str, takes: Takes, help: &'static str) -> Self {
        Self {
            key,
            label,
            help,
            takes,
            value: String::new(),
            usual: String::new(),
            option: false,
            only: &[],
            must: false,
        }
    }

    fn usual(mut self, value: &str) -> Self {
        value.clone_into(&mut self.value);
        value.clone_into(&mut self.usual);
        self
    }

    fn option(mut self) -> Self {
        self.option = true;
        self
    }

    fn only(mut self, kinds: &'static [&'static str]) -> Self {
        self.only = kinds;
        self
    }

    fn must(mut self) -> Self {
        self.must = true;
        self
    }

    /// Something else is in it than is usual.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.value.trim() != self.usual
    }
}

/// What a form is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum For {
    /// A new sync.
    NewSync,
    /// The sync of this name.
    Sync(String),
    /// A new connection.
    NewConnection,
    /// The connection of this name.
    Connection(String),
    /// A new vault, or one that is there already.
    Vault,
    /// A working copy that is there already.
    Repository,
    /// A repository to fetch from a server.
    Clone,
    /// The repository of this name.
    RepositorySettings(String),
    /// One setting: its key.
    Setting(String),
    /// Where the folder of a location is that came with a backup: its name.
    Pick(String),
}

/// A row of a form that the keys can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A field.
    Field(usize),
    /// One more folder for the sync.
    AnotherFolder,
    /// Shows the options, or hides them.
    Options,
    /// Does it.
    Button,
}

/// A form.
#[derive(Debug, Clone)]
pub struct Form {
    /// Its heading.
    pub title: String,
    /// What the button says.
    pub button: &'static str,
    /// What it is for.
    pub what: For,
    /// Its fields.
    pub fields: Vec<Field>,
    /// Which of [`Form::rows`] has the keys.
    pub at: usize,
    /// Where in the text the cursor is, in letters.
    pub cursor: usize,
    /// The options are shown.
    pub options: bool,
    /// The lines of the setup file are shown.
    pub shows_lines: bool,
    /// Those lines, as the daemon says.
    pub lines: Vec<String>,
    /// What is wrong, as the daemon says or as the command failed.
    pub wrong: Option<String>,
    /// The command under way.
    pub busy: Option<u64>,
}

const KINDS: &[(&str, &str)] = &[
    ("smb", "NAS or Windows share (SMB)"),
    ("ssh", "Computer over SSH"),
    ("s3", "S3 bucket"),
    ("webdav", "WebDAV"),
    ("drive", "Google Drive"),
];
const MODES: &[(&str, &str)] = &[
    ("two-way", "Two-way: changes go both ways"),
    ("mirror", "Mirror: the others become the same as the first"),
    ("add-only", "Add only: copies new files, deletes nothing"),
];
const CONFLICTS: &[(&str, &str)] = &[
    ("keep-both", "Keep both"),
    ("newest", "Keep the newer one"),
    ("first-folder", "Keep the first folder's"),
    ("other-folder", "Keep the other folder's"),
];
const SIGN_IN: &[(&str, &str)] = &[
    ("account", "With a user name"),
    ("guest", "As a guest"),
    ("anonymous", "As nobody"),
];
const SSH_SIGN_IN: &[(&str, &str)] = &[("password", "With a password"), ("key", "With a key file")];
const TERMINALS: &[(&str, &str)] = &[
    ("automatic", "Automatic: the first that works"),
    ("mosh", "mosh: goes on after sleep and on another network"),
    ("tmux", "tmux: goes on where you left it"),
    ("plain", "Plain: a new shell each time"),
];
const VAULT: &[(&str, &str)] = &[
    ("create", "Make a new one"),
    ("add", "There is one already"),
];

/// Keys that are of the form and not of the setup file.
const OWN: [&str; 4] = ["name", "identity", "folder.first", "folder.other"];

fn sync_fields() -> Vec<Field> {
    use Takes::{Choice, Folder, List, Switch, Text};
    vec![
        Field::new("name", "Name", Text, "What to call it.").must(),
        Field::new(
            "folder.first",
            "First folder",
            Folder,
            "~/folder, or NAME:folder on a connection or in a vault. Enter: look for it.",
        )
        .must(),
        Field::new(
            "folder.other",
            "Other folder",
            Folder,
            "Written like the first. It is made if it is not there. Enter: look for it.",
        )
        .must(),
        Field::new("mode", "Mode", Choice(MODES), "Left and right change it.").usual("two-way"),
        Field::new(
            "when",
            "When",
            List,
            "change, every 15 minutes, 02:00, cron 0 3 * * 0, by hand: several with commas.",
        )
        .usual("change, every 15 minutes"),
        Field::new(
            "skip",
            "Leave out",
            List,
            "Names to leave out, as in a .gitignore: *.tmp, Drafts/",
        )
        .option(),
        Field::new(
            "conflicts",
            "Changed in both",
            Choice(CONFLICTS),
            "What becomes of a file that changed in both folders.",
        )
        .usual("keep-both")
        .option(),
        Field::new(
            "guard_percent",
            "Safety check",
            Text,
            "Ask before a run removes more than this share of the files, in percent.",
        )
        .usual("25")
        .option(),
        Field::new(
            "trash",
            "Use trash",
            Switch,
            "What a run deletes or replaces can be put back.",
        )
        .usual("true")
        .option(),
        Field::new("trash_days", "Keep trash", Text, "For this many days.")
            .usual("30")
            .option(),
        Field::new(
            "review_first_run",
            "Ask at first",
            Switch,
            "The first run always shows its changes and waits. It never deletes either way.",
        )
        .usual("false")
        .option(),
        Field::new(
            "include_git",
            "Sync .git too",
            Switch,
            "Left out, because copying a repository file by file can damage it.",
        )
        .usual("false")
        .option(),
        Field::new(
            "max_file_size",
            "Largest file",
            Text,
            "In bytes. Larger files are left out. Empty: no limit.",
        )
        .option(),
        Field::new(
            "only_on_power",
            "Only on power",
            Switch,
            "It waits while this computer runs on its battery.",
        )
        .usual("false")
        .option(),
        Field::new(
            "only_on_networks",
            "Only on Wi-Fi",
            List,
            "The names of the networks. Empty: on any.",
        )
        .option(),
        Field::new(
            "only_with_tailscale",
            "Only with Tailscale",
            Switch,
            "It waits while Tailscale is off.",
        )
        .usual("false")
        .option(),
        Field::new(
            "computers",
            "Only on computers",
            List,
            "The names of the computers it runs on, for a setup file that several use.",
        )
        .option(),
    ]
}

fn connection_fields() -> Vec<Field> {
    use Takes::{Choice, Switch, Text};
    vec![
        Field::new("kind", "Kind", Choice(KINDS), "Left and right change it.").usual("smb"),
        Field::new("name", "Name", Text, "What to call it: NAS, Bucket, Pi.").must(),
        Field::new(
            "address",
            "Address",
            Text,
            "A name or a number: nas.local, 192.168.1.20.",
        )
        .only(&["smb", "ssh"])
        .must(),
        Field::new(
            "address",
            "Address",
            Text,
            "The address of the folder: https://cloud.example.com/dav/",
        )
        .only(&["webdav"])
        .must(),
        Field::new("bucket", "Bucket", Text, "Its name.")
            .only(&["s3"])
            .must(),
        Field::new(
            "key_id",
            "Key ID",
            Text,
            "The secret key is asked for next.",
        )
        .only(&["s3"])
        .must(),
        Field::new(
            "address",
            "Address",
            Text,
            "Of the service, for anything but Amazon: https://s3.example.com",
        )
        .only(&["s3"]),
        Field::new(
            "region",
            "Region",
            Text,
            "As the service calls it: us-east-1.",
        )
        .only(&["s3"]),
        Field::new("sign_in", "Sign in", Choice(SIGN_IN), "")
            .usual("account")
            .only(&["smb"]),
        Field::new("sign_in", "Sign in", Choice(SSH_SIGN_IN), "")
            .usual("password")
            .only(&["ssh"]),
        Field::new("user", "User", Text, "The password is asked for next.")
            .only(&["smb", "ssh", "webdav"]),
        Field::new(
            "identity",
            "Key file",
            Text,
            "The private key: ~/.ssh/id_ed25519. It is read once and stored with the passwords.",
        )
        .only(&["ssh"]),
        Field::new(
            "account",
            "Account",
            Text,
            "The address signed in with. 'ferry drive login' signs in first.",
        )
        .only(&["drive"])
        .must(),
        Field::new(
            "share",
            "Share",
            Text,
            "Only this one. Empty: all that you can open.",
        )
        .only(&["smb"])
        .option(),
        Field::new("domain", "Domain", Text, "Or the workgroup.")
            .only(&["smb"])
            .option(),
        Field::new(
            "away_address",
            "Address when away",
            Text,
            "Tried when the first does not answer: a Tailscale name, for one.",
        )
        .only(&["smb", "ssh"])
        .option(),
        Field::new("port", "Port", Text, "Empty: the usual one.")
            .only(&["smb", "ssh"])
            .option(),
        Field::new(
            "folder",
            "Start folder",
            Text,
            "Where paths begin. Empty: the home folder there.",
        )
        .only(&["ssh"])
        .option(),
        Field::new(
            "terminal",
            "Terminal",
            Choice(TERMINALS),
            "For a terminal in Ferry's apps. Where one is not there, the next is used.",
        )
        .usual("automatic")
        .only(&["ssh"])
        .option(),
        Field::new("prefix", "Folder", Text, "Only what is in this one.")
            .only(&["s3"])
            .option(),
        Field::new(
            "bucket_in_address",
            "Bucket in address",
            Switch,
            "For a service that wants bucket.example.com.",
        )
        .usual("false")
        .only(&["s3"])
        .option(),
        Field::new(
            "certificate",
            "Certificate",
            Text,
            "Accept only the one with this fingerprint, for a server that made its own.",
        )
        .only(&["webdav"])
        .option(),
        Field::new("folder_id", "Folder ID", Text, "Only what is in this one.")
            .only(&["drive"])
            .option(),
    ]
}

/// A value of the setup file as a field shows it.
#[must_use]
pub fn shown(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(list) => {
            let texts: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
            if texts.iter().any(|text| text.contains(',')) {
                value.to_string()
            } else {
                texts.join(", ")
            }
        }
        other => other.to_string(),
    }
}

impl Form {
    fn new(title: &str, button: &'static str, what: For, fields: Vec<Field>) -> Self {
        let mut form = Self {
            title: title.to_owned(),
            button,
            what,
            fields,
            at: 0,
            cursor: 0,
            options: false,
            shows_lines: false,
            lines: Vec::new(),
            wrong: None,
            busy: None,
        };
        form.to_end();
        form
    }

    /// For a new sync.
    #[must_use]
    pub fn new_sync() -> Self {
        Self::new("New sync", "Start Syncing", For::NewSync, sync_fields())
    }

    /// For a sync that is there. `settings` are its lines, as `ferry config
    /// show --json` has them.
    #[must_use]
    pub fn sync(name: &str, settings: &Value) -> Self {
        let mut fields = sync_fields();
        fields[0] = fields[0].clone().usual(name);
        let folders: Vec<String> = of(settings, "folders")
            .and_then(Value::as_array)
            .map(|list| list.iter().map(shown).collect())
            .unwrap_or_default();
        for (at, folder) in folders.iter().enumerate() {
            match at {
                0 | 1 => fields[at + 1] = fields[at + 1].clone().usual(folder),
                _ => fields.insert(at + 1, another().usual(folder)),
            }
        }
        fill(&mut fields, settings);
        let what = For::Sync(name.to_owned());
        Self::new(&format!("Edit {name}"), "Save", what, fields)
    }

    /// For a new connection.
    #[must_use]
    pub fn new_connection() -> Self {
        let mut form = Self::new(
            "New connection",
            "Connect",
            For::NewConnection,
            connection_fields(),
        );
        form.at = 0;
        form
    }

    /// For a connection that is there. What it is and what it is called
    /// stay.
    #[must_use]
    pub fn connection(name: &str, settings: &Value) -> Self {
        let kind = of(settings, "kind").map(shown).unwrap_or_default();
        let mut fields = connection_fields();
        fields.retain(|field| {
            !["name", "kind", "identity"].contains(&field.key)
                && (field.only.is_empty() || field.only.contains(&kind.as_str()))
        });
        for field in &mut fields {
            field.only = &[];
        }
        fill(&mut fields, settings);
        let what = For::Connection(name.to_owned());
        Self::new(&format!("Edit {name}"), "Save", what, fields)
    }

    /// For a vault.
    #[must_use]
    pub fn vault() -> Self {
        use Takes::{Choice, Folder, Switch, Text};
        let fields =
            vec![
            Field::new("how", "Vault", Choice(VAULT), "Cryptomator's vaults open here too.")
                .usual("create"),
            Field::new("name", "Name", Text, "What to call it.").must(),
            Field::new(
                "in",
                "Encrypted files in",
                Folder,
                "~/folder, or NAME:folder on a connection. Enter: look for it.",
            )
            .must(),
            Field::new(
                "keep",
                "Syncs open it",
                Switch,
                "Its password is stored, and a sync opens it by itself. If not, its syncs wait.",
            )
            .usual("true"),
        ];
        Self::new("New vault", "Create", For::Vault, fields)
    }

    /// For a working copy that is there.
    #[must_use]
    pub fn repository() -> Self {
        let fields = vec![
            Field::new(
                "folder",
                "Folder",
                Takes::Folder,
                "The one with .git in it. Enter: look for it.",
            )
            .must(),
        ];
        Self::new("Add repository", "Add", For::Repository, fields)
    }

    /// For a folder that came with a backup, and is somewhere else here.
    #[must_use]
    pub fn pick(location: &str) -> Self {
        let fields = vec![
            Field::new(
                "folder",
                "Folder",
                Takes::Folder,
                "Where it is on this computer. It is made if it is not there. Enter: look for it.",
            )
            .must(),
        ];
        let what = For::Pick(location.to_owned());
        Self::new(&format!("Where is {location}?"), "Use It", what, fields)
    }

    /// For one that is still on a server only.
    #[must_use]
    pub fn clone_of() -> Self {
        use Takes::{Folder, Text};
        let fields = vec![
            Field::new("url", "Address", Text, "https://example.com/me/notes.git").must(),
            Field::new(
                "into",
                "Into",
                Folder,
                "The folder to put it in. Empty: Ferry's own. Enter: look for it.",
            ),
            Field::new(
                "user",
                "User",
                Text,
                "Empty for one that anybody can read. The token is asked for next.",
            ),
            Field::new("branch", "Branch", Text, "Empty: the usual one.").option(),
        ];
        Self::new("Clone repository", "Clone", For::Clone, fields)
    }

    /// For the settings of a repository, as `ferry repo list --json` has it.
    #[must_use]
    pub fn repository_settings(repo: &Value) -> Self {
        use Takes::Text;
        let text = |key: &str| of_object(repo, key);
        let name = text("name");
        let fields = vec![
            Field::new("name", "Name", Text, "What to call it.")
                .usual(&name)
                .must(),
            Field::new(
                "when",
                "When",
                Takes::List,
                "change after 30 seconds, every 15 minutes, 02:00, by hand: several with commas.",
            )
            .usual(&shown(&repo["when"])),
            Field::new("url", "Address", Text, "The one it syncs with.").usual(&text("remote_url")),
            Field::new(
                "author",
                "Name in commits",
                Text,
                "Empty: the one in Settings.",
            )
            .usual(&text("author_name")),
            Field::new(
                "email",
                "Address in commits",
                Text,
                "Empty: the one in Settings.",
            )
            .usual(&text("author_email")),
            Field::new(
                "commit-message",
                "Message",
                Text,
                "{device}, {count}, {date} and {branch} are filled in. Empty: the usual one.",
            )
            .usual(&text("commit_message")),
        ];
        let what = For::RepositorySettings(name.clone());
        Self::new(&format!("Edit {name}"), "Save", what, fields)
    }

    /// For one setting.
    #[must_use]
    pub fn setting(key: &str, label: &'static str, help: &'static str, value: &str) -> Self {
        let fields = vec![Field::new("value", label, Takes::Text, help).usual(value)];
        Self::new(label, "Save", For::Setting(key.to_owned()), fields)
    }

    /// The value of a field that is shown.
    #[must_use]
    pub fn value(&self, key: &str) -> &str {
        self.fields
            .iter()
            .find(|field| field.key == key && self.applies(field))
            .map_or("", |field| field.value.trim())
    }

    fn applies(&self, field: &Field) -> bool {
        let of = |key: &str| {
            self.fields
                .iter()
                .find(|field| {
                    field.key == key && (field.only.is_empty() || field.only.contains(&self.kind()))
                })
                .map_or("", |field| field.value.as_str())
        };
        (field.only.is_empty() || field.only.contains(&self.kind()))
            // Only what the sign-in needs.
            && (field.key != "identity" || of("sign_in") == "key")
            && (field.key != "user" || !matches!(of("sign_in"), "guest" | "anonymous"))
            && (field.key != "trash_days" || of("trash") != "false")
    }

    fn kind(&self) -> &str {
        self.fields
            .iter()
            .find(|field| field.key == "kind")
            .map_or("", |field| field.value.as_str())
    }

    /// The rows that are shown, top to bottom.
    #[must_use]
    pub fn rows(&self) -> Vec<Row> {
        let of = |options: bool| {
            self.fields
                .iter()
                .enumerate()
                .filter(move |(_, field)| field.option == options && self.applies(field))
                .map(|(at, _)| Row::Field(at))
        };
        let mut rows: Vec<Row> = of(false).collect();
        if matches!(self.what, For::NewSync | For::Sync(_)) {
            let last = self
                .fields
                .iter()
                .rposition(|field| field.key == "folder.other");
            if let Some(after) = rows
                .iter()
                .position(|row| matches!((row, last), (Row::Field(at), Some(last)) if *at == last))
            {
                rows.insert(after + 1, Row::AnotherFolder);
            }
        }
        if of(true).next().is_some() {
            rows.push(Row::Options);
            if self.options {
                rows.extend(of(true));
            }
        }
        rows.push(Row::Button);
        rows
    }

    /// The row that has the keys.
    #[must_use]
    pub fn row(&self) -> Row {
        *self.rows().get(self.at).unwrap_or(&Row::Button)
    }

    /// The field that has the keys.
    pub fn field(&mut self) -> Option<&mut Field> {
        match self.row() {
            Row::Field(at) => self.fields.get_mut(at),
            _ => None,
        }
    }

    /// Whether letters go into a text.
    #[must_use]
    pub fn types(&self) -> bool {
        matches!(self.row(), Row::Field(at)
            if matches!(self.fields[at].takes, Takes::Text | Takes::List | Takes::Folder))
    }

    /// The cursor to the end of the text.
    pub fn to_end(&mut self) {
        self.cursor = self.field().map_or(0, |field| field.value.chars().count());
    }

    /// To another row.
    pub fn go(&mut self, by: isize) {
        let last = self.rows().len().saturating_sub(1);
        self.at = self.at.saturating_add_signed(by).min(last);
        self.to_end();
    }

    /// One more folder.
    pub fn add_folder(&mut self) {
        let after = self
            .fields
            .iter()
            .rposition(|field| field.key == "folder.other")
            .unwrap_or(1);
        self.fields.insert(after + 1, another());
        // The new field is where the row was.
        self.to_end();
    }

    /// Letters typed at the cursor.
    pub fn write(&mut self, text: &str) {
        if !self.types() {
            return;
        }
        let cursor = self.cursor;
        let Some(field) = self.field() else { return };
        let text: String = text.chars().filter(|letter| !letter.is_control()).collect();
        let at = byte_at(&field.value, cursor);
        field.value.insert_str(at, &text);
        self.cursor = cursor + text.chars().count();
        self.wrong = None;
    }

    /// Takes out the letter before the cursor, or the whole word.
    pub fn erase(&mut self, word: bool) {
        let cursor = self.cursor;
        if !self.types() || cursor == 0 {
            return;
        }
        let Some(field) = self.field() else { return };
        let letters: Vec<char> = field.value.chars().collect();
        let mut from = cursor - 1;
        if word {
            while from > 0 && !letters[from - 1].is_alphanumeric() {
                from -= 1;
            }
            while from > 0 && letters[from - 1].is_alphanumeric() {
                from -= 1;
            }
        }
        field.value = letters[..from]
            .iter()
            .chain(&letters[cursor.min(letters.len())..])
            .collect();
        self.cursor = from;
        self.wrong = None;
    }

    /// The next choice, or the one before.
    pub fn turn(&mut self, by: isize) {
        let Some(field) = self.field() else { return };
        match field.takes {
            Takes::Switch => {
                let on = field.value != "true";
                field.value = on.to_string();
            }
            Takes::Choice(choices) => {
                let now = choices
                    .iter()
                    .position(|(key, _)| *key == field.value)
                    .unwrap_or(0);
                let next = now.saturating_add_signed(by);
                // Round, so that one key reaches them all.
                let next = match (next == now, by > 0) {
                    (true, _) => choices.len() - 1,
                    (_, true) if next >= choices.len() => 0,
                    _ => next,
                };
                choices[next].0.clone_into(&mut field.value);
            }
            _ => return,
        }
        self.wrong = None;
        // Other fields may have come or gone.
        self.at = self.at.min(self.rows().len() - 1);
    }

    /// What is missing before it can be done at all.
    #[must_use]
    pub fn missing(&self) -> Option<&'static str> {
        self.fields
            .iter()
            .find(|field| field.must && self.applies(field) && field.value.trim().is_empty())
            .map(|field| field.label)
    }

    fn folders(&self) -> Vec<&str> {
        self.fields
            .iter()
            .filter(|field| field.key.starts_with("folder."))
            .map(|field| field.value.trim())
            .filter(|folder| !folder.is_empty())
            .collect()
    }

    /// The lines that differ, as `ferry config set` takes them.
    fn settings(&self) -> Vec<String> {
        let mut words = Vec::new();
        let new = matches!(self.what, For::NewSync | For::NewConnection);
        if self
            .fields
            .iter()
            .any(|field| field.key.starts_with("folder.") && field.changed())
        {
            let folders = self.folders();
            let list = if folders.iter().any(|folder| folder.contains(',')) {
                Value::from(folders).to_string()
            } else {
                folders.join(",")
            };
            words.push(format!("folders={list}"));
        }
        for field in &self.fields {
            let always = new && ["kind", "mode"].contains(&field.key);
            if !OWN.contains(&field.key) && self.applies(field) && (always || field.changed()) {
                words.push(format!("{}={}", field.key, field.value.trim()));
            }
        }
        words
    }

    /// The commands that do it, in their order. Empty when nothing was
    /// changed.
    #[must_use]
    pub fn commands(&self) -> Vec<Vec<String>> {
        let owned = |words: &[&str]| -> Vec<String> {
            words.iter().map(|word| (*word).to_owned()).collect()
        };
        let name = self.value("name");
        let with = |mut words: Vec<String>, flag: &str, value: &str| {
            if !value.is_empty() {
                words.extend([format!("--{flag}"), value.to_owned()]);
            }
            words
        };
        let set = |kind: &str, name: &str| {
            let settings = self.settings();
            if settings.is_empty() {
                return Vec::new();
            }
            let mut words = owned(&["config", "set", kind, name]);
            if matches!(self.what, For::NewSync | For::NewConnection) {
                // A name that is taken is said, and nothing of it changed.
                words.insert(2, "--new".to_owned());
            }
            words.extend(settings);
            vec![words]
        };
        match &self.what {
            For::NewSync => set("sync", name),
            For::Sync(old) => {
                let mut all = set("sync", old);
                if name != old {
                    all.push(owned(&["sync", "set", old, "--name", name]));
                }
                all
            }
            For::NewConnection => set("connection", name),
            For::Connection(name) => set("connection", name),
            For::Vault => {
                let how = self.value("how");
                let words = with(owned(&["vault", how, name]), "in", self.value("in"));
                let keeps = self.value("keep") == "true";
                let mut all = vec![words];
                if keeps && how == "create" {
                    all[0].extend(owned(&["--keep"]));
                } else if keeps {
                    all.push(owned(&["vault", "unlock", name, "--keep"]));
                }
                all
            }
            For::Repository => vec![owned(&["repo", "add", self.value("folder")])],
            For::Clone => {
                let mut words = owned(&["repo", "clone", self.value("url")]);
                for key in ["into", "user", "branch"] {
                    words = with(words, key, self.value(key));
                }
                vec![words]
            }
            For::RepositorySettings(old) => {
                let mut words = owned(&["repo", "set", old]);
                for field in self.fields.iter().filter(|field| field.changed()) {
                    words.extend([format!("--{}", field.key), field.value.trim().to_owned()]);
                }
                if words.len() == 3 {
                    Vec::new()
                } else {
                    vec![words]
                }
            }
            For::Pick(location) => {
                vec![owned(&[
                    "location",
                    "pick",
                    location,
                    self.value("folder"),
                    "--create",
                ])]
            }
            For::Setting(key) => {
                let value = self.value("value");
                if value.is_empty() {
                    vec![owned(&["settings", "reset", key])]
                } else {
                    vec![owned(&["settings", "set", key, value])]
                }
            }
        }
    }

    /// The question to the daemon what the setup file would say, and
    /// whether that is right. None while something is missing, and for what
    /// is not in that file.
    #[must_use]
    pub fn check(&self) -> Option<Vec<String>> {
        if self.missing().is_some() {
            return None;
        }
        let mut words = self
            .commands()
            .into_iter()
            .find(|words| words.first().is_some_and(|word| word == "config"))?;
        words.extend(["--check".to_owned(), "--json".to_owned()]);
        Some(words)
    }

    /// What would be typed in a shell.
    #[must_use]
    pub fn typed(&self) -> String {
        if let Some(missing) = self.missing() {
            return format!("{missing} is needed.");
        }
        let all: Vec<String> = self
            .commands()
            .iter()
            .map(|words| command_line(words))
            .collect();
        if all.is_empty() {
            return "Nothing is changed.".to_owned();
        }
        all.join(" && ")
    }

    /// How many options are not as usual.
    #[must_use]
    pub fn options_line(&self) -> String {
        let set = self
            .fields
            .iter()
            .filter(|field| field.option && self.applies(field) && !field.value.is_empty())
            .filter(|field| {
                let fresh = match &self.what {
                    For::Sync(_) => sync_fields(),
                    For::Connection(_) => connection_fields(),
                    _ => return field.changed(),
                };
                let usual = fresh.iter().find(|usual| usual.key == field.key);
                usual.is_none_or(|usual| usual.usual != field.value)
            })
            .count();
        match set {
            0 => "Options".to_owned(),
            set => format!(
                "Options: {} set",
                count(i64::try_from(set).unwrap_or(0), "is", "are")
            ),
        }
    }
}

fn another() -> Field {
    Field::new(
        "folder.other",
        "Other folder",
        Takes::Folder,
        "Empty: none. Enter: look for it.",
    )
}

fn byte_at(text: &str, letter: usize) -> usize {
    text.char_indices()
        .nth(letter)
        .map_or(text.len(), |(at, _)| at)
}

fn of<'a>(settings: &'a Value, key: &str) -> Option<&'a Value> {
    settings
        .as_array()?
        .iter()
        .find(|setting| setting["key"] == key)
        .map(|setting| &setting["value"])
}

fn of_object(object: &Value, key: &str) -> String {
    shown(&object[key])
}

/// Puts the lines of the setup file into the fields they belong to.
fn fill(fields: &mut [Field], settings: &Value) {
    for field in fields {
        if let Some(value) = of(settings, field.key) {
            let value = shown(value);
            field.value.clone_from(&value);
            field.usual = value;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn put(form: &mut Form, key: &str, value: &str) {
        let at = form
            .fields
            .iter()
            .position(|field| field.key == key && form.applies(field))
            .unwrap();
        value.clone_into(&mut form.fields[at].value);
    }

    #[test]
    fn a_new_sync_says_only_what_is_not_usual() {
        let mut form = Form::new_sync();
        assert_eq!(form.typed(), "Name is needed.");
        assert_eq!(form.check(), None);
        put(&mut form, "name", "Photos");
        put(&mut form, "folder.first", "~/Pictures");
        put(&mut form, "folder.other", "NAS:photos");
        assert_eq!(
            form.typed(),
            "ferry config set --new sync Photos folders=~/Pictures,NAS:photos mode=two-way"
        );
        form.add_folder();
        put(&mut form, "guard_percent", "10");
        let third = form
            .fields
            .iter()
            .rposition(|field| field.key == "folder.other")
            .unwrap();
        form.fields[third].value = "USB, old".to_owned();
        assert_eq!(
            form.commands()[0][5..],
            [
                r#"folders=["~/Pictures","NAS:photos","USB, old"]"#,
                "mode=two-way",
                "guard_percent=10"
            ]
        );
    }

    #[test]
    fn an_edit_says_only_what_was_changed() {
        let settings = json!([
            {"key": "folders", "value": ["~/a", "~/b", "NAS:c"]},
            {"key": "mode", "value": "mirror"},
            {"key": "when", "value": ["cron 0 3 * * 1,5"]},
            {"key": "trash", "value": false},
            {"key": "max_file_size", "value": null},
        ]);
        let mut form = Form::sync("Photos", &settings);
        assert_eq!(form.typed(), "Nothing is changed.");
        assert_eq!(form.folders(), ["~/a", "~/b", "NAS:c"]);
        put(&mut form, "trash", "true");
        put(&mut form, "name", "Pictures");
        // An emptied line goes back to what is usual.
        put(&mut form, "when", "");
        assert_eq!(
            form.typed(),
            "ferry config set sync Photos when= trash=true && ferry sync set Photos --name Pictures"
        );
    }

    #[test]
    fn a_connection_shows_what_its_kind_has() {
        let mut form = Form::new_connection();
        let labels = |form: &Form| -> Vec<&str> {
            form.rows()
                .iter()
                .filter_map(|row| match row {
                    Row::Field(at) => Some(form.fields[*at].label),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            labels(&form),
            ["Kind", "Name", "Address", "Sign in", "User"]
        );
        form.turn(1);
        assert_eq!(form.kind(), "ssh");
        put(&mut form, "sign_in", "key");
        assert_eq!(
            labels(&form),
            ["Kind", "Name", "Address", "Sign in", "User", "Key file"]
        );
        put(&mut form, "name", "Pi");
        put(&mut form, "address", "pi.local");
        put(&mut form, "user", "sam");
        put(&mut form, "identity", "~/.ssh/id");
        // The key file is no line of the setup file.
        assert_eq!(
            form.typed(),
            "ferry config set --new connection Pi kind=ssh address=pi.local sign_in=key user=sam"
        );
        // Round both ways.
        form.at = 0;
        form.turn(-1);
        form.turn(-1);
        assert_eq!(form.kind(), "drive");
        form.turn(1);
        assert_eq!(form.kind(), "smb");
    }

    #[test]
    fn a_text_is_typed_at_the_cursor() {
        let mut form = Form::new_sync();
        form.write("Phtos é");
        form.cursor = 2;
        form.write("o");
        assert_eq!(form.value("name"), "Photos é");
        form.to_end();
        form.erase(false);
        form.erase(true);
        assert_eq!(form.value("name"), "");
        form.erase(true);
        // What a paste brings along does not end up in a name.
        form.write("a\n\u{1b}b");
        assert_eq!(form.value("name"), "ab");
    }
}

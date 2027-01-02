//! What the screen shows and what the keys do. It draws nothing and waits
//! for nothing: news and keys go in, and what is to be done comes out
//! ([`App::take`]), so that all of it can be tested without a terminal.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ferry_wire::state::{Need, SyncState};
use ferry_wire::{DaemonInfo, Hidden, State};
use ratatui::layout::{Position, Rect};
use serde_json::Value;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::form::{For, Form, Row, Takes};
use crate::link::{Answer, Link, News};
use crate::look::{Look, Mood};
use crate::words::{self, Now, clean, command_line, count, lasting, moment, size};

/// The six tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tab {
    /// Every sync.
    Syncs,
    /// Servers, buckets, accounts.
    Connections,
    /// Encrypted folders.
    Vaults,
    /// Git.
    Repositories,
    /// What runs and what has run.
    Activity,
    /// The daemon, the setup file, and what is usual.
    Settings,
}

impl Tab {
    /// In their order.
    pub const ALL: [Self; 6] = [
        Self::Syncs,
        Self::Connections,
        Self::Vaults,
        Self::Repositories,
        Self::Activity,
        Self::Settings,
    ];

    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Syncs => "Syncs",
            Self::Connections => "Connections",
            Self::Vaults => "Vaults",
            Self::Repositories => "Repositories",
            Self::Activity => "Activity",
            Self::Settings => "Settings",
        }
    }

    const fn place(self) -> usize {
        self as usize
    }
}

/// What is asked of the daemon to be shown, each by one command.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    /// The setup file, every line.
    Setup,
    /// Whether it is right.
    Check,
    /// Where it is.
    Path,
    /// The connections.
    Connections,
    /// The vaults.
    Vaults,
    /// The repositories.
    Repositories,
    /// One repository, by name.
    Repository(String),
    /// The runs of every sync, newest first.
    Runs,
    /// The settings that are not in the setup file.
    Settings,
}

impl What {
    fn args(&self) -> Vec<String> {
        match self {
            Self::Setup => line("config show --all --json"),
            Self::Check => line("config check --json"),
            Self::Path => line("config path --json"),
            Self::Connections => line("connection list --json"),
            Self::Vaults => line("vault list --json"),
            Self::Repositories => line("repo list --json"),
            Self::Repository(name) => {
                let mut args = line("repo status --json --");
                args.push(name.clone());
                args
            }
            Self::Runs => line("sync history --limit 400 --json"),
            Self::Settings => line("settings list --json"),
        }
    }
}

fn line(text: &str) -> Vec<String> {
    text.split(' ').map(str::to_owned).collect()
}

/// A command from fixed words and a name.
fn with(text: &str, name: &str) -> Vec<String> {
    let mut args = line(text);
    args.push(name.to_owned());
    args
}

/// Opens a vault, until somebody locks it or the daemon stops.
fn open(vault: &str) -> Does {
    run(
        vec![with("vault unlock", vault)],
        &format!("{vault} is open."),
    )
}

/// The name in the command that a need has, when it is this command.
fn named_by(sync: &SyncState, verb: &str) -> Option<String> {
    match sync.needs.first()?.command.as_slice() {
        [_, is, name, ..] if is == verb => Some(name.clone()),
        _ => None,
    }
}

/// Whether the files of a computer over SSH are no longer reached the way
/// they were. Only a person says that another way will do (SPEC §8.12).
fn is_other_way(code: &Value) -> bool {
    matches!(
        code.as_str(),
        Some("store.ssh.files-another-way" | "store.ssh.files-failed")
    )
}

/// Asks whether the way that works now will do.
fn other_way(connection: &str) -> Does {
    let mut args = line("connection files --json --other-way --");
    args.push(connection.to_owned());
    Does::Sure(
        vec![
            format!("{connection} no longer gives its files the way it did."),
            String::new(),
            "Ferry can look for another way and use that. It may show other".to_owned(),
            "folders under the same names, so every sync there starts again".to_owned(),
            "with a first run, which deletes nothing.".to_owned(),
            String::new(),
            "Use another way?".to_owned(),
        ],
        Act {
            commands: vec![args],
            said: format!("The files of {connection} are reached again."),
        },
    )
}

/// The vault that a sync waits for.
fn locked_vault(sync: &SyncState) -> Option<String> {
    let need = sync.needs.first().filter(|need| need.kind == "vault")?;
    match need.command.as_slice() {
        [what, _, vault] if what == "vault" => Some(vault.clone()),
        _ => None,
    }
}

/// What has to be done outside of this file.
#[derive(Debug)]
pub enum Do {
    /// Give the daemon a command.
    Call(u64, Vec<String>),
    /// Ctrl-C for a command under way.
    Stop(u64),
    /// Put a text on the clipboard.
    Copy(String),
    /// Open a file in the person's editor.
    Edit(String),
    /// Leave the screen for this command, and come back after it.
    InTerminal(Vec<String>),
    /// Start a daemon, or one of this version in place of another.
    StartDaemon,
    /// Leave the screen.
    Quit,
}

/// What becomes of a command's answer.
#[derive(Debug, Clone)]
enum Purpose {
    Load(What),
    /// Something was done: what to say, and what comes after it.
    Act(Act),
    /// What a form would write.
    Check,
    /// The command of the form on top.
    Form {
        then: Vec<Vec<String>>,
    },
    /// A step of setting up a connection.
    Connect(Connect),
    /// The list on top.
    List,
    /// The folder the picker looks at.
    Look,
    /// A folder the picker makes.
    Made(String),
    /// What a command prints, on a page.
    Output,
    /// Nobody waits for it.
    Nothing,
}

/// Something that a key does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Act {
    /// The commands, in their order.
    pub commands: Vec<Vec<String>>,
    /// What to say when it is done. Empty: what the command says.
    pub said: String,
}

/// Setting up a connection, one step after the other: the computer's key,
/// the password, and trying it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Connect {
    name: String,
    step: Step,
    /// The file with the private key, for a computer over SSH.
    identity: String,
    /// Whether it has a password to ask for.
    secret: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    LookAtKey,
    Trust,
    Secret,
    Try,
}

/// Which list a page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lists {
    /// What a run of a sync would do.
    Preview(String),
    /// A sync's runs.
    History(String),
    /// The files of one run.
    Files {
        /// The sync.
        sync: String,
        /// The run's number.
        run: i64,
    },
    /// A sync's open conflicts.
    Conflicts(String),
    /// A sync's trash.
    Trash(String),
}

/// A page with a list on it.
#[derive(Debug, Clone)]
pub struct List {
    /// Which.
    pub lists: Lists,
    /// What the daemon answered. None: not yet.
    pub value: Option<Value>,
    /// Why there is nothing.
    pub wrong: Option<String>,
    /// The chosen row.
    pub at: usize,
    /// The command that asks for it.
    pub busy: Option<u64>,
}

/// A row of a list: its status, its text, and what is beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The status, with its character.
    pub mood: Option<Mood>,
    /// A short column before the text.
    pub before: String,
    /// The text, cut at its beginning when it is too long.
    pub text: String,
    /// On the right.
    pub after: String,
}

/// Looking for a folder.
#[derive(Debug, Clone)]
pub struct Picker {
    /// Where it looks, as a command takes it. Empty: at the top, where the
    /// computer, the connections and the vaults are.
    pub folder: String,
    /// The folders there: what is shown, and what each is called.
    pub folders: Vec<(String, String)>,
    /// The chosen row. In a folder the first one is "this folder".
    pub at: usize,
    /// It is being read.
    pub busy: Option<u64>,
    /// Why it could not be.
    pub wrong: Option<String>,
    /// The name of a new folder, while it is typed.
    pub new: Option<String>,
}

/// One entry of the list of all commands.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Its key, when it has one.
    pub key: &'static str,
    /// What it does, in words.
    pub label: String,
    /// What it does.
    pub does: Does,
}

/// What an [`Entry`] does.
#[derive(Debug, Clone)]
pub enum Does {
    /// Gives commands.
    Run(Act),
    /// Asks before it gives them.
    Sure(Vec<String>, Act),
    /// Shows a list.
    List(Lists),
    /// Shows what a command prints.
    Output(String, Vec<String>),
    /// Opens a form.
    Form(Box<Form>),
    /// Opens the setup file in the editor.
    Editor,
    /// Gives a command in the terminal below the screen: what it prints is
    /// to be copied whole.
    InTerminal(Vec<String>),
    /// Asks for a file, to say why it is synced or not.
    Why,
    /// Stops what a command does.
    StopDaemon,
    /// Goes to a tab.
    Go(Tab),
    /// Shows the keys.
    Keys,
    /// Leaves.
    Quit,
}

impl Does {
    /// The command line that does the same.
    #[must_use]
    pub fn typed(&self) -> String {
        let all = |commands: &[Vec<String>]| -> String {
            let all: Vec<String> = commands.iter().map(|args| command_line(args)).collect();
            all.join(" && ")
        };
        match self {
            Self::Run(act) | Self::Sure(_, act) => all(&act.commands),
            Self::List(lists) => command_line(&lists.args(false)),
            Self::Output(_, args) => command_line(args),
            Self::Form(form) => match &form.what {
                For::NewSync => "ferry config set sync ...",
                For::Sync(_) => "ferry config set sync ...",
                For::NewConnection | For::Connection(_) => "ferry config set connection ...",
                For::Vault => "ferry vault create ...",
                For::Repository => "ferry repo add ...",
                For::Clone => "ferry repo clone ...",
                For::RepositorySettings(_) => "ferry repo set ...",
                For::Setting(_) => "ferry settings set ...",
                For::Pick(_) => "ferry location pick ...",
            }
            .to_owned(),
            Self::Editor => "$EDITOR \"$(ferry config path)\"".to_owned(),
            Self::InTerminal(args) => command_line(args),
            Self::Why => "ferry why ...".to_owned(),
            Self::StopDaemon => "ferry daemon stop".to_owned(),
            Self::Go(_) | Self::Keys | Self::Quit => String::new(),
        }
    }
}

/// A page over the tabs.
#[derive(Debug)]
pub enum Page {
    /// A list.
    List(List),
    /// A form.
    Form(Form),
    /// Choosing a folder for the form below.
    Picker(Picker),
    /// The list of all commands.
    Commands {
        /// What is looked for.
        typed: String,
        /// The chosen row.
        at: usize,
    },
    /// The keys that work here.
    Keys {
        /// How far it is scrolled.
        top: usize,
    },
    /// One yes, or none.
    Sure {
        /// What will happen.
        lines: Vec<String>,
        /// The commands.
        does: Sure,
    },
    /// What a command printed.
    Output {
        /// Its heading.
        title: String,
        /// The text.
        text: String,
        /// How far it is scrolled.
        top: usize,
        /// The command, while it runs.
        busy: Option<u64>,
    },
    /// A command asks for a secret.
    Secret(Secret),
    /// A line is asked for.
    Typed {
        /// The question.
        question: String,
        /// The answer so far.
        typed: String,
    },
}

/// What one yes does.
#[derive(Debug)]
pub enum Sure {
    /// Gives commands.
    Run(Act),
    /// Accepts the key of a computer, and goes on setting up the
    /// connection.
    Trust(TrustKey),
}

/// The key that a computer over SSH shows.
#[derive(Debug)]
pub struct TrustKey {
    connect: Connect,
    fingerprint: String,
}

/// A question whose answer is not shown.
#[derive(Debug)]
pub struct Secret {
    /// The question.
    pub question: String,
    /// What was typed.
    pub typed: Zeroizing<String>,
    call: u64,
    answer: Option<oneshot::Sender<Hidden>>,
}

/// What can be clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// A tab.
    Tab(Tab),
    /// A row of the list of the tab or the page on top.
    Row(usize),
    /// The line that says what needs somebody.
    Next,
    /// The list of commands.
    Commands,
    /// The keys.
    Keys,
}

/// A line that is shown for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// The words.
    pub text: String,
    /// Something went wrong.
    pub wrong: bool,
    until: i64,
}

/// The whole screen.
#[derive(Debug)]
pub struct App {
    /// What the terminal can show.
    pub look: Look,
    /// What time it is.
    pub now: Now,
    /// The tab that is shown.
    pub tab: Tab,
    /// The pages over it, the last on top.
    pub pages: Vec<Page>,
    /// Whether there is a daemon.
    pub link: Link,
    /// The one that answered last.
    pub info: Option<DaemonInfo>,
    /// Why one could not be started.
    pub not_started: Option<String>,
    /// One is being started.
    pub starting: bool,
    /// How every sync is.
    pub state: State,
    /// That has arrived.
    pub knows_state: bool,
    /// What happened since the screen was last looked at.
    pub since: Option<String>,
    /// A line that is shown for a while.
    pub said: Option<Said>,
    /// Where things are, for the mouse. Written when it is drawn.
    pub hits: Vec<(Rect, Hit)>,
    /// Only what has this in its name is shown.
    pub find: String,
    /// It is being typed.
    pub finding: bool,
    loaded: BTreeMap<What, Result<Value, String>>,
    stale: BTreeMap<What, bool>,
    chosen: [String; 6],
    calls: BTreeMap<u64, Purpose>,
    progress: BTreeMap<u64, String>,
    next: u64,
    todo: Vec<Do>,
    looked_ms: i64,
    last_seen: Option<i64>,
    clicked: Option<(i64, Position)>,
    /// When a run was first seen copying, and how much it had copied then.
    speeds: BTreeMap<i64, (i64, u64)>,
}

/// The setting with the time the screen was last looked at. `app.` is for
/// what the core does not know.
const SEEN: &str = "app.screen.seen_ms";

/// How long until what can change outside of the screen is asked for again.
const LOOK_AGAIN: i64 = 10_000;

/// How long a line stays.
const SHOWN_FOR: i64 = 8_000;

const DAY: i64 = 24 * 60 * 60 * 1000;

impl App {
    /// A screen that knows nothing yet.
    #[must_use]
    pub fn new(look: Look, now: Now) -> Self {
        Self {
            look,
            now,
            tab: Tab::Syncs,
            pages: Vec::new(),
            link: Link::Looking,
            info: None,
            not_started: None,
            starting: false,
            state: State::default(),
            knows_state: false,
            since: None,
            said: None,
            hits: Vec::new(),
            find: String::new(),
            finding: false,
            loaded: BTreeMap::new(),
            stale: BTreeMap::new(),
            chosen: std::array::from_fn(|_| String::new()),
            calls: BTreeMap::new(),
            progress: BTreeMap::new(),
            next: 1,
            todo: Vec::new(),
            looked_ms: 0,
            last_seen: None,
            clicked: None,
            speeds: BTreeMap::new(),
        }
    }

    /// What is to be done now.
    pub fn take(&mut self) -> Vec<Do> {
        std::mem::take(&mut self.todo)
    }

    fn call(&mut self, args: Vec<String>, purpose: Purpose) -> u64 {
        let id = self.next;
        self.next += 1;
        self.calls.insert(id, purpose);
        self.todo.push(Do::Call(id, args));
        id
    }

    /// Something is under way that the person asked for: what it last said.
    #[must_use]
    pub fn under_way(&self) -> Option<&str> {
        let busy = |purpose: &Purpose| {
            matches!(
                purpose,
                Purpose::Act(_) | Purpose::Form { .. } | Purpose::Connect(_)
            )
        };
        let (id, _) = self.calls.iter().rev().find(|(_, purpose)| busy(purpose))?;
        Some(self.progress.get(id).map_or("working", String::as_str))
    }

    /// What was loaded, if it was.
    #[must_use]
    pub fn value(&self, what: &What) -> &Value {
        match self.loaded.get(what) {
            Some(Ok(value)) => value,
            _ => &Value::Null,
        }
    }

    /// Why something could not be loaded.
    #[must_use]
    pub fn wrong(&self, what: &What) -> Option<&str> {
        match self.loaded.get(what) {
            Some(Err(why)) => Some(why),
            _ => None,
        }
    }

    /// Whether an answer has arrived.
    #[must_use]
    pub fn knows(&self, what: &What) -> bool {
        self.loaded.contains_key(what)
    }

    fn say(&mut self, text: impl Into<String>, wrong: bool) {
        self.said = Some(Said {
            text: clean(&text.into()),
            wrong,
            until: self.now.ms + SHOWN_FOR,
        });
    }

    // ------------------------------------------------------------- loading

    /// What the tab on show is made of.
    fn needed(&self) -> Vec<What> {
        let mut all = vec![
            What::Setup,
            What::Check,
            What::Path,
            What::Runs,
            // One that has stopped needs somebody, on whatever tab they are.
            What::Repositories,
        ];
        match self.tab {
            Tab::Syncs | Tab::Activity => {}
            Tab::Connections => all.push(What::Connections),
            Tab::Vaults => all.push(What::Vaults),
            Tab::Repositories => all.extend(self.chosen().map(What::Repository)),
            Tab::Settings => all.push(What::Settings),
        }
        all
    }

    /// Asks for what is needed and not there, or out of date.
    fn load(&mut self) {
        if !matches!(self.link, Link::Up(_)) {
            return;
        }
        for what in self.needed() {
            let fresh = self.knows(&what) && !self.stale.get(&what).copied().unwrap_or(false);
            let asked = self
                .calls
                .values()
                .any(|purpose| matches!(purpose, Purpose::Load(asked) if *asked == what));
            if !fresh && !asked {
                self.stale.remove(&what);
                self.call(what.args(), Purpose::Load(what));
            }
        }
    }

    fn all_stale(&mut self) {
        for what in self.loaded.keys() {
            self.stale.insert(what.clone(), true);
        }
    }

    /// The time goes on.
    pub fn tick(&mut self, now: Now) {
        self.now = now;
        if self.said.as_ref().is_some_and(|said| said.until <= now.ms) {
            self.said = None;
        }
        if now.ms - self.looked_ms >= LOOK_AGAIN {
            self.looked_ms = now.ms;
            for what in [
                What::Setup,
                What::Check,
                What::Connections,
                What::Vaults,
                What::Repositories,
            ] {
                self.stale.insert(what, true);
            }
        }
        self.load();
    }

    /// News from the daemon.
    pub fn news(&mut self, news: News) {
        match news {
            News::Link(link) => self.linked(link),
            News::State(state) => {
                let last = |state: &State| -> Vec<Option<i64>> {
                    state
                        .syncs
                        .values()
                        .map(|sync| sync.last_run.as_ref().map(|run| run.id))
                        .collect()
                };
                if last(&state) != last(&self.state) {
                    self.stale.insert(What::Runs, true);
                }
                if state.syncs.len() != self.state.syncs.len() {
                    self.stale.insert(What::Setup, true);
                }
                let now = self.now.ms;
                let mut speeds = BTreeMap::new();
                for progress in state
                    .syncs
                    .values()
                    .filter_map(|sync| sync.progress.as_ref())
                {
                    let first = self.speeds.get(&progress.run_id).copied();
                    let first = first.unwrap_or((now, progress.bytes_done));
                    speeds.insert(progress.run_id, first);
                }
                self.speeds = speeds;
                self.state = state;
                self.knows_state = true;
                self.say_since();
            }
            News::Progress(id, text) => {
                self.progress.insert(id, clean(&text));
            }
            News::Ask(id, question, answer) => self.pages.push(Page::Secret(Secret {
                question: clean(&question),
                typed: Zeroizing::default(),
                call: id,
                answer: Some(answer),
            })),
            News::NotStarted(why) => {
                self.starting = false;
                self.not_started = Some(why);
            }
            News::Done(id, answer) => {
                self.progress.remove(&id);
                // A question of a command that has ended is no question.
                self.pages
                    .retain(|page| !matches!(page, Page::Secret(secret) if secret.call == id));
                if let Some(purpose) = self.calls.remove(&id) {
                    self.done(id, purpose, answer);
                }
            }
        }
        self.load();
    }

    fn linked(&mut self, link: Link) {
        if link == self.link {
            return;
        }
        if let Link::Up(info) = &link {
            self.info = Some((**info).clone());
            self.starting = false;
            self.not_started = None;
            self.all_stale();
            // For the line about what has happened meanwhile.
            if self.last_seen.is_none() {
                self.call(What::Settings.args(), Purpose::Load(What::Settings));
            }
        } else if matches!(self.link, Link::Up(_)) {
            self.state = State::default();
            self.knows_state = false;
        }
        self.link = link;
    }

    /// The line about what has happened, once everything for it is there,
    /// and the time to count from next.
    fn say_since(&mut self) {
        if self.last_seen.is_some() || !self.knows_state {
            return;
        }
        let (Some(Ok(settings)), Some(Ok(runs))) = (
            self.loaded.get(&What::Settings),
            self.loaded.get(&What::Runs),
        ) else {
            return;
        };
        let seen = settings
            .as_array()
            .into_iter()
            .flatten()
            .find(|setting| setting["key"] == SEEN)
            .and_then(|setting| setting["value_json"].as_str()?.parse::<i64>().ok());
        if let Some(seen) = seen {
            let (mut number, mut files) = (0, 0);
            for run in runs.as_array().into_iter().flatten() {
                if run["started_ms"].as_i64().unwrap_or(0) > seen {
                    number += 1;
                    files += files_of(run);
                }
            }
            if number > 0 {
                self.since = Some(format!(
                    "Since {}: {}, {}",
                    moment(seen, self.now),
                    count(number, "run", "runs"),
                    count(files, "file", "files"),
                ));
            }
        }
        self.last_seen = Some(seen.unwrap_or(0));
        let mut args = line("settings set --json");
        args.extend([SEEN.to_owned(), self.now.ms.to_string()]);
        self.call(args, Purpose::Nothing);
    }

    // ------------------------------------------------------------- answers

    fn done(&mut self, id: u64, purpose: Purpose, answer: Answer) {
        match purpose {
            Purpose::Nothing => {}
            Purpose::Load(what) => {
                let value = match (&what, answer.status) {
                    // No setup file yet.
                    (What::Setup, Some(5)) => Ok(Value::Array(Vec::new())),
                    // A wrong file is an answer too.
                    _ => read(&answer),
                };
                self.loaded.insert(what, value);
                self.say_since();
            }
            Purpose::Act(act) => self.acted(act, &answer),
            Purpose::Check => self.checked(id, &answer),
            Purpose::Form { then } => self.saved(id, then, &answer),
            Purpose::Connect(connect) => self.connected(connect, &answer),
            Purpose::List => {
                let value = read(&answer);
                for page in &mut self.pages {
                    if let Page::List(list) = page
                        && list.busy == Some(id)
                    {
                        list.busy = None;
                        match value {
                            Ok(value) => {
                                list.value = Some(list.lists.arranged(value));
                                list.wrong = None;
                            }
                            Err(why) => list.wrong = Some(why),
                        }
                        break;
                    }
                }
            }
            Purpose::Look => self.looked(id, &answer),
            Purpose::Made(folder) => match answer.status {
                Some(0) => self.look_in(folder),
                _ => {
                    let why = said_wrong(&answer);
                    if let Some(Page::Picker(picker)) = self.pages.last_mut() {
                        picker.busy = None;
                        picker.wrong = Some(why);
                    }
                }
            },
            Purpose::Output => {
                for page in &mut self.pages {
                    if let Page::Output { text, busy, .. } = page
                        && *busy == Some(id)
                    {
                        *busy = None;
                        *text = format!("{}{}", answer.out, answer.err);
                        if text.trim().is_empty() {
                            "It had nothing to say.".clone_into(text);
                        }
                    }
                }
                self.all_stale();
            }
        }
    }

    fn acted(&mut self, mut act: Act, answer: &Answer) {
        self.all_stale();
        // What a list on top shows may be different now.
        if let Some(Page::List(list)) = self.pages.last_mut()
            && list.busy.is_none()
        {
            let args = list.lists.args(true);
            let id = self.call(args, Purpose::List);
            if let Some(Page::List(list)) = self.pages.last_mut() {
                list.busy = Some(id);
            }
        }
        match answer.status {
            Some(0) if !act.commands.is_empty() => {
                let next = act.commands.remove(0);
                self.call(next, Purpose::Act(act));
            }
            Some(0) => {
                let text = if act.said.is_empty() {
                    answer.out.trim().lines().next().unwrap_or("").to_owned()
                } else {
                    act.said
                };
                self.say(text, false);
            }
            // A run that waits for approval, or had problems: the line on
            // top and the sync itself say it better.
            Some(20..=22) => {
                let first = answer.out.trim().lines().next().unwrap_or_default();
                self.say(first.to_owned(), true);
            }
            _ => self.say(said_wrong(answer), true),
        }
    }

    fn checked(&mut self, id: u64, answer: &Answer) {
        let Some(Page::Form(form)) = self.pages.last_mut() else {
            return;
        };
        // An older question than the one that was asked last.
        if self
            .calls
            .iter()
            .any(|(other, purpose)| *other > id && matches!(purpose, Purpose::Check))
        {
            return;
        }
        match read(answer) {
            Ok(value) => {
                form.lines = value["lines"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(clean)
                    .collect();
                form.wrong = value["mistakes"]
                    .as_array()
                    .and_then(|mistakes| mistakes.first())
                    .and_then(|mistake| mistake["what"].as_str())
                    .map(clean);
            }
            Err(why) => form.wrong = Some(why),
        }
    }

    fn form_with(&mut self, id: u64) -> Option<&mut Form> {
        self.pages.iter_mut().find_map(|page| match page {
            Page::Form(form) if form.busy == Some(id) => Some(form),
            _ => None,
        })
    }

    fn saved(&mut self, id: u64, mut then: Vec<Vec<String>>, answer: &Answer) {
        self.all_stale();
        let waits = answer.status == Some(22);
        if answer.status != Some(0) && !waits {
            let why = said_wrong(answer);
            match self.form_with(id) {
                Some(form) => {
                    form.busy = None;
                    form.wrong = Some(why);
                }
                None => self.say(why, true),
            }
            return;
        }
        if !then.is_empty() {
            let next = then.remove(0);
            let following = self.call(next, Purpose::Form { then });
            if let Some(form) = self.form_with(id) {
                form.busy = Some(following);
            }
            return;
        }
        let Some(form) = self.form_with(id) else {
            return;
        };
        let (what, name) = (form.what.clone(), form.value("name").to_owned());
        let identity = form.value("identity").to_owned();
        let kind = form.value("kind").to_owned();
        let signs_in = !matches!(form.value("sign_in"), "guest" | "anonymous");
        let secret = match kind.as_str() {
            "drive" => false,
            "webdav" => !form.value("user").is_empty(),
            _ => signs_in,
        };
        self.pages
            .retain(|page| !matches!(page, Page::Form(form) if form.busy == Some(id)));
        if waits {
            let why = read(answer)
                .ok()
                .and_then(|value| value["waits"][0]["why"].as_str().map(clean));
            self.say(
                format!("It is saved, and waits: {}", why.unwrap_or_default()),
                true,
            );
            return;
        }
        match what {
            For::NewConnection => {
                name.clone_into(&mut self.chosen[Tab::Connections.place()]);
                self.connect(Connect {
                    name,
                    step: if kind == "ssh" {
                        Step::LookAtKey
                    } else if secret {
                        Step::Secret
                    } else {
                        Step::Try
                    },
                    identity,
                    secret,
                });
            }
            For::Connection(name) => self.connect(Connect {
                name,
                step: Step::Try,
                identity,
                secret: false,
            }),
            For::NewSync | For::Sync(_) => {
                // The state names it a moment later.
                self.chosen[Tab::Syncs.place()] = name.clone();
                self.say(format!("{name} is set up."), false);
            }
            _ => self.say("Done.", false),
        }
    }

    // ------------------------------------------------ setting up a connection

    fn connect(&mut self, connect: Connect) {
        let args = match connect.step {
            Step::LookAtKey | Step::Trust => with("connection trust --json --", &connect.name),
            Step::Secret => {
                let mut args = line("secrets ask --json");
                if !connect.identity.is_empty() {
                    args.extend(["--identity".to_owned(), connect.identity.clone()]);
                }
                args.extend(["--".to_owned(), connect.name.clone()]);
                args
            }
            Step::Try => with("connection test --json --", &connect.name),
        };
        self.call(args, Purpose::Connect(connect));
    }

    fn connected(&mut self, mut connect: Connect, answer: &Answer) {
        self.all_stale();
        let after_key = if connect.secret {
            Step::Secret
        } else {
            Step::Try
        };
        match connect.step {
            Step::LookAtKey => {
                let words = said_wrong(answer);
                let shown = words
                    .split_whitespace()
                    .find(|word| word.starts_with("SHA256:"))
                    .map(|word| word.trim_end_matches(['.', ',', ':']).to_owned());
                match shown {
                    Some(fingerprint) => self.pages.push(Page::Sure {
                        lines: vec![
                            format!("{} shows this key:", connect.name),
                            String::new(),
                            fingerprint.clone(),
                            String::new(),
                            "On that computer, this shows it too:".to_owned(),
                            "ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub".to_owned(),
                            String::new(),
                            "Is it the same?".to_owned(),
                        ],
                        does: Sure::Trust(TrustKey {
                            connect,
                            fingerprint,
                        }),
                    }),
                    None if answer.status == Some(0) => {
                        connect.step = after_key;
                        self.connect(connect);
                    }
                    None => self.say(words, true),
                }
            }
            Step::Trust if answer.status == Some(0) => {
                connect.step = after_key;
                self.connect(connect);
            }
            Step::Secret if answer.status == Some(0) => {
                connect.step = Step::Try;
                self.connect(connect);
            }
            Step::Try => match read(answer) {
                Ok(report) => {
                    let ok = report["ok"] == true;
                    let summary = report["summary"].as_str().unwrap_or_default();
                    self.say(format!("{}: {summary}", connect.name), !ok);
                    if is_other_way(&report["failure"]["code"]) {
                        self.perform(other_way(&connect.name));
                    }
                }
                Err(why) => self.say(why, true),
            },
            Step::Trust | Step::Secret => self.say(said_wrong(answer), true),
        }
    }

    // ---------------------------------------------------------- the picker

    fn look_in(&mut self, folder: String) {
        let (busy, folders) = if folder.is_empty() {
            (None, self.top_folders())
        } else {
            let args = with("ls --json --", &folder);
            (Some(self.call(args, Purpose::Look)), Vec::new())
        };
        if let Some(Page::Picker(picker)) = self.pages.last_mut() {
            *picker = Picker {
                folder,
                folders,
                at: 0,
                busy,
                wrong: None,
                new: None,
            };
        }
    }

    fn top_folders(&self) -> Vec<(String, String)> {
        let mut all = vec![
            ("This computer, my folder".to_owned(), "~/".to_owned()),
            ("This computer, all of it".to_owned(), "/".to_owned()),
        ];
        for (kind, word) in [("connection", "connection"), ("vault", "vault")] {
            for name in self.names(kind) {
                all.push((format!("{name} ({word})"), format!("{name}:")));
            }
        }
        all
    }

    fn looked(&mut self, id: u64, answer: &Answer) {
        let value = read(answer);
        let Some(picker) = self.pages.iter_mut().find_map(|page| match page {
            Page::Picker(picker) if picker.busy == Some(id) => Some(picker),
            _ => None,
        }) else {
            return;
        };
        picker.busy = None;
        match value {
            Err(why) => picker.wrong = Some(why),
            Ok(value) => {
                picker.folders = value["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|entry| entry["kind"] == "folder")
                    .filter_map(|entry| entry["name"].as_str())
                    .map(|name| (clean(name), within(&picker.folder, name)))
                    .collect();
            }
        }
    }

    // ------------------------------------------------------------- choosing

    /// The names that the setup file has of a kind.
    #[must_use]
    pub fn names(&self, kind: &str) -> Vec<String> {
        self.value(&What::Setup)
            .as_array()
            .into_iter()
            .flatten()
            .filter(|table| table["kind"] == kind)
            .filter_map(|table| table["name"].as_str().map(str::to_owned))
            .collect()
    }

    /// The lines of one table of the setup file.
    #[must_use]
    pub fn table(&self, kind: &str, name: &str) -> &Value {
        self.value(&What::Setup)
            .as_array()
            .into_iter()
            .flatten()
            .find(|table| table["kind"] == kind && table["name"] == name)
            .map_or(&Value::Null, |table| &table["settings"])
    }

    /// One line of a table.
    #[must_use]
    pub fn setting(&self, kind: &str, name: &str, key: &str) -> String {
        self.table(kind, name)
            .as_array()
            .into_iter()
            .flatten()
            .find(|setting| setting["key"] == key)
            .map(|setting| clean(&crate::form::shown(&setting["value"])))
            .unwrap_or_default()
    }

    /// The syncs in the order they are shown: what needs somebody first.
    #[must_use]
    pub fn syncs(&self) -> Vec<&SyncState> {
        let mut all: Vec<&SyncState> = self.state.syncs.values().collect();
        all.sort_by_key(|sync| {
            // A sync that stands still before one that goes on.
            let stands = sync.needs.iter().any(|need| need.kind != "conflicts");
            let rank = match mood(sync) {
                Mood::Needs | Mood::Bad if stands => 0,
                Mood::Needs | Mood::Bad => 1,
                Mood::Waits => 2,
                Mood::Busy => 3,
                Mood::Fine => 4,
                Mood::Off => 5,
            };
            (rank, sync.position)
        });
        all
    }

    /// The names in the list of the tab on show.
    #[must_use]
    pub fn listed(&self) -> Vec<String> {
        let of = |what: &What, name: &dyn Fn(&Value) -> Option<String>| -> Vec<String> {
            let list = self.value(what).as_array();
            list.into_iter().flatten().filter_map(name).collect()
        };
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let mut names: Vec<String> = match self.tab {
            Tab::Syncs => self.syncs().iter().map(|sync| sync.name.clone()).collect(),
            Tab::Connections => of(&What::Connections, &|has| text(&has["name"])),
            Tab::Vaults => of(&What::Vaults, &|has| text(&has["vault"]["name"])),
            Tab::Repositories => of(&What::Repositories, &|has| text(&has["name"])),
            Tab::Activity => of(&What::Runs, &|run| {
                run["id"].as_i64().map(|id| id.to_string())
            }),
            Tab::Settings => self
                .settings()
                .into_iter()
                .map(|(label, ..)| label.to_owned())
                .collect(),
        };
        // What is in the setup file and could not be set up yet, first.
        let kind = match self.tab {
            Tab::Syncs => "sync",
            Tab::Connections => "connection",
            Tab::Vaults => "vault",
            _ => "",
        };
        let waiting = self.held(kind).into_iter().map(|(name, _)| name);
        let waiting: Vec<String> = waiting.filter(|name| !names.contains(name)).collect();
        names.splice(0..0, waiting);
        if !self.find.is_empty() && self.tab != Tab::Settings {
            let find = self.find.to_lowercase();
            names.retain(|name| {
                let shown = match self.tab {
                    Tab::Activity => self
                        .run(name)
                        .map(|run| self.name_of(run))
                        .unwrap_or_default(),
                    _ => name.clone(),
                };
                shown.to_lowercase().contains(&find)
            });
        }
        names
    }

    /// What is in the setup file and waits: its name, and why.
    #[must_use]
    pub fn held(&self, kind: &str) -> Vec<(String, String)> {
        self.value(&What::Check)["waits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|held| held["kind"] == kind)
            .filter_map(|held| {
                let text = |key: &str| held[key].as_str().map(str::to_owned);
                Some((text("name")?, clean(&text("why")?)))
            })
            .collect()
    }

    /// Why the chosen one of the tab on show is not set up yet.
    #[must_use]
    pub fn waits(&self, name: &str) -> Option<String> {
        let kind = match self.tab {
            Tab::Syncs if !self.state.syncs.values().any(|sync| sync.name == name) => "sync",
            Tab::Connections if self.entry(&What::Connections, name).is_null() => "connection",
            Tab::Vaults if self.entry(&What::Vaults, name).is_null() => "vault",
            _ => return None,
        };
        let (_, why) = self.held(kind).into_iter().find(|(held, _)| held == name)?;
        Some(why)
    }

    /// The chosen one of the tab on show.
    #[must_use]
    pub fn chosen(&self) -> Option<String> {
        let names = self.listed();
        let chosen = &self.chosen[self.tab.place()];
        names
            .iter()
            .find(|name| *name == chosen)
            .or_else(|| names.first())
            .cloned()
    }

    /// Its place in the list.
    #[must_use]
    pub fn chosen_at(&self) -> usize {
        let chosen = self.chosen();
        self.listed()
            .iter()
            .position(|name| Some(name) == chosen.as_ref())
            .unwrap_or(0)
    }

    fn choose(&mut self, at: usize) {
        if let Some(name) = self.listed().get(at) {
            name.clone_into(&mut self.chosen[self.tab.place()]);
        }
    }

    /// The chosen sync.
    #[must_use]
    pub fn sync(&self) -> Option<&SyncState> {
        let name = self.chosen()?;
        self.state.syncs.values().find(|sync| sync.name == name)
    }

    /// A run by its number.
    #[must_use]
    pub fn run(&self, id: &str) -> Option<&Value> {
        let id: i64 = id.parse().ok()?;
        self.value(&What::Runs)
            .as_array()?
            .iter()
            .find(|run| run["id"] == id)
    }

    /// What the sync of a run is called.
    #[must_use]
    pub fn name_of(&self, run: &Value) -> String {
        run["sync_id"]
            .as_i64()
            .and_then(|id| self.state.syncs.get(&id))
            .map_or_else(
                || "a sync that was removed".to_owned(),
                |sync| clean(&sync.name),
            )
    }

    /// An entry of a list that `--json` prints, by its name.
    #[must_use]
    pub fn entry(&self, what: &What, name: &str) -> &Value {
        self.value(what)
            .as_array()
            .into_iter()
            .flatten()
            .find(|has| has["name"] == name || has["vault"]["name"] == name)
            .unwrap_or(&Value::Null)
    }

    /// The syncs, vaults and locations that use a connection or a vault, by
    /// their kind and name.
    #[must_use]
    pub fn users(&self, name: &str) -> Vec<(String, String)> {
        let inside = format!("{name}:");
        let mut used: Vec<(String, String)> = Vec::new();
        for table in self.value(&What::Setup).as_array().into_iter().flatten() {
            let places = ["folders", "folder", "in"];
            let uses = table["kind"] != "connection"
                && table["settings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|setting| places.iter().any(|key| setting["key"] == *key))
                    .flat_map(|setting| match &setting["value"] {
                        Value::Array(list) => list.iter().collect(),
                        one => vec![one],
                    })
                    .filter_map(Value::as_str)
                    .any(|folder| folder.starts_with(&inside));
            if let (true, Some(kind), Some(name)) =
                (uses, table["kind"].as_str(), table["name"].as_str())
            {
                used.push((kind.to_owned(), name.to_owned()));
            }
        }
        // What is in a vault or a location on it uses it too.
        let between: Vec<String> = used
            .iter()
            .filter(|(kind, other)| kind != "sync" && other != name)
            .map(|(_, other)| other.clone())
            .collect();
        for other in between {
            for user in self.users(&other) {
                if !used.contains(&user) {
                    used.push(user);
                }
            }
        }
        used
    }

    /// How much a run copies in a second, once that can be told.
    #[must_use]
    pub fn speed(&self, progress: &ferry_wire::state::Progress) -> Option<u64> {
        let (since, before) = *self.speeds.get(&progress.run_id)?;
        let ms = u64::try_from(self.now.ms - since).ok()?;
        let bytes = progress.bytes_done.checked_sub(before)?;
        (ms >= 2000 && bytes > 0).then(|| bytes.saturating_mul(1000) / ms)
    }

    /// What is wrong with the setup file, or that it is new here.
    #[must_use]
    pub fn setup_needs(&self) -> Option<String> {
        self.value(&What::Check)["problem"].as_str().map(clean)
    }

    /// Whether what waits in the setup file waits for a person, as `ferry
    /// status` sees it: then it says which command to give. A disk that is
    /// away does not.
    #[must_use]
    pub fn asks_somebody(why: &str) -> bool {
        why.contains("'ferry ")
    }

    /// Everything that needs somebody: its name, what it is, and the
    /// command.
    #[must_use]
    pub fn needs(&self) -> Vec<(String, Option<Need>)> {
        let mut all = Vec::new();
        if self.setup_needs().is_some() {
            all.push(("Setup file".to_owned(), None));
        }
        let asks = |(_, why): &(String, String)| Self::asks_somebody(why);
        for (name, why) in self.held("sync").into_iter().filter(asks) {
            all.push((
                name,
                Some(Need {
                    kind: "setup".to_owned(),
                    words: why,
                    command: Vec::new(),
                }),
            ));
        }
        for sync in self.syncs() {
            if let Some(need) = sync.needs.first() {
                all.push((clean(&sync.name), Some(need.clone())));
            }
        }
        let repos = self.value(&What::Repositories);
        for repo in repos.as_array().into_iter().flatten() {
            if let Some(why) = repo["attention"].as_str() {
                let name = repo["name"].as_str().map(clean).unwrap_or_default();
                let need = Need {
                    kind: "repository".to_owned(),
                    words: clean(why),
                    command: with("repo status", &name),
                };
                all.push((name, Some(need)));
            }
        }
        all
    }

    /// The rows of Settings: what it is, its value, and what Enter does.
    #[must_use]
    pub fn settings(&self) -> Vec<(&'static str, String, Option<Does>)> {
        let info = self.info.as_ref();
        let of = |key: &str| {
            self.value(&What::Settings)
                .as_array()
                .into_iter()
                .flatten()
                .find(|setting| setting["key"] == key)
                .and_then(|setting| setting["value_json"].as_str())
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .map(|value| clean(&crate::form::shown(&value)))
                .unwrap_or_default()
        };
        let form = |key: &str, label: &'static str, help: &'static str| {
            let form = Form::setting(key, label, help, &of(key));
            Some(Does::Form(Box::new(form)))
        };
        let or = |text: String, other: &str| {
            if text.is_empty() {
                other.to_owned()
            } else {
                text
            }
        };
        let path = &self.value(&What::Path);
        let words = |key: &str| path[key].as_str().map(clean).unwrap_or_default();
        let setup = match self.setup_needs() {
            Some(problem) => problem,
            None if self.value(&What::Check)["waits"]
                .as_array()
                .is_some_and(|waits| !waits.is_empty()) =>
            {
                "right, and something in it waits".to_owned()
            }
            None => "right, and used".to_owned(),
        };
        vec![
            (
                "Daemon",
                info.map_or_else(String::new, |info| {
                    format!(
                        "runs since {}, ferry {}, process {}",
                        moment(info.started_ms, self.now),
                        info.version,
                        info.pid
                    )
                }),
                Some(Does::Output("How Ferry is".to_owned(), line("doctor"))),
            ),
            (
                "Passwords",
                match info.map(|info| info.secrets.as_str()) {
                    Some("keychain") => "in the login keychain",
                    Some("keyring") => "in the keyring of this desktop",
                    Some("systemd") => "in a file that systemd encrypts for you",
                    Some("file") => "in a file that only you can read, not encrypted",
                    Some("memory") => "nowhere: they are forgotten when the daemon stops",
                    _ => "nowhere yet",
                }
                .to_owned(),
                Some(Does::Output("Passwords".to_owned(), line("secrets list"))),
            ),
            ("Setup file", words("file"), Some(Does::Editor)),
            (
                "Setup file is",
                setup,
                Some(Does::Output(
                    "The setup file".to_owned(),
                    line("config check"),
                )),
            ),
            ("This computer", words("computer"), None),
            (
                "Name in conflicts",
                or(of("general.device_name"), "the computer's name"),
                form(
                    "general.device_name",
                    "Name in conflicts",
                    "A conflict copy has it in its name. Empty: the computer's name.",
                ),
            ),
            (
                "Name in commits",
                or(of("git.author_name"), "the usual one"),
                form(
                    "git.author_name",
                    "Name in commits",
                    "Empty: the usual one.",
                ),
            ),
            (
                "Address in commits",
                or(of("git.author_email"), "the usual one"),
                form(
                    "git.author_email",
                    "Address in commits",
                    "Empty: the usual one.",
                ),
            ),
            (
                "Message of commits",
                of("git.commit_message"),
                form(
                    "git.commit_message",
                    "Message of commits",
                    "{device}, {count}, {date} and {branch} are filled in. Empty: the usual one.",
                ),
            ),
        ]
    }

    /// Whether there is nothing set up at all.
    #[must_use]
    pub fn is_new(&self) -> bool {
        self.knows_state
            && self.state.syncs.is_empty()
            && self.names("sync").is_empty()
            && self.knows(&What::Setup)
            && self
                .value(&What::Setup)
                .as_array()
                .is_some_and(Vec::is_empty)
    }

    // -------------------------------------------------------------- actions

    /// What the keys do here, besides moving about: first what belongs to
    /// the chosen one, then the rest. The foot, the list of keys and the
    /// list of all commands are made from it.
    #[must_use]
    pub fn actions(&self) -> Vec<Entry> {
        let mut all = self.own_actions();
        let entry = |key, label: &str, does| Entry {
            key,
            label: label.to_owned(),
            does,
        };
        let paused = self.all_paused();
        if self.tab != Tab::Syncs {
            all.push(entry(
                "",
                "new sync",
                Does::Form(Box::new(Form::new_sync())),
            ));
        }
        if self.tab != Tab::Connections {
            let form = Box::new(Form::new_connection());
            all.push(entry("", "new connection", Does::Form(form)));
        }
        if self.tab != Tab::Vaults {
            all.push(entry("", "new vault", Does::Form(Box::new(Form::vault()))));
        }
        if self.tab != Tab::Repositories {
            let form = Box::new(Form::repository());
            all.push(entry("", "add repository", Does::Form(form)));
        }
        all.push(if paused {
            entry(
                "P",
                "let all syncs go on",
                run(vec![line("resume")], "All syncs go on."),
            )
        } else {
            entry(
                "P",
                "pause all syncs",
                run(
                    vec![line("pause")],
                    "All syncs are paused. P lets them go on.",
                ),
            )
        });
        all.push(entry("W", "why is a file synced or not", Does::Why));
        let problem = &self.value(&What::Check)["problem"];
        if problem.is_string() && self.value(&What::Check)["right"] == true {
            all.push(entry(
                "U",
                "use the setup file here",
                Does::Sure(
                    self.would_start(),
                    Act {
                        commands: vec![line("config apply --yes")],
                        said: "The setup file is used.".to_owned(),
                    },
                ),
            ));
        }
        all.push(entry("", "open the setup file in the editor", Does::Editor));
        all.push(entry(
            "",
            "sign in to Google Drive",
            Does::InTerminal(line("drive login")),
        ));
        all.push(entry(
            "",
            "sign in to GitHub",
            Does::Output("GitHub".to_owned(), line("github login")),
        ));
        all.push(entry(
            "",
            "write the last good setup file again",
            Does::Sure(
                vec![
                    "The setup file becomes the last one that was right.".to_owned(),
                    "What is there now is kept beside it as ferry.toml.before.".to_owned(),
                ],
                Act {
                    commands: vec![line("config restore")],
                    said: String::new(),
                },
            ),
        ));
        all.push(entry("", "start the daemon again", Does::StopDaemon));
        for tab in Tab::ALL {
            let key = ["1", "2", "3", "4", "5", "6"][tab.place()];
            all.push(entry(key, &format!("go to {}", tab.name()), Does::Go(tab)));
        }
        all.push(entry("?", "the keys that work here", Does::Keys));
        all.push(entry("q", "leave; the syncs go on", Does::Quit));
        all
    }

    fn would_start(&self) -> Vec<String> {
        let mut lines = vec!["This computer has not used this setup file before.".to_owned()];
        let would = self.value(&What::Check)["would"].as_array();
        lines.extend(
            would
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|what| format!("  {}", clean(what))),
        );
        lines.push("A first run deletes nothing.".to_owned());
        lines
    }

    /// Whether every sync is held.
    #[must_use]
    pub fn all_paused(&self) -> bool {
        !self.state.syncs.is_empty() && self.state.syncs.values().all(|sync| sync.paused.is_some())
    }

    fn own_actions(&self) -> Vec<Entry> {
        let mut all = Vec::new();
        let mut add = |key, label: &str, does| {
            all.push(Entry {
                key,
                label: label.to_owned(),
                does,
            });
        };
        let name = self.chosen();
        if let Some(name) = name.as_ref().filter(|name| self.waits(name).is_some()) {
            let (kind, form, new) = match self.tab {
                Tab::Syncs => {
                    let form = Form::sync(name, self.table("sync", name));
                    ("sync", Some(form), ("new sync", Form::new_sync()))
                }
                Tab::Connections => {
                    let form = Form::connection(name, self.table("connection", name));
                    let new = ("new connection", Form::new_connection());
                    ("connection", Some(form), new)
                }
                _ => ("vault", None, ("new vault", Form::vault())),
            };
            add("a", "try again", run(vec![line("config apply")], ""));
            if let Some(form) = form {
                add("e", "edit", Does::Form(Box::new(form)));
            }
            add("D", "remove", self.removal(kind, name));
            add("N", new.0, Does::Form(Box::new(new.1)));
            return all;
        }
        match (self.tab, name) {
            (Tab::Syncs, Some(name)) => {
                let Some(sync) = self.sync() else { return all };
                if sync.standing == "running" {
                    add(
                        "s",
                        "stop",
                        run(vec![with("sync stop", &name)], "It stops."),
                    );
                } else {
                    add("s", "sync now", run(vec![with("sync run", &name)], ""));
                }
                let preview = if sync.standing == "needs_approval" {
                    "review"
                } else {
                    "preview"
                };
                if let Some(vault) = locked_vault(sync) {
                    add("u", "unlock the vault", open(&vault));
                }
                add("p", preview, Does::List(Lists::Preview(name.clone())));
                if sync.conflicts > 0 {
                    add("c", "conflicts", Does::List(Lists::Conflicts(name.clone())));
                }
                let form = Form::sync(&name, self.table("sync", &name));
                add("e", "edit", Does::Form(Box::new(form)));
                add("h", "history", Does::List(Lists::History(name.clone())));
                add("t", "trash", Does::List(Lists::Trash(name.clone())));
                if sync.paused.is_some() {
                    add(
                        "z",
                        "go on",
                        run(vec![with("resume", &name)], &format!("{name} goes on.")),
                    );
                } else {
                    add(
                        "z",
                        "pause",
                        run(
                            vec![with("pause", &name)],
                            &format!("{name} is paused. z lets it go on."),
                        ),
                    );
                }
                let (word, flag, said) = if sync.standing == "off" {
                    ("turn on", "--enable", "is on")
                } else {
                    ("turn off", "--disable", "is off")
                };
                let mut args = with("sync set", &name);
                args.push(flag.to_owned());
                add("o", word, run(vec![args], &format!("{name} {said}.")));
                add(
                    "D",
                    "remove",
                    Does::Sure(
                        vec![
                            format!("Remove the sync {name}?"),
                            "No file is touched, in any folder. Its history goes.".to_owned(),
                        ],
                        Act {
                            commands: vec![with("sync remove", &name)],
                            said: format!("{name} is removed."),
                        },
                    ),
                );
                add("N", "new sync", Does::Form(Box::new(Form::new_sync())));
            }
            (Tab::Syncs, None) => {
                add("N", "new sync", Does::Form(Box::new(Form::new_sync())));
                let form = Box::new(Form::new_connection());
                add("K", "new connection", Does::Form(form));
                add("E", "open the setup file in the editor", Does::Editor);
            }
            (Tab::Connections, name) => {
                if let Some(name) = name {
                    if is_other_way(&self.entry(&What::Connections, &name)["state_code"]) {
                        add("o", "use another way to its files", other_way(&name));
                    }
                    add(
                        "t",
                        "try it",
                        Does::Output(format!("Trying {name}"), with("connection test", &name)),
                    );
                    let form = Form::connection(&name, self.table("connection", &name));
                    add("e", "edit", Does::Form(Box::new(form)));
                    if self.setting("connection", &name, "kind") != "drive" {
                        add(
                            "p",
                            "password",
                            run(
                                vec![with("secrets ask", &name), with("connection test", &name)],
                                "",
                            ),
                        );
                    }
                    add("D", "remove", self.removal("connection", &name));
                }
                let form = Box::new(Form::new_connection());
                add("N", "new connection", Does::Form(form));
            }
            (Tab::Vaults, name) => {
                if let Some(name) = name {
                    let has = self.entry(&What::Vaults, &name);
                    if has["vault"]["keep_password"] == true {
                        add(
                            "f",
                            "forget password",
                            run(vec![with("vault lock", &name)], ""),
                        );
                    } else {
                        let mut args = with("vault unlock", &name);
                        if has["unlocked"] == true {
                            add(
                                "u",
                                "lock",
                                run(
                                    vec![with("vault lock", &name)],
                                    &format!("{name} is locked."),
                                ),
                            );
                        } else {
                            add("u", "unlock", open(&name));
                        }
                        args.extend(line("--keep"));
                        add(
                            "K",
                            "keep password, so syncs open it",
                            run(vec![args], &format!("Syncs open {name} by themselves.")),
                        );
                    }
                    add("D", "remove", self.removal("vault", &name));
                }
                add("N", "new vault", Does::Form(Box::new(Form::vault())));
            }
            (Tab::Repositories, name) => {
                if let Some(name) = name {
                    add("s", "sync now", run(vec![with("repo sync", &name)], ""));
                    add(
                        "d",
                        "changes",
                        Does::Output(format!("Changes in {name}"), with("repo diff", &name)),
                    );
                    add(
                        "h",
                        "commits",
                        Does::Output(format!("Commits of {name}"), with("repo log", &name)),
                    );
                    let form = Form::repository_settings(self.entry(&What::Repositories, &name));
                    add("e", "edit", Does::Form(Box::new(form)));
                    add(
                        "D",
                        "stop syncing",
                        Does::Sure(
                            vec![
                                format!("Stop looking after {name}?"),
                                "No file is touched.".to_owned(),
                            ],
                            Act {
                                commands: vec![with("repo remove", &name)],
                                said: format!("Ferry no longer looks after {name}."),
                            },
                        ),
                    );
                }
                add("N", "add one", Does::Form(Box::new(Form::repository())));
                add("C", "clone one", Does::Form(Box::new(Form::clone_of())));
            }
            (Tab::Activity, Some(id)) => {
                if let Some(run) = self.run(&id) {
                    let files = Lists::Files {
                        sync: self.name_of(run),
                        run: run["id"].as_i64().unwrap_or(0),
                    };
                    add("Enter", "files", Does::List(files));
                }
            }
            (Tab::Settings, _) => {
                add("E", "edit the setup file", Does::Editor);
                add(
                    "L",
                    "log",
                    Does::Output("The log".to_owned(), line("daemon log")),
                );
            }
            (Tab::Activity, None) => {}
        }
        all
    }

    /// Removing something says what goes with it, and does all of it.
    fn removal(&self, kind: &str, name: &str) -> Does {
        let users = self.users(name);
        let mut lines = vec![format!("Remove {name}? No file is touched anywhere.")];
        let mut commands = Vec::new();
        for (what, word) in [
            ("sync", "sync"),
            ("vault", "vault"),
            ("location", "location"),
        ] {
            for (_, user) in users.iter().filter(|(kind, _)| kind == what) {
                lines.push(format!("  The {word} {user} goes with it."));
                commands.push(with(&format!("{what} remove"), user));
            }
        }
        if kind == "connection" {
            lines.push("  Its password is forgotten.".to_owned());
        }
        commands.push(with(&format!("{kind} remove"), name));
        Does::Sure(
            lines,
            Act {
                commands,
                said: format!("{name} is removed."),
            },
        )
    }

    /// What the keys do on a list.
    #[must_use]
    pub fn keys_of_list(&self, list: &List) -> Vec<(&'static str, String)> {
        let own: &[(&'static str, &str)] = match &list.lists {
            Lists::Preview(name) if self.waits_for_yes(name) => {
                &[("a", "approve"), ("D", "don't run")]
            }
            Lists::Preview(_) => &[("s", "sync now")],
            Lists::History(_) => &[("Enter", "files")],
            Lists::Files { .. } => &[],
            Lists::Conflicts(_) => &[
                ("1", "keep the first folder's"),
                ("2", "keep the other's"),
                ("b", "keep both"),
            ],
            Lists::Trash(_) => &[("Enter", "put back"), ("E", "empty trash")],
        };
        own.iter()
            .chain(&[("Esc", "back")])
            .map(|(key, label)| (*key, (*label).to_owned()))
            .collect()
    }

    /// Whether a sync waits for somebody to approve its changes.
    #[must_use]
    pub fn waits_for_yes(&self, name: &str) -> bool {
        self.state
            .syncs
            .values()
            .any(|sync| sync.name == name && sync.standing == "needs_approval")
    }

    // ----------------------------------------------------------------- keys

    /// A key was pressed.
    pub fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.interrupt();
            return;
        }
        if !matches!(self.link, Link::Up(_)) {
            self.key_without_daemon(key.code);
            return;
        }
        if self.pages.is_empty() {
            self.key_on_tab(key.code, ctrl);
        } else {
            self.key_on_page(key.code, ctrl);
        }
        self.load();
    }

    /// Ctrl-C: what the page on top waits for, or else the screen.
    fn interrupt(&mut self) {
        let busy = match self.pages.last() {
            Some(Page::Output { busy, .. }) => *busy,
            Some(Page::Form(form)) => form.busy,
            Some(Page::List(list)) => list.busy,
            _ => None,
        };
        self.todo.push(busy.map_or(Do::Quit, Do::Stop));
    }

    fn key_without_daemon(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('q') | KeyCode::Esc => self.todo.push(Do::Quit),
            KeyCode::Enter if !self.starting && self.link != Link::Looking => {
                self.starting = true;
                self.not_started = None;
                self.todo.push(Do::StartDaemon);
            }
            _ => {}
        }
    }

    fn key_on_tab(&mut self, code: KeyCode, ctrl: bool) {
        if self.finding {
            match code {
                KeyCode::Char(letter) if !ctrl => self.find.push(letter),
                KeyCode::Backspace => {
                    self.find.pop();
                }
                KeyCode::Esc => {
                    self.find.clear();
                    self.finding = false;
                }
                KeyCode::Enter | KeyCode::Down | KeyCode::Up => self.finding = false,
                _ => {}
            }
            return;
        }
        let last = self.listed().len().saturating_sub(1);
        let at = self.chosen_at();
        match code {
            KeyCode::Char('j') | KeyCode::Down => self.choose((at + 1).min(last)),
            KeyCode::Char('k') | KeyCode::Up => self.choose(at.saturating_sub(1)),
            KeyCode::PageDown => self.choose((at + 10).min(last)),
            KeyCode::PageUp => self.choose(at.saturating_sub(10)),
            KeyCode::Char('g') | KeyCode::Home => self.choose(0),
            KeyCode::Char('G') | KeyCode::End => self.choose(last),
            KeyCode::Tab | KeyCode::Right => self.go((self.tab.place() + 1) % 6),
            KeyCode::BackTab | KeyCode::Left => self.go((self.tab.place() + 5) % 6),
            KeyCode::Char('/') => {
                self.finding = true;
                self.find.clear();
            }
            KeyCode::Esc => self.find.clear(),
            KeyCode::Char('n') => self.next_need(),
            KeyCode::Char(':') => self.pages.push(Page::Commands {
                typed: String::new(),
                at: 0,
            }),
            KeyCode::Enter => self.enter(),
            KeyCode::Char(letter) if !ctrl => {
                let pressed = letter.to_string();
                let found = self
                    .actions()
                    .into_iter()
                    .find(|entry| entry.key == pressed);
                if let Some(entry) = found {
                    self.perform(entry.does);
                }
            }
            _ => {}
        }
    }

    fn go(&mut self, place: usize) {
        self.tab = Tab::ALL[place % Tab::ALL.len()];
        self.find.clear();
        self.finding = false;
    }

    /// To the next thing that needs somebody.
    fn next_need(&mut self) {
        let needs = self.needs();
        if needs.is_empty() {
            self.say("Nothing needs you.", false);
            return;
        }
        let repository = self.tab == Tab::Repositories;
        let here = (repository || self.tab == Tab::Syncs)
            .then(|| self.chosen())
            .flatten()
            .and_then(|name| {
                needs.iter().position(|(needy, need)| {
                    let kind = need.as_ref().is_some_and(|need| need.kind == "repository");
                    *needy == name && kind == repository
                })
            });
        let next = here.map_or(0, |at| (at + 1) % needs.len());
        let (name, need) = &needs[next];
        self.find.clear();
        let (tab, name) = match need {
            None => (Tab::Settings, "Setup file is"),
            Some(need) if need.kind == "repository" => (Tab::Repositories, name.as_str()),
            Some(_) => (Tab::Syncs, name.as_str()),
        };
        self.tab = tab;
        name.clone_into(&mut self.chosen[tab.place()]);
    }

    /// Enter on a tab: what is most likely wanted.
    fn enter(&mut self) {
        let does = match self.tab {
            Tab::Syncs => match self.sync() {
                None => {
                    // What waits is most likely to be changed.
                    let mut actions = self.own_actions().into_iter();
                    match actions.find(|entry| entry.key == "e") {
                        Some(entry) => entry.does,
                        None => Does::Form(Box::new(Form::new_sync())),
                    }
                }
                Some(sync) => {
                    let name = sync.name.clone();
                    match sync.needs.first().map(|need| need.kind.as_str()) {
                        Some("approval") => Does::List(Lists::Preview(name)),
                        Some("conflicts") => Does::List(Lists::Conflicts(name)),
                        Some("other_way") if let Some(name) = named_by(sync, "files") => {
                            other_way(&name)
                        }
                        Some("host_key") if let Some(name) = named_by(sync, "trust") => {
                            self.connect(Connect {
                                name,
                                step: Step::LookAtKey,
                                identity: String::new(),
                                secret: false,
                            });
                            return;
                        }
                        Some("folder") if let Some(name) = named_by(sync, "pick") => {
                            Does::Form(Box::new(Form::pick(&name)))
                        }
                        Some("vault") if let Some(vault) = locked_vault(sync) => open(&vault),
                        _ => Does::List(Lists::History(name)),
                    }
                }
            },
            Tab::Settings => {
                let at = self.chosen_at();
                match self.settings().swap_remove(at).2 {
                    Some(does) => does,
                    None => return,
                }
            }
            Tab::Activity => match self.own_actions().into_iter().next() {
                Some(entry) => entry.does,
                None => return,
            },
            Tab::Connections | Tab::Vaults | Tab::Repositories => {
                let actions = self.own_actions();
                let wanted = match self.tab {
                    _ if self
                        .chosen()
                        .is_some_and(|name| self.waits(&name).is_some()) =>
                    {
                        "a"
                    }
                    Tab::Connections if actions.iter().any(|entry| entry.key == "o") => "o",
                    Tab::Connections if self.chosen().is_some() => "t",
                    Tab::Repositories if self.chosen().is_some() => "d",
                    _ => "N",
                };
                match actions.into_iter().find(|entry| entry.key == wanted) {
                    Some(entry) => entry.does,
                    None => return,
                }
            }
        };
        self.perform(does);
    }

    /// Does what a key or a row stands for.
    pub fn perform(&mut self, does: Does) {
        match does {
            Does::Run(act) => self.act(act),
            Does::Sure(lines, act) => self.pages.push(Page::Sure {
                lines: lines.iter().map(|text| clean(text)).collect(),
                does: Sure::Run(act),
            }),
            Does::List(lists) => {
                let id = self.call(lists.args(true), Purpose::List);
                self.pages.push(Page::List(List {
                    lists,
                    value: None,
                    wrong: None,
                    at: 0,
                    busy: Some(id),
                }));
            }
            Does::Output(title, args) => {
                let id = self.call(args, Purpose::Output);
                self.pages.push(Page::Output {
                    title,
                    text: String::new(),
                    top: 0,
                    busy: Some(id),
                });
            }
            Does::Form(form) => self.pages.push(Page::Form(*form)),
            Does::Editor => match self.value(&What::Path)["file"].as_str() {
                Some(file) => {
                    let file = file.to_owned();
                    self.todo.push(Do::Edit(file));
                }
                None => self.say("Where the setup file is, is not known yet.", true),
            },
            Does::InTerminal(args) => self.todo.push(Do::InTerminal(args)),
            Does::Why => self.pages.push(Page::Typed {
                question: "Which file? A path of this computer, or NAME:path".to_owned(),
                typed: String::new(),
            }),
            Does::StopDaemon => {
                self.starting = true;
                self.todo.push(Do::StartDaemon);
            }
            Does::Go(tab) => self.go(tab.place()),
            Does::Keys => self.pages.push(Page::Keys { top: 0 }),
            Does::Quit => self.todo.push(Do::Quit),
        }
    }

    fn act(&mut self, mut act: Act) {
        if act.commands.is_empty() {
            return;
        }
        let first = act.commands.remove(0);
        self.call(first, Purpose::Act(act));
    }

    fn key_on_page(&mut self, code: KeyCode, ctrl: bool) {
        if code == KeyCode::Esc {
            // The new name of a folder first, then the page.
            if let Some(Page::Picker(picker)) = self.pages.last_mut()
                && picker.new.take().is_some()
            {
                return;
            }
            self.pages.pop();
            return;
        }
        match self.pages.last() {
            Some(Page::List(_)) => self.key_on_list(code),
            Some(Page::Form(_)) => self.key_on_form(code, ctrl),
            Some(Page::Picker(_)) => self.key_on_picker(code, ctrl),
            Some(Page::Commands { .. }) => self.key_on_commands(code, ctrl),
            Some(Page::Sure { .. }) => match code {
                KeyCode::Char('y' | 'Y') => self.yes(),
                KeyCode::Char('n' | 'N' | 'q') => {
                    self.pages.pop();
                }
                _ => {}
            },
            Some(Page::Secret(_)) => self.key_on_secret(code, ctrl),
            Some(Page::Typed { .. }) => self.key_on_typed(code, ctrl),
            Some(Page::Keys { .. } | Page::Output { .. }) => self.scroll(code),
            None => {}
        }
    }

    fn scroll(&mut self, code: KeyCode) {
        let Some(Page::Keys { top } | Page::Output { top, .. }) = self.pages.last_mut() else {
            return;
        };
        match code {
            KeyCode::Char('j') | KeyCode::Down => *top += 1,
            KeyCode::Char('k') | KeyCode::Up => *top = top.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => *top += 15,
            KeyCode::PageUp => *top = top.saturating_sub(15),
            KeyCode::Char('g') | KeyCode::Home => *top = 0,
            // Drawing stops it at the end.
            KeyCode::Char('G') | KeyCode::End => *top = usize::MAX / 2,
            KeyCode::Char('q' | '?') | KeyCode::Enter => {
                self.pages.pop();
            }
            _ => {}
        }
    }

    /// The editor was closed again, or why it did not open.
    pub fn edited(&mut self, wrong: Option<String>) {
        match wrong {
            Some(why) => self.say(why, true),
            None => {
                // The daemon reads the file again by itself; this shows it.
                self.all_stale();
                self.looked_ms = self.now.ms - LOOK_AGAIN + 2_500;
            }
        }
        self.load();
    }

    fn yes(&mut self) {
        let Some(Page::Sure { does, .. }) = self.pages.pop() else {
            return;
        };
        match does {
            Sure::Run(act) => self.act(act),
            Sure::Trust(TrustKey {
                mut connect,
                fingerprint,
            }) => {
                let mut args = line("connection trust --json --host-key");
                args.extend([fingerprint, "--".to_owned(), connect.name.clone()]);
                connect.step = Step::Trust;
                self.call(args, Purpose::Connect(connect));
            }
        }
    }

    fn key_on_list(&mut self, code: KeyCode) {
        let rows = self.rows_on_top();
        let Some(Page::List(list)) = self.pages.last_mut() else {
            return;
        };
        let last = rows.saturating_sub(1);
        match code {
            KeyCode::Char('j') | KeyCode::Down => list.at = (list.at + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => list.at = list.at.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => list.at = (list.at + 10).min(last),
            KeyCode::PageUp => list.at = list.at.saturating_sub(10),
            KeyCode::Char('g') | KeyCode::Home => list.at = 0,
            KeyCode::Char('G') | KeyCode::End => list.at = last,
            KeyCode::Char('q') | KeyCode::Left => {
                self.pages.pop();
            }
            KeyCode::Char('?') => self.pages.push(Page::Keys { top: 0 }),
            code => {
                let chosen = list.chosen().cloned().unwrap_or(Value::Null);
                let lists = list.lists.clone();
                // Nothing is done with what is not there yet.
                if list.busy.is_none() {
                    self.on_list(&lists, &chosen, code);
                }
            }
        }
    }

    fn on_list(&mut self, lists: &Lists, chosen: &Value, code: KeyCode) {
        let id = chosen["id"].as_i64().map(|id| id.to_string());
        match (lists, code) {
            (Lists::Preview(name), KeyCode::Char('a')) if self.waits_for_yes(name) => {
                self.pages.pop();
                let act = Act {
                    commands: vec![with("sync approve", name)],
                    said: String::new(),
                };
                self.act(act);
            }
            // What waits for a yes goes on waiting; nothing runs until then.
            (Lists::Preview(name), KeyCode::Char('D')) if self.waits_for_yes(name) => {
                self.pages.pop();
                self.say(
                    "Nothing was changed. It asks again until you approve.",
                    false,
                );
            }
            (Lists::Preview(name), KeyCode::Char('s')) if !self.waits_for_yes(name) => {
                self.pages.pop();
                let act = Act {
                    commands: vec![with("sync run", name)],
                    said: String::new(),
                };
                self.act(act);
            }
            (Lists::History(name), KeyCode::Enter | KeyCode::Right) => {
                if let Some(run) = chosen["id"].as_i64() {
                    self.perform(Does::List(Lists::Files {
                        sync: name.clone(),
                        run,
                    }));
                }
            }
            (Lists::Conflicts(_), KeyCode::Char(key @ ('1' | '2' | 'b'))) => {
                let Some(id) = id else { return };
                let keep = match key {
                    '1' => "hub",
                    '2' => "target",
                    _ => "both",
                };
                let mut args = with("sync resolve", &id);
                args.extend(["--keep".to_owned(), keep.to_owned()]);
                self.act(Act {
                    commands: vec![args],
                    said: "Resolved.".to_owned(),
                });
            }
            (Lists::Trash(name), KeyCode::Enter) => {
                let Some(id) = id else { return };
                let mut args = with("sync trash", name);
                args.extend(["--restore".to_owned(), id]);
                self.act(Act {
                    commands: vec![args],
                    said: String::new(),
                });
            }
            (Lists::Trash(name), KeyCode::Char('E')) => {
                let mut args = with("sync trash", name);
                args.push("--empty".to_owned());
                self.pages.push(Page::Sure {
                    lines: vec![
                        format!("Empty the trash of {name}?"),
                        "These files are deleted for good.".to_owned(),
                    ],
                    does: Sure::Run(Act {
                        commands: vec![args],
                        said: String::new(),
                    }),
                });
            }
            _ => {}
        }
    }

    fn key_on_form(&mut self, code: KeyCode, ctrl: bool) {
        let Some(Page::Form(form)) = self.pages.last_mut() else {
            return;
        };
        if form.busy.is_some() {
            return;
        }
        let before: Vec<String> = form
            .fields
            .iter()
            .map(|field| field.value.clone())
            .collect();
        match (code, form.row()) {
            (KeyCode::Char('s'), _) if ctrl => return self.submit(),
            (KeyCode::Char('l'), _) if ctrl => form.shows_lines = !form.shows_lines,
            (KeyCode::Char('y'), _) if ctrl => {
                let typed = form.typed();
                self.todo.push(Do::Copy(typed));
                self.say("The command is copied.", false);
                return;
            }
            (KeyCode::Char('u'), _) if ctrl => {
                if form.types()
                    && let Some(field) = form.field()
                {
                    field.value.clear();
                    form.to_end();
                }
            }
            (KeyCode::Char('w'), _) if ctrl => form.erase(true),
            (KeyCode::Char('a') | KeyCode::Home, _) if ctrl || code == KeyCode::Home => {
                form.cursor = 0;
            }
            (KeyCode::Char('e') | KeyCode::End, _) if ctrl || code == KeyCode::End => form.to_end(),
            (KeyCode::Down | KeyCode::Tab, _) => form.go(1),
            (KeyCode::Up | KeyCode::BackTab, _) => form.go(-1),
            (KeyCode::Enter, Row::Button) => return self.submit(),
            (KeyCode::Enter | KeyCode::Char(' '), Row::Options) => form.options = !form.options,
            (KeyCode::Enter | KeyCode::Char(' '), Row::AnotherFolder) => form.add_folder(),
            (KeyCode::Enter, Row::Field(at)) => {
                if form.fields[at].takes == Takes::Folder {
                    let now = form.fields[at].value.trim().to_owned();
                    self.pages.push(Page::Picker(Picker {
                        folder: String::new(),
                        folders: Vec::new(),
                        at: 0,
                        busy: None,
                        wrong: None,
                        new: None,
                    }));
                    self.look_in(now);
                    return;
                }
                form.go(1);
            }
            (KeyCode::Left, _) if form.types() => form.cursor = form.cursor.saturating_sub(1),
            (KeyCode::Right, _) if form.types() => {
                let length = form.field().map_or(0, |field| field.value.chars().count());
                form.cursor = (form.cursor + 1).min(length);
            }
            (KeyCode::Left, _) => form.turn(-1),
            (KeyCode::Right, _) => form.turn(1),
            (KeyCode::Char(' '), Row::Field(_)) if !form.types() => form.turn(1),
            (KeyCode::Backspace, _) => form.erase(false),
            (KeyCode::Char(letter), _) if !ctrl => form.write(&letter.to_string()),
            _ => {}
        }
        self.check_if_changed(&before);
    }

    /// Asks the daemon what a changed form would write.
    fn check_if_changed(&mut self, before: &[String]) {
        let Some(Page::Form(form)) = self.pages.last() else {
            return;
        };
        let changed = !form
            .fields
            .iter()
            .map(|field| &field.value)
            .eq(before.iter());
        if changed && let Some(args) = form.check() {
            self.call(args, Purpose::Check);
        }
    }

    fn submit(&mut self) {
        let Some(Page::Form(form)) = self.pages.last_mut() else {
            return;
        };
        if let Some(missing) = form.missing() {
            form.wrong = Some(format!("{missing} is needed."));
            if let Some(at) = form
                .rows()
                .iter()
                .position(|row| matches!(row, Row::Field(at) if form.fields[*at].label == missing))
            {
                form.at = at;
                form.to_end();
            }
            return;
        }
        let mut commands = form.commands();
        if commands.is_empty() {
            self.pages.pop();
            return;
        }
        form.wrong = None;
        let mut first = commands.remove(0);
        if first[0] == "config" {
            first.push("--json".to_owned());
        }
        let id = self.call(first, Purpose::Form { then: commands });
        if let Some(Page::Form(form)) = self.pages.last_mut() {
            form.busy = Some(id);
        }
    }

    fn key_on_picker(&mut self, code: KeyCode, ctrl: bool) {
        let Some(Page::Picker(picker)) = self.pages.last_mut() else {
            return;
        };
        if let Some(name) = &mut picker.new {
            match code {
                KeyCode::Char(letter) if !ctrl => name.push(letter),
                KeyCode::Backspace => {
                    name.pop();
                }
                KeyCode::Enter if !name.trim().is_empty() => {
                    let folder = within(&picker.folder, name.trim());
                    picker.new = None;
                    let id = self.call(
                        with("mkdir --json --", &folder),
                        Purpose::Made(folder.clone()),
                    );
                    if let Some(Page::Picker(picker)) = self.pages.last_mut() {
                        picker.busy = Some(id);
                    }
                }
                _ => {}
            }
            return;
        }
        let top = picker.folder.is_empty();
        // In a folder the first row is the folder itself.
        let last = (picker.folders.len() + usize::from(!top)).saturating_sub(1);
        match code {
            KeyCode::Char('j') | KeyCode::Down => picker.at = (picker.at + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => picker.at = picker.at.saturating_sub(1),
            KeyCode::PageDown => picker.at = (picker.at + 10).min(last),
            KeyCode::PageUp => picker.at = picker.at.saturating_sub(10),
            KeyCode::Left | KeyCode::Backspace | KeyCode::Char('h') if !top => {
                let up = above(&picker.folder);
                self.look_in(up);
            }
            KeyCode::Char('n') if !top => picker.new = Some(String::new()),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                if picker.at == 0 && !top {
                    if code != KeyCode::Enter {
                        return;
                    }
                    let folder = picker.folder.clone();
                    self.pages.pop();
                    self.picked(&folder);
                } else if let Some((_, folder)) =
                    picker.folders.get(picker.at - usize::from(!top)).cloned()
                {
                    self.look_in(folder);
                }
            }
            _ => {}
        }
    }

    /// A folder was chosen for the field that has the keys.
    fn picked(&mut self, folder: &str) {
        let Some(Page::Form(form)) = self.pages.last_mut() else {
            return;
        };
        let before: Vec<String> = form
            .fields
            .iter()
            .map(|field| field.value.clone())
            .collect();
        if let Some(field) = form.field() {
            // `~/a/` and `~/a` are one folder; `~/` and `/` stay.
            folder.clone_into(&mut field.value);
        }
        form.go(1);
        self.check_if_changed(&before);
    }

    /// The entries of the list of all commands that fit what was typed, the
    /// closest first. A line that fits none is a command of its own.
    #[must_use]
    pub fn found(&self, typed: &str) -> Vec<Entry> {
        let wanted = typed.trim().to_lowercase();
        let mut all: Vec<(usize, Entry)> = self
            .actions()
            .into_iter()
            .filter_map(|entry| {
                let label = entry.label.to_lowercase();
                let command = entry.does.typed().to_lowercase();
                let rank = if label.starts_with(&wanted) {
                    0
                } else if label.contains(&wanted) {
                    1
                } else if command.contains(&wanted) {
                    2
                } else if scattered(&label, &wanted) {
                    3
                } else {
                    return None;
                };
                Some((rank, entry))
            })
            .collect();
        all.sort_by_key(|(rank, _)| *rank);
        let mut all: Vec<Entry> = all.into_iter().map(|(_, entry)| entry).collect();
        let line = typed.trim();
        let line = line.strip_prefix("ferry ").unwrap_or(line);
        if let Some(args) = words::split_line(line).filter(|args| !args.is_empty())
            && (all.is_empty() || typed.trim().starts_with("ferry ") || args.len() > 1)
        {
            let here = args[0] != "daemon";
            if here {
                all.push(Entry {
                    key: "",
                    label: format!("run: {}", command_line(&args)),
                    does: Does::Output(command_line(&args), args),
                });
            }
        }
        all
    }

    fn key_on_commands(&mut self, code: KeyCode, ctrl: bool) {
        let Some(Page::Commands { typed, at }) = self.pages.last() else {
            return;
        };
        let found = self.found(typed);
        let chosen = found.get(*at).cloned();
        let last = found.len().saturating_sub(1);
        let Some(Page::Commands { typed, at }) = self.pages.last_mut() else {
            return;
        };
        match code {
            KeyCode::Char('y') if ctrl => {
                if let Some(entry) = chosen {
                    let command = entry.does.typed();
                    if command.is_empty() {
                        self.say("No command does that.", false);
                    } else {
                        self.todo.push(Do::Copy(command));
                        self.say("The command is copied.", false);
                    }
                }
            }
            KeyCode::Char('u') if ctrl => {
                typed.clear();
                *at = 0;
            }
            KeyCode::Char(letter) if !ctrl => {
                typed.push(letter);
                *at = 0;
            }
            KeyCode::Backspace => {
                typed.pop();
                *at = 0;
            }
            KeyCode::Down | KeyCode::Tab => *at = (*at + 1).min(last),
            KeyCode::Up | KeyCode::BackTab => *at = at.saturating_sub(1),
            KeyCode::PageDown => *at = (*at + 10).min(last),
            KeyCode::PageUp => *at = at.saturating_sub(10),
            KeyCode::Enter => {
                if let Some(entry) = chosen {
                    self.pages.pop();
                    self.perform(entry.does);
                }
            }
            _ => {}
        }
    }

    fn key_on_secret(&mut self, code: KeyCode, ctrl: bool) {
        let Some(Page::Secret(secret)) = self.pages.last_mut() else {
            return;
        };
        match code {
            KeyCode::Char('u') if ctrl => secret.typed.clear(),
            KeyCode::Char(letter) if !ctrl => secret.typed.push(letter),
            KeyCode::Backspace => {
                secret.typed.pop();
            }
            KeyCode::Enter => {
                let text = std::mem::take(&mut *secret.typed);
                if let Some(answer) = secret.answer.take() {
                    let _ = answer.send(Hidden::from(text));
                }
                self.pages.pop();
            }
            _ => {}
        }
    }

    fn key_on_typed(&mut self, code: KeyCode, ctrl: bool) {
        let Some(Page::Typed { typed, .. }) = self.pages.last_mut() else {
            return;
        };
        match code {
            KeyCode::Char('u') if ctrl => typed.clear(),
            KeyCode::Char(letter) if !ctrl => typed.push(letter),
            KeyCode::Backspace => {
                typed.pop();
            }
            KeyCode::Enter if !typed.trim().is_empty() => {
                let file = typed.trim().to_owned();
                self.pages.pop();
                self.perform(Does::Output(format!("Why {file}"), with("why --", &file)));
            }
            _ => {}
        }
    }

    /// Text was pasted.
    pub fn paste(&mut self, text: &str) {
        let one_line: String = text.trim().chars().filter(|c| !c.is_control()).collect();
        match self.pages.last_mut() {
            Some(Page::Form(form)) if form.busy.is_none() => {
                let before: Vec<String> = form
                    .fields
                    .iter()
                    .map(|field| field.value.clone())
                    .collect();
                form.write(&one_line);
                self.check_if_changed(&before);
            }
            Some(Page::Commands { typed, at }) => {
                typed.push_str(&one_line);
                *at = 0;
            }
            Some(Page::Typed { typed, .. }) => typed.push_str(&one_line),
            // A password keeps every letter it has, but for the line end.
            Some(Page::Secret(secret)) => {
                secret.typed.push_str(text.trim_end_matches(['\r', '\n']));
            }
            Some(Page::Picker(Picker {
                new: Some(name), ..
            })) => name.push_str(&one_line),
            None if self.finding => self.find.push_str(&one_line),
            _ => {}
        }
    }

    // ---------------------------------------------------------------- mouse

    fn rows_on_top(&self) -> usize {
        match self.pages.last() {
            None => self.listed().len(),
            Some(Page::List(list)) => list.length(),
            Some(Page::Picker(picker)) => {
                picker.folders.len() + usize::from(!picker.folder.is_empty())
            }
            Some(Page::Commands { typed, .. }) => self.found(typed).len(),
            Some(Page::Form(form)) => form.rows().len(),
            _ => 0,
        }
    }

    fn put(&mut self, row: usize) {
        if row >= self.rows_on_top() {
            return;
        }
        match self.pages.last_mut() {
            None => self.choose(row),
            Some(Page::List(List { at, .. }) | Page::Commands { at, .. }) => *at = row,
            Some(Page::Picker(picker)) => picker.at = row,
            Some(Page::Form(form)) => {
                form.at = row;
                form.to_end();
            }
            _ => {}
        }
    }

    /// The mouse did something.
    pub fn mouse(&mut self, mouse: MouseEvent) {
        if !matches!(self.link, Link::Up(_)) {
            return;
        }
        let at = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollDown => self.key(KeyCode::Down.into()),
            MouseEventKind::ScrollUp => self.key(KeyCode::Up.into()),
            MouseEventKind::Down(MouseButton::Left) => {
                let hit = self.hits.iter().rev().find(|(area, _)| area.contains(at));
                let Some((_, hit)) = hit.copied() else { return };
                let twice = self
                    .clicked
                    .is_some_and(|(when, before)| before == at && self.now.ms - when < 500);
                self.clicked = Some((self.now.ms, at));
                let on_tab = self.pages.is_empty();
                match hit {
                    Hit::Row(row) => {
                        self.put(row);
                        // What a form offers is pressed, not chosen.
                        let pressed = matches!(self.pages.last(), Some(Page::Form(form))
                            if !form.types());
                        if pressed
                            && !matches!(self.pages.last(), Some(Page::Form(form))
                            if matches!(form.row(), Row::Field(_)))
                        {
                            self.key(KeyCode::Enter.into());
                        } else if pressed {
                            self.key(KeyCode::Right.into());
                        } else if twice {
                            self.clicked = None;
                            self.key(KeyCode::Enter.into());
                        }
                    }
                    Hit::Tab(tab) if on_tab => self.go(tab.place()),
                    Hit::Next if on_tab => self.next_need(),
                    Hit::Commands if on_tab => self.key(KeyCode::Char(':').into()),
                    Hit::Keys if on_tab => self.key(KeyCode::Char('?').into()),
                    _ => {}
                }
                self.load();
            }
            _ => {}
        }
    }
}

fn run(commands: Vec<Vec<String>>, said: &str) -> Does {
    Does::Run(Act {
        commands,
        said: said.to_owned(),
    })
}

/// Whether all letters of `wanted` are in `text` in their order.
fn scattered(text: &str, wanted: &str) -> bool {
    let mut letters = text.chars();
    wanted
        .chars()
        .all(|wanted| letters.any(|letter| letter == wanted))
}

/// A folder in another one, as a command takes it.
fn within(folder: &str, name: &str) -> String {
    if folder.ends_with(['/', ':']) {
        format!("{folder}{name}")
    } else {
        format!("{folder}/{name}")
    }
}

/// The folder a folder is in. Empty: at the top, where the places are.
fn above(folder: &str) -> String {
    if folder == "/" || folder == "~/" || folder == "~" || folder.ends_with(':') {
        return String::new();
    }
    let folder = folder.trim_end_matches('/');
    match folder.rfind('/') {
        Some(0) => "/".to_owned(),
        Some(1) if folder.starts_with("~/") => "~/".to_owned(),
        Some(at) => folder[..at].to_owned(),
        None => folder
            .find(':')
            .map_or_else(String::new, |at| folder[..=at].to_owned()),
    }
}

/// What a command printed as JSON, or what it said instead.
fn read(answer: &Answer) -> Result<Value, String> {
    serde_json::from_str(&answer.out).map_err(|_| said_wrong(answer))
}

/// What a command said when it failed, in one line and without its code.
fn said_wrong(answer: &Answer) -> String {
    let err = answer.err.trim();
    if let Ok(value) = serde_json::from_str::<Value>(err)
        && let Some(message) = value["error"]["message"].as_str()
    {
        return clean(message);
    }
    let text = err.lines().next().unwrap_or_default();
    let text = text.strip_prefix("ferry: ").unwrap_or(text);
    let text = match text.rfind(" [") {
        Some(at) if text.ends_with(']') => &text[..at],
        _ => text,
    };
    if text.is_empty() {
        "It did not work, and the command does not say why.".to_owned()
    } else {
        clean(text)
    }
}

/// How many files a run copied, both ways.
#[must_use]
pub fn files_of(run: &Value) -> i64 {
    let of = |key: &str| run["counts"][key].as_i64().unwrap_or(0);
    of("files_to_target") + of("files_to_hub")
}

/// The status of a sync.
#[must_use]
pub fn mood(sync: &SyncState) -> Mood {
    if sync.standing == "running" {
        return Mood::Busy;
    }
    if let Some(need) = sync.needs.first() {
        return if need.kind == "failed" {
            Mood::Bad
        } else {
            Mood::Needs
        };
    }
    if sync.standing == "off" || sync.paused.is_some() {
        return Mood::Off;
    }
    match sync.standing.as_str() {
        "waiting" | "overdue" => Mood::Waits,
        _ => Mood::Fine,
    }
}

/// The status of a run.
#[must_use]
pub fn mood_of_run(run: &Value) -> Mood {
    match run["result"].as_str() {
        None => Mood::Busy,
        Some("done") => Mood::Fine,
        Some("waiting") => Mood::Waits,
        Some("failed") => Mood::Bad,
        Some(_) => Mood::Needs,
    }
}

/// How a run ended, in words.
#[must_use]
pub fn result_words(run: &Value) -> &'static str {
    match run["result"].as_str() {
        None => "running",
        Some("done") => "done",
        Some("done_with_issues") => "done with problems",
        Some("stopped_by_guard") => "needs approval",
        Some("waiting") => "waited",
        Some(_) => "failed",
    }
}

/// What a run did, in few words.
#[must_use]
pub fn did(run: &Value) -> String {
    let of = |key: &str| run["counts"][key].as_i64().unwrap_or(0);
    let mut parts = Vec::new();
    for (number, word) in [
        (files_of(run), "copied"),
        (of("trashed"), "deleted"),
        (of("renamed"), "renamed"),
        (of("conflicts"), "in conflict"),
        (of("failed"), "failed"),
    ] {
        if number > 0 {
            parts.push(format!("{number} {word}"));
        }
    }
    if parts.is_empty() {
        "no changes".to_owned()
    } else {
        parts.join(", ")
    }
}

impl Lists {
    /// The command that prints it, for this program or for a person.
    #[must_use]
    pub fn args(&self, json: bool) -> Vec<String> {
        let mut args = match self {
            Self::Preview(name) => {
                let mut args = with("sync plan", name);
                if json {
                    args.extend(line("--limit 2000"));
                }
                args
            }
            Self::History(name) => {
                let mut args = with("sync history", name);
                if json {
                    args.extend(line("--limit 400"));
                }
                args
            }
            Self::Files { sync, run } => {
                let mut args = with("sync history", sync);
                args.extend(["--run".to_owned(), run.to_string()]);
                args
            }
            Self::Conflicts(name) => with("sync conflicts", name),
            Self::Trash(name) => with("sync trash", name),
        };
        if json {
            args.push("--json".to_owned());
        }
        args
    }

    /// Its heading.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Preview(name) => format!("{name}: what a run would do"),
            Self::History(name) => format!("{name}: its runs"),
            Self::Files { sync, run } => format!("{sync}: run {run}"),
            Self::Conflicts(name) => format!("{name}: conflicts"),
            Self::Trash(name) => format!("{name}: trash"),
        }
    }

    /// The answer with its rows in the order they are shown.
    fn arranged(&self, value: Value) -> Value {
        let mut value = value;
        match self {
            Self::Preview(_) => {
                let mut items = Vec::new();
                for target in value["targets"].as_array_mut().into_iter().flatten() {
                    let folder = target["target"].clone();
                    if let Value::Array(own) = target["items"].take() {
                        for mut item in own {
                            item["folder"] = folder.clone();
                            items.push(item);
                        }
                    }
                }
                // What is deleted first, and the largest first.
                items.sort_by_key(|item| {
                    let rank = match item["action"].as_str() {
                        Some("trash" | "delete" | "remove_dir") => 0,
                        Some("conflict") => 1,
                        _ => 2,
                    };
                    (rank, std::cmp::Reverse(item["bytes"].as_u64()))
                });
                value["rows"] = Value::Array(items);
                value
            }
            _ => value,
        }
    }
}

impl List {
    fn rows(&self) -> &[Value] {
        let value = self.value.as_ref().unwrap_or(&Value::Null);
        let rows = match self.lists {
            Lists::Preview(_) => &value["rows"],
            _ => value,
        };
        rows.as_array().map_or(&[], Vec::as_slice)
    }

    /// How many rows it has.
    #[must_use]
    pub fn length(&self) -> usize {
        self.rows().len()
    }

    fn chosen(&self) -> Option<&Value> {
        self.rows().get(self.at)
    }

    /// What is said above the rows.
    #[must_use]
    pub fn head(&self, now: Now) -> Vec<(Option<Mood>, String)> {
        let mut head = Vec::new();
        let value = self.value.as_ref().unwrap_or(&Value::Null);
        match &self.lists {
            Lists::Preview(_) => {
                for target in value["targets"].as_array().into_iter().flatten() {
                    let folder = clean(target["target"].as_str().unwrap_or_default());
                    if let Some(waiting) = target["waiting"].as_str() {
                        head.push((
                            Some(Mood::Waits),
                            format!("{folder} cannot be looked at now: {}", clean(waiting)),
                        ));
                        continue;
                    }
                    let of = |key: &str| target["summary"][key].as_u64().unwrap_or(0);
                    head.push((
                        None,
                        format!(
                            "{folder} gets {} ({}), gives {} ({}), loses {} of {}",
                            of("copy_to_target"),
                            size(of("bytes_to_target")),
                            of("copy_to_hub"),
                            size(of("bytes_to_hub")),
                            of("removes_on_target"),
                            of("target_files"),
                        ),
                    ));
                    for guard in target["guards"].as_array().into_iter().flatten() {
                        let words = guard["message"].as_str().unwrap_or_default();
                        head.push((Some(Mood::Needs), clean(words)));
                    }
                    let more = target["items_not_shown"].as_u64().unwrap_or(0);
                    if more > 0 {
                        head.push((None, format!("{more} more are not in this list.")));
                    }
                }
            }
            Lists::Conflicts(_) => {
                if let Some(chosen) = self.chosen() {
                    for (key, side, label) in [
                        ("1", "hub", "first folder"),
                        ("2", "target", "other folder"),
                    ] {
                        let version = &chosen[side];
                        let size = version["size"].as_u64().map(size);
                        let at = version["modified_ms"].as_i64().map(|at| moment(at, now));
                        let parts: Vec<String> = size.into_iter().chain(at).collect();
                        let parts = if parts.is_empty() {
                            "not there any more".to_owned()
                        } else {
                            parts.join(", ")
                        };
                        head.push((None, format!("{key}  {label}: {parts}")));
                    }
                }
            }
            Lists::Trash(_) => head.push((
                None,
                "What runs deleted or replaced. Enter puts one back where it was.".to_owned(),
            )),
            _ => {}
        }
        head
    }

    /// What is said when there are no rows.
    #[must_use]
    pub const fn nothing(&self) -> &'static str {
        match self.lists {
            Lists::Preview(_) => "Nothing to do: the folders are the same.",
            Lists::History(_) => "It has never run.",
            Lists::Files { .. } => "This run changed nothing.",
            Lists::Conflicts(_) => "No conflicts.",
            Lists::Trash(_) => "The trash is empty.",
        }
    }

    /// The rows from one on, as they are drawn.
    #[must_use]
    pub fn lines(&self, from: usize, number: usize, now: Now) -> Vec<Line> {
        let text = |value: &Value| clean(value.as_str().unwrap_or_default());
        let rows = self.rows().iter().skip(from).take(number);
        rows.map(|row| match &self.lists {
            Lists::Preview(_) | Lists::Files { .. } => {
                let (mood, word) = match row["action"].as_str().unwrap_or_default() {
                    "copy" => (None, "copy"),
                    "trash" | "remove_dir" => (Some(Mood::Needs), "delete"),
                    "delete" => (Some(Mood::Bad), "delete"),
                    "rename" => (None, "rename"),
                    "create_dir" => (None, "folder"),
                    "conflict" => (Some(Mood::Needs), "conflict"),
                    "skip" => (Some(Mood::Off), "left out"),
                    _ => (None, "note"),
                };
                let failed = row["state"] == "failed";
                let side = match row["side"].as_str() {
                    Some("hub") => "in the first folder".to_owned(),
                    Some(_) if row["folder"].is_string() => {
                        format!("in {}", text(&row["folder"]))
                    }
                    Some(_) => "in the other folder".to_owned(),
                    None => String::new(),
                };
                let bytes = row["bytes"].as_u64().filter(|bytes| *bytes > 0);
                let after = if failed {
                    text(&row["error_message"])
                } else {
                    bytes
                        .map(size)
                        .into_iter()
                        .chain([side])
                        .collect::<Vec<_>>()
                        .join("  ")
                };
                Line {
                    mood: if failed { Some(Mood::Bad) } else { mood },
                    before: word.to_owned(),
                    text: text(&row["path"]),
                    after,
                }
            }
            Lists::History(_) => Line {
                mood: Some(mood_of_run(row)),
                before: moment(row["started_ms"].as_i64().unwrap_or(0), now),
                text: result_words(row).to_owned(),
                after: did(row),
            },
            Lists::Conflicts(_) => Line {
                mood: Some(Mood::Needs),
                before: String::new(),
                text: text(&row["path"]),
                after: row["raised_ms"]
                    .as_i64()
                    .map(|at| format!("since {}", moment(at, now)))
                    .unwrap_or_default(),
            },
            Lists::Trash(_) => Line {
                mood: None,
                before: moment(row["trashed_ms"].as_i64().unwrap_or(0), now),
                text: text(&row["original_path"]),
                after: format!(
                    "{}  {}",
                    row["size"].as_u64().map(size).unwrap_or_default(),
                    if row["side"] == "hub" {
                        "first folder"
                    } else {
                        "other folder"
                    }
                ),
            },
        })
        .collect()
    }
}

/// How long a run took.
#[must_use]
pub fn took(run: &Value) -> Option<String> {
    let of = |key: &str| run[key].as_i64();
    Some(lasting(of("ended_ms")? - of("started_ms")?))
}

/// What a sync did in each of the last 24 hours, the oldest first: `None`
/// for no run, and otherwise how many files, or that something went wrong.
#[must_use]
pub fn day(runs: &Value, sync_id: i64, now: Now) -> [Option<Result<i64, ()>>; 24] {
    let mut hours = [None; 24];
    for run in runs.as_array().into_iter().flatten() {
        let ago = now.ms - run["started_ms"].as_i64().unwrap_or(0);
        if run["sync_id"] != sync_id || !(0..DAY).contains(&ago) {
            continue;
        }
        let at = 23 - usize::try_from(ago / (DAY / 24)).unwrap_or(23).min(23);
        let wrong = matches!(mood_of_run(run), Mood::Bad | Mood::Needs);
        hours[at] = Some(match hours[at] {
            _ if wrong => Err(()),
            Some(Ok(files)) => Ok(files + files_of(run)),
            Some(Err(())) => Err(()),
            None => Ok(files_of(run)),
        });
    }
    hours
}

//! `ferry status`: what needs a person, what waits, and that the rest is
//! fine (SPEC §28.8).
//!
//! It tells what is known, and asks no server.

use std::sync::Arc;
use std::time::Duration;

use ferry_config::{Problem, Standing};
use ferry_daemon::folders::Known;
use ferry_daemon::now_ms;
use ferry_ffi::{Core, SyncTrigger, error_words};
use ferry_wire::state::{Need, Paused, SyncState};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::{
    EXIT_BUSY, EXIT_NO_DAEMON, EXIT_SYNC_FAILED, EXIT_SYNC_ISSUES, EXIT_SYNC_STOPPED, Failure,
};
use crate::{Command, action, out};

const FLAGS: &[Flag] = &[
    Flag::switch("all", "every sync, also those that are fine"),
    Flag::switch(
        SHORT,
        "one line for a shell prompt, and nothing when all is well",
    ),
    Flag::switch("watch", "keep it up to date, until interrupted"),
];

/// With this flag the command waits for nobody.
pub(crate) const SHORT: &str = "short";

pub(crate) const COMMAND: Command = Command {
    name: "status",
    summary: "what needs you, what waits, and whether the daemon runs",
    about: "What needs you is on top, each with the command that deals with it. The exit status\n\
            is 0 when nothing does, 20 for problems or conflicts, 21 when a sync needs approval,\n\
            23 when one failed, and 25 when no daemon runs and there are syncs for it to run.\n\
            The highest one counts. Waiting is 0: it clears by itself.",
    actions: &[action!("", "", "say how the syncs are", FLAGS, run)],
};

/// How often `--watch` looks.
const LOOK: Duration = Duration::from_secs(1);

const MINUTE_MS: i64 = 60_000;

/// What `status` prints.
#[derive(Serialize, PartialEq)]
struct Status {
    /// `None`: no daemon runs.
    daemon: Option<Running>,
    /// There are syncs that run only while a daemon does.
    wants_daemon: bool,
    needs_you: usize,
    waiting: usize,
    fine: usize,
    /// All syncs are paused.
    paused: Option<Paused>,
    setup: Setup,
    repositories: Vec<Repository>,
    syncs: Vec<SyncState>,
}

#[derive(Serialize, PartialEq)]
struct Running {
    pid: u32,
    started_ms: i64,
}

/// What of the setup file matters here.
#[derive(Serialize, PartialEq)]
struct Setup {
    file: String,
    /// What needs a person about it.
    needs: Vec<Need>,
    /// The syncs of a file that is new to this computer, which would start
    /// here once it is used.
    would_start: Vec<String>,
    /// What could not be set up yet, and clears by itself.
    waits: Vec<String>,
}

#[derive(Serialize, PartialEq)]
struct Repository {
    name: String,
    need: Need,
}

fn need(kind: &str, words: impl Into<String>, command: &[&str]) -> Need {
    Need {
        kind: kind.to_owned(),
        words: words.into(),
        command: command.iter().map(|word| (*word).to_owned()).collect(),
    }
}

impl Setup {
    fn of(app: &App) -> Self {
        let mut setup = Self {
            file: app.setup.place().file.to_string_lossy().into_owned(),
            needs: Vec::new(),
            would_start: Vec::new(),
            waits: Vec::new(),
        };
        match app.setup.look() {
            Standing::Wrong(Problem::New) => {
                setup.would_start = would_start(app);
                let words = match setup.would_start.as_slice() {
                    [] => "the setup file is new to this computer".to_owned(),
                    names => format!(
                        "the setup file is new to this computer. It would start {}",
                        names.join(", ")
                    ),
                };
                setup
                    .needs
                    .push(need("setup_new", words, &["config", "apply", "--yes"]));
            }
            Standing::Wrong(problem) => {
                let words = problem.to_string();
                setup.needs.push(need("setup", words, &["config", "check"]));
            }
            _ => {}
        }
        for held in app.setup.held() {
            // Its words name the command where a person has to do something.
            if held.why.contains("'ferry ") {
                let words = held.to_string();
                setup
                    .needs
                    .push(need("setup_waits", words, &["config", "apply"]));
            } else {
                setup.waits.push(held.to_string());
            }
        }
        setup
    }
}

/// The names of the syncs that a file this computer has not used would run
/// here.
fn would_start(app: &App) -> Vec<String> {
    let place = app.setup.place();
    let text = app.setup.text().ok().flatten().unwrap_or_default();
    ferry_config::read(&text, &place.home)
        .map(|setup| {
            let here = |sync: &ferry_config::Sync| sync.enabled && sync.is_for(&place.computer);
            let syncs = setup.syncs.iter().filter(|(_, sync)| here(sync));
            let syncs = syncs.map(|(name, _)| name.clone());
            let repositories = setup.repositories.iter();
            let repositories = repositories.filter(|(_, repo)| repo.is_for(&place.computer));
            syncs
                .chain(repositories.map(|(name, _)| name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// How a sync is put: in front, in the middle, or as a number.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Needs,
    Waiting,
    Fine,
}

fn group(sync: &SyncState) -> Group {
    if !sync.needs.is_empty() {
        Group::Needs
    } else if sync.standing == "waiting" && sync.paused.is_none() {
        Group::Waiting
    } else {
        Group::Fine
    }
}

/// Whether nobody is needed for it.
fn by_itself(trigger: &SyncTrigger) -> bool {
    !matches!(
        trigger,
        SyncTrigger::Manual | SyncTrigger::OnOpen | SyncTrigger::Automation
    )
}

async fn read(app: &App, core: &Core, known: &Known) -> Result<Status, Failure> {
    let syncs = ferry_daemon::state::read(core, known).await?;
    let setup = Setup::of(app);
    let repos = core.repos().await?;
    let mut wants_daemon = false;
    for repo in &repos {
        wants_daemon |= core.repo_when(repo.id)?.iter().any(by_itself);
    }
    let repositories: Vec<Repository> = repos
        .into_iter()
        .filter_map(|repo| {
            let code = repo.attention?;
            let words = error_words(code.clone()).unwrap_or(code);
            Some(Repository {
                need: need("repository", words, &["repo", "status", &repo.name]),
                name: repo.name,
            })
        })
        .collect();
    let count = |wanted: Group| syncs.iter().filter(|sync| group(sync) == wanted).count();
    wants_daemon |= core.syncs().await?.iter().any(|sync| {
        let settings = &sync.sync.settings;
        settings.enabled && settings.triggers.iter().any(by_itself)
    });
    Ok(Status {
        daemon: app.daemon_since().map(|started_ms| Running {
            pid: std::process::id(),
            started_ms,
        }),
        wants_daemon,
        needs_you: count(Group::Needs) + setup.needs.len() + repositories.len(),
        waiting: count(Group::Waiting) + setup.waits.len(),
        fine: count(Group::Fine),
        paused: core.pauses().all.map(|pause| Paused {
            until_ms: pause.until_ms,
        }),
        setup,
        repositories,
        syncs,
    })
}

impl Status {
    fn needs(&self) -> impl Iterator<Item = &Need> {
        let syncs = self.syncs.iter().flat_map(|sync| &sync.needs);
        let repositories = self.repositories.iter().map(|repo| &repo.need);
        self.setup.needs.iter().chain(syncs).chain(repositories)
    }

    /// No daemon runs, and one should.
    fn no_daemon(&self) -> bool {
        self.daemon.is_none() && self.wants_daemon
    }

    fn exit(&self) -> u8 {
        let needs = self.needs().map(|need| match need.kind.as_str() {
            "approval" => EXIT_SYNC_STOPPED,
            "failed" | "sign_in" => EXIT_SYNC_FAILED,
            _ => EXIT_SYNC_ISSUES,
        });
        needs
            .chain(self.no_daemon().then_some(EXIT_NO_DAEMON))
            .max()
            .unwrap_or(0)
    }

    /// The line for a shell prompt. Empty when all is well.
    fn short(&self) -> String {
        let mut parts = Vec::new();
        match self.needs_you {
            0 => {}
            1 => parts.push("1 needs you".to_owned()),
            several => parts.push(format!("{several} need you")),
        }
        if self.no_daemon() {
            parts.push("no daemon".to_owned());
        }
        if parts.is_empty() {
            return String::new();
        }
        format!("ferry: {}", parts.join(", "))
    }

    fn text(&self, all: bool) -> String {
        let now = now_ms();
        let mut counts = Vec::new();
        match self.needs_you {
            0 => {}
            1 => counts.push("1 needs you".to_owned()),
            several => counts.push(format!("{several} need you")),
        }
        if self.waiting > 0 {
            counts.push(format!("{} waiting", self.waiting));
        }
        if self.fine > 0 || counts.is_empty() {
            counts.push(if self.syncs.is_empty() {
                "no syncs yet".to_owned()
            } else {
                format!("{} fine", self.fine)
            });
        }
        let daemon = match &self.daemon {
            Some(running) => format!("daemon running {}", out::lasting(now - running.started_ms)),
            None if self.wants_daemon => "no daemon is running: 'ferry daemon start'".to_owned(),
            None => "no daemon is running".to_owned(),
        };
        let mut lines = vec![format!("{:<46}  {daemon}", counts.join(" · "))];
        if let Some(pause) = self.paused {
            lines.push(format!(
                "All syncs are {}: 'ferry resume'",
                paused(pause, now)
            ));
        }
        let rows = self.rows(all, now);
        if !rows.is_empty() {
            lines.push(String::new());
        }
        let wide = |column: fn(&Row) -> &str| {
            let widths = rows.iter().map(|row| column(row).chars().count());
            widths.max().unwrap_or(0).min(40)
        };
        let (name, state) = (wide(|row| &row.name), wide(|row| &row.state));
        for row in &rows {
            let first = format!("  {:<name$}  {:<state$}  {}", row.name, row.state, row.what);
            lines.push(first.trim_end().to_owned());
            for more in &row.more {
                lines.push(format!("  {:<name$}  {:<state$}  {more}", "", ""));
            }
        }
        lines.join("\n")
    }

    /// What needs a person first, then what waits, then the rest if asked.
    fn rows(&self, all: bool, now: i64) -> Vec<Row> {
        let mut rows = Vec::new();
        for need in &self.setup.needs {
            rows.push(Row::of("Setup file", need));
        }
        let of = |wanted: Group| self.syncs.iter().filter(move |sync| group(sync) == wanted);
        for sync in of(Group::Needs) {
            for (at, need) in sync.needs.iter().enumerate() {
                rows.push(Row::of(if at == 0 { &sync.name } else { "" }, need));
            }
        }
        for repository in &self.repositories {
            rows.push(Row::of(&repository.name, &repository.need));
        }
        for sync in of(Group::Waiting) {
            let why = sync.waiting_for.as_ref();
            let why = why.map_or("", |why| why.words.as_deref().unwrap_or(&why.code));
            let since = sync
                .owed_since_ms
                .map(|since| now - since)
                .filter(|since| *since >= MINUTE_MS)
                .map(|since| format!(" For {} now.", out::lasting(since)));
            rows.push(Row {
                name: sync.name.clone(),
                state: "Waiting".to_owned(),
                what: format!("{why}{}{}", since.unwrap_or_default(), again(sync, now)),
                more: sync.folders.clone(),
            });
        }
        for waits in &self.setup.waits {
            rows.push(Row {
                name: "Setup file".to_owned(),
                state: "Waiting".to_owned(),
                what: waits.clone(),
                more: Vec::new(),
            });
        }
        for sync in of(Group::Fine) {
            // A pause is always shown, and so is a folder that is not watched.
            let single = sync.paused.is_some() && self.paused.is_none();
            if all || single || !sync.folders.is_empty() {
                rows.push(Row::fine(sync, now));
            }
        }
        rows
    }
}

/// One entry, and the lines beneath it.
struct Row {
    name: String,
    state: String,
    what: String,
    more: Vec<String>,
}

/// When a sync that is left alone for a while is tried again.
fn again(sync: &SyncState, now: i64) -> String {
    sync.retry_at_ms
        .map(|at| at - now)
        .filter(|left| *left > 0)
        .map(|left| format!(" Tried again in {}.", out::lasting(left)))
        .unwrap_or_default()
}

/// A word as it is typed in a shell.
fn typed(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_./:+@%".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else if word.contains(['"', '$', '`', '\\', '!']) {
        format!("'{}'", word.replace('\'', "'\\''"))
    } else {
        format!("\"{word}\"")
    }
}

fn paused(pause: Paused, now: i64) -> String {
    match pause.until_ms {
        Some(until) => format!("paused for another {}", out::lasting(until - now)),
        None => "paused".to_owned(),
    }
}

impl Row {
    fn of(name: &str, need: &Need) -> Self {
        let (state, what) = match need.kind.as_str() {
            "approval" => ("Needs approval", need.words.as_str()),
            "conflicts" => (need.words.as_str(), ""),
            "vault" => ("Locked", need.words.as_str()),
            "sign_in" => ("Needs a sign-in", need.words.as_str()),
            "failed" => ("Failed", need.words.as_str()),
            "problems" => ("Problems", need.words.as_str()),
            "setup_new" => ("New", need.words.as_str()),
            "setup" => ("Not used", need.words.as_str()),
            "setup_waits" | "waiting" => ("Waiting", need.words.as_str()),
            _ => ("Stopped", need.words.as_str()),
        };
        let command: Vec<String> = need.command.iter().map(|word| typed(word)).collect();
        let command = format!("ferry {}", command.join(" "));
        let (what, more) = if what.is_empty() {
            (command, Vec::new())
        } else {
            (what.to_owned(), vec![command])
        };
        Self {
            name: name.to_owned(),
            state: state.to_owned(),
            what,
            more,
        }
    }

    fn fine(sync: &SyncState, now: i64) -> Self {
        let state = match (sync.standing.as_str(), sync.paused) {
            ("off", _) => "Off".to_owned(),
            ("running", _) => "Running".to_owned(),
            (_, Some(_)) => "Paused".to_owned(),
            _ => "Fine".to_owned(),
        };
        let last = sync.last_run.as_ref().map(|run| {
            let ended = run.ended_ms.unwrap_or(run.started_ms);
            let files = match run.files {
                0 => String::new(),
                1 => ", 1 file copied".to_owned(),
                files => format!(", {files} files copied"),
            };
            format!("last run {} ago{files}", out::lasting(now - ended))
        });
        let next = sync
            .next_run_ms
            .filter(|_| sync.standing != "off" && sync.paused.is_none())
            .map(|next| match next - now {
                soon if soon < MINUTE_MS => "next now".to_owned(),
                later => format!("next in {}", out::lasting(later)),
            });
        let held = sync.paused.map(|pause| paused(pause, now));
        let problems = (sync.problems > 0)
            .then(|| format!("{} left over, tried again with the next run", sync.problems));
        let what: Vec<String> = [held, last, next, problems].into_iter().flatten().collect();
        let mut more = sync.folders.clone();
        if sync.paused.is_some() {
            more.push(format!("ferry resume {}", typed(&sync.name)));
        }
        Self {
            name: sync.name.clone(),
            state,
            what: what.join(", "),
            more,
        }
    }
}

async fn run(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let short = args.has(SHORT);
    let all = args.has("all");
    if short && (all || args.has("watch")) {
        return Err(Failure::usage("--short goes alone"));
    }
    let core = match app.core().await {
        // Nothing disturbs a prompt.
        Err(Failure::Busy(..)) if short => return Err(Failure::Quiet(EXIT_BUSY)),
        core => core?,
    };
    let known = app.known_folders();
    let status = read(&app, &core, &known).await?;
    if args.has("watch") {
        if status.daemon.is_none() {
            app.out
                .note("no daemon is running, so nothing changes: 'ferry daemon start'");
            return Err(Failure::Quiet(EXIT_NO_DAEMON));
        }
        return watch(&app, &core, &known, status, all).await;
    }
    if short {
        let line = status.short();
        if !line.is_empty() {
            app.out.result(&status, |_| line);
        }
    } else {
        app.out.result(&status, |status| status.text(all));
    }
    match status.exit() {
        0 => Ok(()),
        exit => Err(Failure::Quiet(exit)),
    }
}

/// Shows every change, until the person has seen enough.
async fn watch(
    app: &App,
    core: &Core,
    known: &Known,
    mut status: Status,
    all: bool,
) -> Result<(), Failure> {
    let clears = app.caller.shows_progress();
    let mut before = None;
    loop {
        let text = status.text(all);
        // Times go by in the text, and not in the JSON.
        if before
            .as_ref()
            .is_none_or(|(was, shown)| *was != status || *shown != text)
        {
            app.out.result(&status, |_| {
                if clears {
                    format!("\x1b[H\x1b[2J{text}")
                } else {
                    format!("{text}\n")
                }
            });
            before = Some((status, text));
        }
        tokio::time::sleep(LOOK).await;
        status = read(app, core, known).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sync(name: &str, standing: &str, needs: Vec<Need>) -> SyncState {
        SyncState {
            id: 1,
            name: name.to_owned(),
            position: 0,
            standing: standing.to_owned(),
            overdue: false,
            waiting_for: None,
            owed_since_ms: None,
            retry_at_ms: None,
            last_run: None,
            next_run_ms: None,
            progress: None,
            conflicts: 0,
            problems: 0,
            paused: None,
            folders: Vec::new(),
            needs,
        }
    }

    fn status(syncs: Vec<SyncState>, daemon: bool) -> Status {
        let count = |wanted| syncs.iter().filter(|sync| group(sync) == wanted).count();
        Status {
            daemon: daemon.then(|| Running {
                pid: 1,
                started_ms: now_ms() - 12 * 24 * 60 * MINUTE_MS,
            }),
            wants_daemon: true,
            needs_you: count(Group::Needs),
            waiting: count(Group::Waiting),
            fine: count(Group::Fine),
            paused: None,
            setup: Setup {
                file: String::new(),
                needs: Vec::new(),
                would_start: Vec::new(),
                waits: Vec::new(),
            },
            repositories: Vec::new(),
            syncs,
        }
    }

    #[test]
    fn what_needs_a_person_is_on_top_with_its_command_and_the_worst_wins() {
        let plan = need(
            "approval",
            "would delete 412 of 980 files",
            &["sync", "plan", "My papers"],
        );
        let conflict = need("conflicts", "1 conflict", &["sync", "conflicts", "Photos"]);
        let now = status(
            vec![
                sync("Books", "idle", Vec::new()),
                sync("Photos", "idle", vec![conflict.clone()]),
                sync("Music", "waiting", Vec::new()),
                sync("My papers", "needs_approval", vec![plan]),
            ],
            true,
        );
        assert_eq!(now.exit(), EXIT_SYNC_STOPPED);
        assert_eq!(now.short(), "ferry: 2 need you");
        let text = now.text(false);
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with("2 need you · 1 waiting · 1 fine "),
            "{text}"
        );
        assert!(lines[0].ends_with("daemon running 12 days"), "{text}");
        assert!(lines[2].contains("Photos") && lines[2].contains("1 conflict"));
        assert!(
            lines[4].ends_with("ferry sync plan \"My papers\""),
            "{text}"
        );
        assert!(lines[5].contains("Music"));
        assert!(!text.contains("Books"));
        assert!(now.text(true).contains("Books"));

        let only = status(vec![sync("Photos", "idle", vec![conflict])], true);
        assert_eq!(only.exit(), EXIT_SYNC_ISSUES);
        assert_eq!(only.short(), "ferry: 1 needs you");
    }

    #[test]
    fn nothing_is_said_in_short_when_all_is_well_and_a_missing_daemon_is() {
        let mut syncs = vec![sync("Music", "waiting", Vec::new())];
        let fine = status(syncs.clone(), true);
        assert_eq!((fine.exit(), fine.short().as_str()), (0, ""));
        let none = status(syncs.clone(), false);
        assert_eq!(none.exit(), EXIT_NO_DAEMON);
        assert_eq!(none.short(), "ferry: no daemon");

        // What is paused waits for nothing, and is always shown.
        syncs[0].paused = Some(Paused { until_ms: None });
        let paused = status(syncs, true);
        assert_eq!((paused.waiting, paused.fine), (0, 1));
        assert!(paused.text(false).contains("Paused"));
    }

    #[test]
    fn a_command_can_be_typed_as_it_is_shown() {
        assert_eq!(typed("Photos"), "Photos");
        assert_eq!(typed("My photos"), "\"My photos\"");
        assert_eq!(typed("It's $5"), "'It'\\''s $5'");
    }
}

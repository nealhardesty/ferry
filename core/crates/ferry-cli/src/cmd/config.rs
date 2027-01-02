//! `ferry config`: the setup file (SPEC §28.4).

mod backup;

use std::sync::Arc;

use ferry_config::{Error, Held, Kind, Mistake, Problem, Report, Setting, Setup, Standing, Value};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action};

const SHOW: &[Flag] =
    &[Flag::switch("all", "every setting, with the value a missing line means").short('a')];

const APPLY: &[Flag] = &[
    Flag::switch(
        "yes",
        "use a setup file that this computer has not used before",
    ),
    Flag::value(
        "only",
        "SYNCS",
        "of a new file, run only these syncs and repositories here, comma-separated; the others get a line \
         not_on with this computer's name",
    ),
];

const SET: &[Flag] = &[
    Flag::switch("new", "only if there is no such entry yet"),
    Flag::switch(
        "check",
        "only show the lines and what is wrong with them; change nothing",
    ),
];

pub(crate) const COMMAND: Command = Command {
    name: "config",
    summary: "the setup file: what it says, whether it is right, and a backup of it all",
    about: "Connections, vaults, locations and syncs are in one text file, ferry.toml, which is\n\
            yours to change and to keep in Git. Commands change the same file and keep your\n\
            comments. A change is used at the next command, or within two seconds by a daemon.\n\
            A mistake in it changes nothing: what was set up before goes on.\n\n\
            It is ~/.config/ferry/ferry.toml, or what FERRY_CONFIG names, or in the data folder\n\
            when --data-dir names one. Passwords are never in it: 'ferry help secrets'.\n\n\
            'ferry config export setup.age --with-secrets' writes one file to take elsewhere, to\n\
            a phone too: everything you set up, what is in ferry.toml, favorites, web shares and\n\
            settings; no files of yours and no history. It asks for a passphrase and encrypts the\n\
            file, in the form the 'age' tool opens too. Without --with-secrets the file names\n\
            each password and key that will be asked for instead.\n\n\
            'ferry config import setup.age' shows what a file has and changes nothing. With --yes\n\
            or --only it adds items. What you have already stays as it is. Syncs come in\n\
            switched off, and their first run deletes nothing.",
    actions: &[
        action!("path", "", "where the setup file is", &[], path),
        action!("show", "", "what it says", SHOW, show),
        action!(
            "check",
            "",
            "whether it is right and what it would change, without changing it",
            &[],
            check
        ),
        action!(
            "set",
            "<connection|location|sync|repository> <name> <key>=<value> […]",
            "write lines into an entry, or a new entry, and use it; <key>= takes a line out",
            SET,
            set
        ),
        action!(
            "apply",
            "",
            "use it now, and try again what had to wait",
            APPLY,
            apply
        ),
        action!(
            "restore",
            "",
            "write the last good one again; what is there is kept as ferry.toml.before",
            &[],
            restore
        ),
        action!(
            "export",
            "<file>",
            "write everything you set up to one file, to keep or to take elsewhere",
            backup::EXPORT,
            backup::export
        ),
        action!(
            "import",
            "<file>",
            "show what such a file has, or add it with --yes or --only",
            backup::IMPORT,
            backup::import
        ),
    ],
};

/// What `path` prints.
#[derive(Serialize)]
struct Path {
    file: String,
    exists: bool,
    /// What this computer is called in `computers` and `not_on`.
    computer: String,
}

async fn path(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let place = app.setup.place();
    let path = Path {
        file: place.file.to_string_lossy().into_owned(),
        exists: place.file.exists(),
        computer: place.computer.clone(),
    };
    app.out.result(&path, |path| path.file.clone());
    Ok(())
}

/// One table, for JSON.
#[derive(Serialize)]
struct Table {
    kind: Kind,
    name: String,
    settings: Vec<Setting>,
}

fn tables(app: &App, setup: &Setup) -> Vec<Table> {
    let home = &app.setup.place().home;
    Kind::ALL
        .iter()
        .flat_map(|kind| {
            setup.names(*kind).into_iter().map(|name| Table {
                kind: *kind,
                name: name.clone(),
                settings: setup.settings(*kind, name, home),
            })
        })
        .collect()
}

/// The file's text and what it says. Nothing for a file that is not there.
fn read(app: &App) -> Result<Option<(String, Setup)>, Failure> {
    let Some(text) = app.setup.text().map_err(Error::Problem)? else {
        return Ok(None);
    };
    let setup = ferry_config::read(&text, &app.setup.place().home)
        .map_err(|mistakes| Error::Problem(Problem::Mistakes(mistakes)))?;
    Ok(Some((text, setup)))
}

fn value(value: Option<&Value>) -> String {
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    match value {
        None => "(none)".to_owned(),
        Some(Value::Text(text)) => quoted(text),
        Some(Value::Switch(on)) => on.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::List(list)) => {
            let list: Vec<String> = list.iter().map(|text| quoted(text)).collect();
            format!("[{}]", list.join(", "))
        }
    }
}

async fn show(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let Some((text, setup)) = read(&app)? else {
        return Err(Failure::new(
            ferry_ffi::ErrorKind::NotFound,
            "config.none",
            format!(
                "there is no setup file yet: the first connection or sync makes {}",
                app.setup.place().file.display()
            ),
        ));
    };
    app.out.result(&tables(&app, &setup), |tables| {
        if !args.has("all") {
            return text.trim_end().to_owned();
        }
        let mut all = String::new();
        for table in tables {
            all.push_str(&format!("{} \"{}\"\n", table.kind.word(), table.name));
            for setting in &table.settings {
                let usual = if setting.is_default {
                    "   (not in the file)"
                } else {
                    ""
                };
                let value = value(setting.value.as_ref());
                all.push_str(&format!("  {:<20} {value}{usual}\n", setting.key));
            }
            all.push('\n');
        }
        all.trim_end().to_owned()
    });
    Ok(())
}

/// What `check` prints.
#[derive(Serialize)]
struct Checked {
    right: bool,
    /// It is what is set up.
    used: bool,
    mistakes: Vec<Mistake>,
    /// Why it is not used, if it is not.
    problem: Option<String>,
    /// What using it would do, by name.
    would: Vec<String>,
    /// What could not be set up yet.
    waits: Vec<Held>,
}

/// What a file would change, as far as its names and lines say.
fn would(app: &App, before: Option<&Setup>, after: &Setup) -> Vec<String> {
    let home = &app.setup.place().home;
    let nothing = Setup::default();
    let before = before.unwrap_or(&nothing);
    let mut would = Vec::new();
    for kind in Kind::ALL {
        let word = kind.word();
        for name in after.names(kind) {
            if !before.has(kind, name) {
                would.push(format!("new: {word} \"{name}\""));
            } else if before.settings(kind, name, home) != after.settings(kind, name, home) {
                would.push(format!("changed: {word} \"{name}\""));
            }
        }
        for name in before.names(kind) {
            if !after.has(kind, name) {
                would.push(format!(
                    "no longer there: {word} \"{name}\", renamed or set aside"
                ));
            }
        }
    }
    would
}

async fn check(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let standing = app.setup.look();
    let mut checked = Checked {
        right: true,
        used: matches!(standing, Standing::Same),
        mistakes: Vec::new(),
        problem: None,
        would: Vec::new(),
        waits: app.setup.held(),
    };
    match standing {
        Standing::Nothing | Standing::Same => {}
        Standing::Changed(setup) => {
            checked.would = would(&app, app.setup.used().as_ref(), &setup);
        }
        Standing::Wrong(problem) => {
            if problem == Problem::New {
                if let Some((_, setup)) = read(&app)? {
                    checked.would = would(&app, None, &setup);
                }
            } else {
                checked.right = false;
            }
            checked.problem = Some(problem.to_string());
            if let Problem::Mistakes(mistakes) = problem {
                checked.mistakes = mistakes;
            }
        }
    }
    app.out.result(&checked, |checked| {
        let mut text = String::new();
        if !checked.mistakes.is_empty() {
            for mistake in &checked.mistakes {
                text.push_str(&format!("{mistake}\n"));
            }
            text.push_str("The file is not used until this is right: the last good setup goes on.");
            return text;
        }
        match &checked.problem {
            Some(problem) => text.push_str(&format!("{problem}\n")),
            None if checked.used => text.push_str("The setup file is right, and used.\n"),
            None => text.push_str("The setup file is right.\n"),
        }
        for line in &checked.would {
            text.push_str(&format!("  {line}\n"));
        }
        for held in &checked.waits {
            text.push_str(&format!("  {held}\n"));
        }
        text
    });
    if checked.right {
        Ok(())
    } else {
        Err(Failure::Quiet(crate::fail::exit_for(
            ferry_ffi::ErrorKind::Corrupt,
        )))
    }
}

pub(crate) fn told(report: &Report) -> String {
    let mut text = String::new();
    for done in &report.done {
        text.push_str(&format!("{done}\n"));
    }
    for held in &report.held {
        text.push_str(&format!("{held}\n"));
    }
    if text.is_empty() {
        text.push_str("The setup file is right, and nothing in it is new.");
    }
    text
}

/// Uses the file, and opens the vaults it needs for the folders in them.
/// Asks for a password where none is stored.
pub(crate) async fn use_now(app: &App, leave_out: &[String]) -> Result<Report, Failure> {
    let core = app.core().await?;
    let mut report = app.setup.apply(&core, leave_out).await?;
    let mut opened = Vec::new();
    loop {
        let next = report.held.iter().find_map(|held| held.vault.clone());
        let Some(name) = next.filter(|name| !opened.contains(name)) else {
            return Ok(report);
        };
        let vault = app.vault(&name).await?;
        if let Err(failure) = app.unlock(vault.vault.id).await {
            // It still waits, and the report says for what.
            app.out.note(&failure.plainly());
            return Ok(report);
        }
        opened.push(name);
        let more = app.setup.apply(&core, &[]).await?;
        report.done.extend(more.done);
        report.held = more.held;
    }
}

async fn apply(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let only: Option<Vec<&str>> = args
        .value("only")
        .map(|names| names.split(',').map(str::trim).collect());
    let mut leave_out = Vec::new();
    if app.setup.look() == Standing::Wrong(Problem::New) {
        let setup = read(&app)?.map(|(_, setup)| setup).unwrap_or_default();
        let computer = &app.setup.place().computer;
        let here: Vec<&String> = setup
            .syncs
            .iter()
            .filter(|(_, sync)| sync.is_for(computer))
            .map(|(name, _)| name)
            .chain(
                setup
                    .repositories
                    .iter()
                    .filter(|(_, repository)| repository.is_for(computer))
                    .map(|(name, _)| name),
            )
            .collect();
        if let Some(only) = &only {
            for name in only {
                if !here.iter().any(|known| known == name) {
                    return Err(Failure::usage(format!(
                        "--only {name}: the setup file has no such sync or repository for this computer"
                    )));
                }
            }
            leave_out = here
                .iter()
                .filter(|name| !only.contains(&name.as_str()))
                .map(|name| (*name).clone())
                .collect();
        } else if !args.has("yes") {
            let names: Vec<String> = here.iter().map(|name| format!("  {name}\n")).collect();
            return Err(Failure::new(
                ferry_ffi::ErrorKind::Conflict,
                "config.new",
                format!(
                    "this computer has not used this setup file before. These would start here, \
                     each sync with a first run, which deletes nothing:\n{}'ferry config apply \
                     --yes' starts them all, and --only NAME,NAME some of them",
                    names.concat()
                ),
            ));
        }
    } else if only.is_some() {
        return Err(Failure::usage(
            "--only is for a setup file that is new on this computer: this one is in use",
        ));
    }
    let report = use_now(&app, &leave_out).await?;
    app.out.result(&report, told);
    Ok(())
}

/// What `set` prints.
#[derive(Serialize)]
struct Put {
    /// The entry was not there before.
    new: bool,
    /// How it stands in the file.
    lines: Vec<String>,
    mistakes: Vec<Mistake>,
    #[serde(flatten)]
    report: Report,
    /// It is in the file, and something in it has to wait.
    waits: Vec<Held>,
}

/// Makes the other folders that a sync gets by this command and that are
/// not there yet, as 'ferry sync add' does: a person has just named them. A
/// missing folder in a file that was only edited is not made, since there a
/// disk may be away. What cannot be made is said by what then waits.
async fn make_folders(app: &App, name: &str, lines: &[(String, Option<Value>)]) {
    let Some(Value::List(folders)) = lines
        .iter()
        .find(|(key, _)| key == "folders")
        .and_then(|(_, value)| value.as_ref())
    else {
        return;
    };
    let home = &app.setup.place().home;
    let had = match read(app) {
        Ok(Some((_, setup))) => setup.settings(Kind::Sync, name, home),
        _ => Vec::new(),
    };
    let had = had.iter().any(|setting| {
        matches!(&setting.value, Some(Value::List(had))
            if setting.key == "folders" && folders.iter().skip(1).all(|folder| had.contains(folder)))
    });
    if had {
        return;
    }
    for folder in folders.iter().skip(1) {
        if let Err(failure) = app.make_folder(folder).await {
            app.out.note(&failure.plainly());
        }
    }
}

async fn set(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let usage = || Failure::usage("what of? connection, location, sync or repository");
    let word = args.next("<connection|location|sync|repository>")?;
    // A vault is made by its own commands, which make or find what is in the
    // folder.
    let kinds = [
        Kind::Connection,
        Kind::Location,
        Kind::Sync,
        Kind::Repository,
    ];
    let kind = kinds
        .into_iter()
        .find(|kind| kind.word() == word)
        .ok_or_else(usage)?;
    let name = args.next("<name>")?;
    let mut lines = Vec::new();
    while let Some(line) = args.maybe() {
        lines.push(ferry_config::line_typed(&line).map_err(Failure::usage)?);
    }
    args.done()?;
    if lines.is_empty() {
        return Err(Failure::usage("which lines? <key>=<value>, as mode=mirror"));
    }
    if let Some(problem) = ferry_config::name_problem(&name) {
        return Err(Failure::usage(format!("\"{name}\": {problem}")));
    }
    let only_check = args.has("check");
    let would = app.setup.would_put(kind, &name, &lines)?;
    if args.has("new") && !would.new {
        return Err(Failure::new(
            ferry_ffi::ErrorKind::Conflict,
            "cli.name.taken",
            format!("there is a {word} called \"{name}\" already: take another name"),
        ));
    }
    let (entry, report) = if only_check || !would.mistakes.is_empty() {
        (would, Report::default())
    } else {
        let core = app.core().await?;
        if kind == Kind::Sync {
            make_folders(&app, &name, &lines).await;
        }
        let entry = app.setup.put(&core, kind, &name, &lines).await?;
        let report = if entry.mistakes.is_empty() {
            use_now(&app, &[]).await?
        } else {
            Report::default()
        };
        (entry, report)
    };
    let own = |held: &&Held| held.kind == kind && held.name == name;
    let waits = report.held.iter().filter(own);
    let put = Put {
        new: entry.new,
        lines: entry.lines,
        mistakes: entry.mistakes,
        waits: waits.cloned().collect(),
        report,
    };
    if !put.mistakes.is_empty() && !only_check {
        let words: Vec<&str> = put
            .mistakes
            .iter()
            .map(|wrong| wrong.what.as_str())
            .collect();
        return Err(Failure::usage(format!(
            "nothing was changed: {}",
            words.join("; ")
        )));
    }
    app.out.result(&put, |put| {
        let mut text = put.lines.join("\n");
        text.push('\n');
        for wrong in &put.mistakes {
            text.push_str(&format!("wrong: {}\n", wrong.what));
        }
        if only_check {
            text.push_str("Nothing was changed.");
        } else {
            text.push_str(&told(&put.report));
        }
        text
    });
    if put.mistakes.is_empty() && put.waits.is_empty() {
        Ok(())
    } else if put.mistakes.is_empty() {
        Err(Failure::Quiet(crate::fail::EXIT_SYNC_WAITING))
    } else {
        Err(Failure::Quiet(crate::fail::exit_for(
            ferry_ffi::ErrorKind::Corrupt,
        )))
    }
}

async fn restore(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    app.setup.restore().await?;
    let file = app.setup.place().file.to_string_lossy().into_owned();
    app.out.result(&file, |file| {
        format!("{file} is the last good setup again; what was there is in {file}.before")
    });
    Ok(())
}

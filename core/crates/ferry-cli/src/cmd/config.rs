//! `ferry config`: the setup file (SPEC §28.4).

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
        "of a new file, run only these syncs here, comma-separated; the others get a line \
         not_on with this computer's name",
    ),
];

pub(crate) const COMMAND: Command = Command {
    name: "config",
    summary: "the setup file: where it is, what it says, whether it is right",
    about: "Connections, vaults, locations and syncs are in one text file, ferry.toml, which is\n\
            yours to change and to keep in Git. Commands change the same file and keep your\n\
            comments. A change is used at the next command, or within two seconds by a daemon.\n\
            A mistake in it changes nothing: what was set up before goes on.\n\n\
            It is ~/.config/ferry/ferry.toml, or what FERRY_CONFIG names, or in the data folder\n\
            when --data-dir names one. Passwords are never in it: 'ferry help secrets'.",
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
            .collect();
        if let Some(only) = &only {
            for name in only {
                if !here.iter().any(|known| known == name) {
                    return Err(Failure::usage(format!(
                        "--only {name}: the setup file has no such sync for this computer"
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
                    "this computer has not used this setup file before. These syncs would start \
                     here, each with a first run, which deletes nothing:\n{}'ferry config apply \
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

async fn restore(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    app.setup.restore().await?;
    let file = app.setup.place().file.to_string_lossy().into_owned();
    app.out.result(&file, |file| {
        format!("{file} is the last good setup again; what was there is in {file}.before")
    });
    Ok(())
}

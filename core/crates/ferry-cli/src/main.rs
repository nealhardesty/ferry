//! `ferry`: the command-line build of the core.
//!
//! It works on the same locations, vaults and syncs as the apps, over the
//! same API (`ferry-ffi`) and nothing else, on a Mac or a Linux box. It is
//! also the test harness: what the core does is proven here, against local
//! folders and containers, before anything touches a phone (ROADMAP §2).
//!
//! The commands, their flags, the JSON they print with `--json` and the
//! exit statuses are part of Ferry's public surface (SPEC §24.3): removing
//! one, or changing what it means, is a major version.
//!
//! A command runs in this process, or in the daemon when one has the data
//! folder open (SPEC §28.2), by the same function either way.
//!
//! Each command is its own file, `src/cmd/<name>.rs`, registered in
//! [`COMMANDS`] below, so several people can add commands without editing
//! the same lines (AGENTS.md). The table drives parsing, help and the
//! shell completions, so the three cannot disagree.

// The lints are relaxed for tests only: a test may unwrap.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod app;
mod args;
mod caller;
mod cmd;
mod fail;
mod install;
mod out;
mod prompt;
mod screen;
mod secrets;
mod through;
mod within;

use std::future::Future;
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use ferry_ffi::{BuildInfo, ErrorKind};

use crate::app::App;
use crate::args::{Args, Flag, GLOBAL};
use crate::caller::{Caller, Stop, ThisTerminal};
use crate::fail::Failure;
use crate::out::Out;
use crate::through::Outcome;
use crate::within::Within;

/// What a command returns while it runs.
pub(crate) type Run = Pin<Box<dyn Future<Output = Result<(), Failure>>>>;

/// One thing the tool does: `ferry vault create`, `ferry ls`.
pub(crate) struct Action {
    /// The word after the command's name. Empty when the command has no
    /// second word (`ferry ls`).
    pub name: &'static str,
    /// Its arguments, as help shows them.
    pub usage: &'static str,
    /// One line for help.
    pub summary: &'static str,
    /// The flags it takes, beside the global ones.
    pub flags: &'static [Flag],
    /// The code.
    pub run: fn(Arc<App>, Args) -> Run,
}

/// A command: one file in `src/cmd`.
pub(crate) struct Command {
    /// Its name.
    pub name: &'static str,
    /// One line for the list of commands.
    pub summary: &'static str,
    /// More, shown under `ferry help <command>`.
    pub about: &'static str,
    /// What it does. One action with an empty name, or several with names.
    pub actions: &'static [Action],
}

/// Writes one [`Action`]: `action!("create", "<name> --in <location>",
/// "create a vault", FLAGS, create)`.
macro_rules! action {
    ($name:expr, $usage:expr, $summary:expr, $flags:expr, $run:path) => {
        $crate::Action {
            name: $name,
            usage: $usage,
            summary: $summary,
            flags: $flags,
            run: |app, args| Box::pin($run(app, args)),
        }
    };
}
pub(crate) use action;

/// Every command, in the order help lists them. **To add one: write
/// `src/cmd/<name>.rs` with a `COMMAND`, name the module in `cmd/mod.rs`,
/// and add one line here.**
pub(crate) const COMMANDS: &[&Command] = &[
    &cmd::status::COMMAND,
    &cmd::why::COMMAND,
    &cmd::pause::COMMAND,
    &cmd::resume::COMMAND,
    &cmd::doctor::COMMAND,
    &cmd::config::COMMAND,
    &cmd::secrets::COMMAND,
    &cmd::account::COMMAND,
    &cmd::drive::COMMAND,
    &cmd::connection::COMMAND,
    &cmd::location::COMMAND,
    &cmd::vault::COMMAND,
    &cmd::ls::COMMAND,
    &cmd::stat::COMMAND,
    &cmd::cat::COMMAND,
    &cmd::put::COMMAND,
    &cmd::import::COMMAND,
    &cmd::save::COMMAND,
    &cmd::get::COMMAND,
    &cmd::cp::COMMAND,
    &cmd::diff::COMMAND,
    &cmd::mkdir::COMMAND,
    &cmd::mv::COMMAND,
    &cmd::rm::COMMAND,
    &cmd::sync::COMMAND,
    &cmd::repo::COMMAND,
    &cmd::github::COMMAND,
    &cmd::pr::COMMAND,
    &cmd::due::COMMAND,
    &cmd::play_url::COMMAND,
    &cmd::settings::COMMAND,
    &cmd::errors::COMMAND,
    &cmd::completions::COMMAND,
    &cmd::daemon::COMMAND,
];

/// The commands that are always carried out here and never by a daemon: one
/// that is about the daemon, and two that open nothing and may run in every
/// new shell.
const HERE: &[&str] = &["daemon", "completions", "errors"];

fn version() -> String {
    format!("ferry {}\n", BuildInfo::current())
}

fn flag_lines(flags: &[Flag]) -> String {
    let mut out = String::new();
    for flag in flags {
        let mut left = match flag.short {
            Some(short) => format!("  -{short}, --{}", flag.name),
            None => format!("      --{}", flag.name),
        };
        if let Some(value) = flag.value {
            left.push(' ');
            left.push_str(value);
        }
        out.push_str(&format!("{left:<28} {}\n", flag.help));
    }
    out
}

fn help() -> String {
    let mut out = format!(
        "{}Sync-first file manager: the command-line build of the Ferry core.\n\n\
         Usage: ferry                                 the screen\n       \
         ferry <command> [arguments] [flags]\n       \
         ferry help <command>\n\nCommands:\n",
        version()
    );
    for command in COMMANDS {
        out.push_str(&format!("  {:<12} {}\n", command.name, command.summary));
    }
    out.push_str("  help         this, or 'ferry help <command>', or 'ferry help exit-codes'\n");
    out.push_str("\nFlags every command takes:\n");
    out.push_str(&flag_lines(GLOBAL));
    out.push_str(
        "\nA file or folder is written <location>:<path>, the location by its name or its number:\n  \
         ferry ls Papers:taxes/2026\n\n\
         A password is asked for on the terminal, or read from FERRY_VAULT_PASSWORD, or\n\
         from standard input with --password-stdin. It is never an argument: an argument\n\
         is visible to everyone on the machine.\n",
    );
    out
}

fn help_for(command: &Command) -> String {
    let mut out = format!("ferry {}: {}\n\n", command.name, command.summary);
    if !command.about.is_empty() {
        out.push_str(command.about.trim_end());
        out.push_str("\n\n");
    }
    out.push_str("Usage:\n");
    for action in command.actions {
        let mut line = format!("  ferry {}", command.name);
        for part in [action.name, action.usage] {
            if !part.is_empty() {
                line.push(' ');
                line.push_str(part);
            }
        }
        out.push_str(&format!("{line}\n      {}\n", action.summary));
        if !action.flags.is_empty() {
            for flag_line in flag_lines(action.flags).lines() {
                out.push_str(&format!("  {flag_line}\n"));
            }
        }
    }
    out.push_str("\nFlags every command takes:\n");
    out.push_str(&flag_lines(GLOBAL));
    out
}

fn exit_codes() -> String {
    let mut out = String::from("Exit statuses:\n");
    for (status, meaning) in fail::EXIT_TABLE {
        out.push_str(&format!("  {status:>3}  {meaning}\n"));
    }
    out
}

fn find_command(name: &str) -> Result<&'static Command, Failure> {
    COMMANDS
        .iter()
        .copied()
        .find(|command| command.name == name)
        .ok_or_else(|| Failure::usage(format!("'{name}' is not a ferry command")))
}

/// What a command line asks for.
enum Asked {
    /// Text to print, and nothing else to do.
    Text(String),
    /// The screen: nothing was asked for (SPEC §28.9).
    Screen(Args),
    /// An action to run, and its name: `sync run`.
    Run(String, &'static Action, Args),
}

/// Reads a command line as far as knowing what to run.
fn read(raw: &[String]) -> Result<Asked, Failure> {
    // Global flags may come before the command's name.
    let split = raw
        .iter()
        .position(|word| !word.starts_with('-'))
        .unwrap_or(raw.len());
    let (before, after) = raw.split_at(split);
    let mut wants_version = false;
    let before: Vec<String> = before
        .iter()
        .filter(|word| {
            let version = matches!(word.as_str(), "--version" | "-V");
            wants_version |= version;
            !version
        })
        .cloned()
        .collect();
    // A global flag that takes a value would swallow the command's name
    // here, so those are written `--data-dir=DIR` before the command, or
    // anywhere after it. Say so instead of misreading.
    for word in &before {
        let name = word.trim_start_matches('-');
        if GLOBAL
            .iter()
            .any(|flag| flag.name == name && flag.value.is_some())
        {
            return Err(Failure::usage(format!(
                "before the command, write {word}=VALUE; or give {word} VALUE after it"
            )));
        }
    }
    let early = Args::parse(&before, &[])?;
    if wants_version {
        return Ok(Asked::Text(version()));
    }
    let Some((name, rest)) = after.split_first() else {
        if early.has("help") {
            return Ok(Asked::Text(help()));
        }
        return Ok(Asked::Screen(early));
    };
    match name.as_str() {
        "version" => return Ok(Asked::Text(version())),
        "help" => {
            let text = match rest.first().map(String::as_str) {
                None => help(),
                Some("exit-codes") => exit_codes(),
                Some(topic) => help_for(find_command(topic)?),
            };
            return Ok(Asked::Text(text));
        }
        _ => {}
    }
    let command = find_command(name)?;
    // The action is the next word when the command has named actions.
    let named = command.actions.iter().any(|action| !action.name.is_empty());
    let (action, rest) = if named {
        let word = rest.iter().position(|word| !word.starts_with('-'));
        match word {
            Some(at) => {
                let action = command
                    .actions
                    .iter()
                    .find(|action| action.name == rest[at])
                    .ok_or_else(|| {
                        Failure::usage(format!(
                            "'{}' is not something 'ferry {}' does: {}",
                            rest[at],
                            command.name,
                            action_names(command)
                        ))
                    })?;
                let mut rest = rest.to_vec();
                rest.remove(at);
                (action, rest)
            }
            None if rest.iter().any(|word| word == "--help" || word == "-h") => {
                return Ok(Asked::Text(help_for(command)));
            }
            None => {
                return Err(Failure::usage(format!(
                    "'ferry {}' needs to be told what to do: {}",
                    command.name,
                    action_names(command)
                )));
            }
        }
    } else {
        (&command.actions[0], rest.to_vec())
    };
    let mut args = Args::parse(&rest, action.flags)?;
    args.inherit(early);
    if args.has("help") {
        return Ok(Asked::Text(help_for(command)));
    }
    let name = format!("{} {}", command.name, action.name);
    Ok(Asked::Run(name.trim_end().to_owned(), action, args))
}

fn action_names(command: &Command) -> String {
    command
        .actions
        .iter()
        .map(|action| action.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A command line's name, for the log and the lock: `sync run`. What is
/// not a command has none.
fn name_of(raw: &[String]) -> String {
    match read(raw) {
        Ok(Asked::Run(name, _, _)) => name,
        _ => "help".to_owned(),
    }
}

/// Enough to report a failure in the right form before the line is fully
/// read.
fn wants_json(raw: &[String]) -> bool {
    raw.iter()
        .take_while(|word| *word != "--")
        .any(|word| word == "--json")
}

/// Runs an action to its end, or until the caller stops it, and puts right
/// what it leaves behind. The same in a process of its own and in a daemon.
async fn perform(app: &Arc<App>, action: &Action, args: Args) -> Result<(), Failure> {
    let result = {
        let work = (action.run)(Arc::clone(app), args);
        tokio::select! {
            biased;
            stop = app.caller.stopped(), if !app.winds_down_itself() => Err(match stop {
                Stop::Person => Failure::Quiet(fail::exit_for(ErrorKind::Cancelled)),
                Stop::Daemon => Failure::new(
                    ErrorKind::Cancelled,
                    "cli.daemon.stopped",
                    "the daemon stopped before the command had ended. A sync goes on with its \
                     next run",
                ),
            }),
            result = work => result,
        }
    };
    app.finish().await;
    result
}

/// Ends a command: says how it failed, if it did, and returns its status.
fn close(out: &Out, result: Result<(), Failure>) -> u8 {
    match result {
        Ok(()) => 0,
        Err(failure) => {
            out.failure(&failure);
            failure.exit()
        }
    }
}

/// Carries out a command line inside a daemon.
pub(crate) fn carry_out(raw: &[String], caller: &Arc<dyn Caller>, within: &Arc<Within>) -> u8 {
    let out = Out::new(wants_json(raw), Arc::clone(caller));
    let result = read(raw).and_then(|asked| {
        let (what, action, args) = match asked {
            Asked::Text(text) => {
                out.text(&text);
                return Ok(());
            }
            Asked::Screen(_) => return Err(Failure::usage("a command is needed")),
            Asked::Run(what, action, args) => (what, action, args),
        };
        if what.starts_with("daemon") {
            return Err(Failure::usage("a daemon cannot be asked about daemons"));
        }
        let within = Some(Arc::clone(within));
        let app = Arc::new(App::new(&what, &args, caller, within, Instant::now())?);
        ferry_ffi::runtime::block_on(async move { Ok(perform(&app, action, args).await) })?
    });
    close(&out, result)
}

/// Runs a command typed in this process's terminal: by the daemon when one
/// runs, and otherwise here, with the data folder locked (SPEC §28.2).
async fn run_typed(
    raw: &[String],
    what: &str,
    action: &'static Action,
    args: Args,
    terminal: &Arc<ThisTerminal>,
) -> Result<u8, Failure> {
    let since = Instant::now();
    let here = HERE.contains(&what.split(' ').next().unwrap_or_default());
    let caller: Arc<dyn Caller> = Arc::clone(terminal) as _;
    loop {
        let app = Arc::new(App::new(what, &args, &caller, None, since)?);
        if !here && let Some(connection) = app.daemon().await? {
            match through::run(connection, raw).await {
                Outcome::Ended(status) => return Ok(status),
                Outcome::NotBegun => app.wait_for_daemon().await?,
                Outcome::Refused(why) => {
                    return Err(Failure::new(
                        ErrorKind::Internal,
                        "cli.daemon.refused",
                        format!("the daemon refused the command: {why}"),
                    ));
                }
                Outcome::Lost => {
                    return Err(Failure::new(
                        ErrorKind::Internal,
                        "cli.daemon.lost",
                        "the daemon went away before the command had ended. A sync goes on with \
                         its next run; look before giving another command again",
                    ));
                }
            }
            continue;
        }
        let interrupts = tokio::spawn({
            let terminal = Arc::clone(terminal);
            async move {
                while tokio::signal::ctrl_c().await.is_ok() {
                    terminal.interrupt();
                }
            }
        });
        let result = perform(&app, action, args.clone()).await;
        interrupts.abort();
        match result {
            Err(Failure::DaemonCame) if app.can_be_given_again() => app.wait_for_daemon().await?,
            result => return Ok(close(&app.out, result)),
        }
    }
}

/// Runs the tool and returns its exit status.
fn run(raw: &[String]) -> u8 {
    let terminal = Arc::new(ThisTerminal::default());
    let out = Out::new(wants_json(raw), Arc::clone(&terminal) as _);
    let result = read(raw).and_then(|asked| match asked {
        Asked::Text(text) => {
            out.text(&text);
            Ok(0)
        }
        // A script never hangs on a screen.
        Asked::Screen(_) if !screen::can_be_shown() => {
            out.text(&help());
            Ok(fail::EXIT_USAGE)
        }
        Asked::Screen(args) => ferry_ffi::runtime::block_on(async {
            Ok(screen::show(&args, &terminal).await.map(|()| 0))
        })?,
        Asked::Run(what, action, args) => ferry_ffi::runtime::block_on(async {
            Ok(run_typed(raw, &what, action, args, &terminal).await)
        })?,
    });
    match result {
        Ok(status) => status,
        Err(failure) => close(&out, Err(failure)),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(run(&args))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_owned()).collect()
    }

    fn text_of(line: &[&str]) -> String {
        match read(&words(line)) {
            Ok(Asked::Text(text)) => text,
            Ok(_) => panic!("{line:?} would run something"),
            Err(failure) => panic!("{line:?}: {}", failure.text()),
        }
    }

    #[test]
    fn version_prints_the_build_identity() {
        for line in [&["--version"][..], &["-V"], &["version"]] {
            assert!(text_of(line).starts_with(&format!("ferry {}", env!("CARGO_PKG_VERSION"))));
        }
    }

    #[test]
    fn help_lists_every_command_and_every_command_has_help() {
        let all = text_of(&["help"]);
        assert_eq!(all, text_of(&["--help"]));
        assert!(matches!(read(&[]), Ok(Asked::Screen(_))));
        for command in COMMANDS {
            assert!(
                all.contains(&format!("  {:<12} ", command.name)),
                "{}",
                command.name
            );
            let own = text_of(&["help", command.name]);
            assert_eq!(own, text_of(&[command.name, "--help"]));
            for action in command.actions {
                assert!(own.contains(action.summary));
                for flag in action.flags {
                    assert!(own.contains(&format!("--{}", flag.name)));
                }
            }
        }
        assert!(text_of(&["help", "exit-codes"]).contains(" 11  locked"));
    }

    #[test]
    fn the_table_is_well_formed() {
        let mut names = std::collections::BTreeSet::new();
        for command in COMMANDS {
            assert!(
                names.insert(command.name),
                "{} is listed twice",
                command.name
            );
            assert!(!command.actions.is_empty());
            let unnamed = command.actions.iter().filter(|a| a.name.is_empty()).count();
            assert!(
                unnamed == 0 || command.actions.len() == 1,
                "{}: one unnamed action, or only named ones",
                command.name
            );
            for action in command.actions {
                let mut seen = std::collections::BTreeSet::new();
                let mut shorts = std::collections::BTreeSet::new();
                for flag in action.flags.iter().chain(GLOBAL) {
                    assert!(
                        seen.insert(flag.name),
                        "{} {}: --{} twice",
                        command.name,
                        action.name,
                        flag.name
                    );
                    if let Some(short) = flag.short {
                        assert!(shorts.insert(short), "{}: -{short} twice", command.name);
                    }
                }
            }
        }
    }

    #[test]
    fn a_wrong_command_line_is_a_usage_failure() {
        for line in [
            &["teleport"][..],
            &["vault"],
            &["vault", "explode"],
            &["ls", "--nope"],
            &["--data-dir", "/x", "ls"],
            &["help", "teleport"],
        ] {
            match read(&words(line)) {
                Err(failure) => assert_eq!(failure.exit(), 2, "{line:?}"),
                Ok(_) => panic!("{line:?} was accepted"),
            }
        }
    }

    #[test]
    fn global_flags_are_read_on_either_side_of_the_command() {
        for line in [
            &["--json", "--data-dir=/d", "vault", "list"][..],
            &["vault", "--json", "list", "--data-dir", "/d"],
            &["vault", "list", "--data-dir=/d", "--json"],
        ] {
            let Ok(Asked::Run(_, action, args)) = read(&words(line)) else {
                panic!("{line:?} was not read as a command");
            };
            assert_eq!(action.name, "list");
            assert!(args.has("json"), "{line:?}");
            assert_eq!(args.value("data-dir"), Some("/d"), "{line:?}");
        }
    }
}

//! `ferry`: the command-line build of the core.
//!
//! It runs the same syncs as the apps, over the same API (`ferry-ffi`), on
//! a Mac or a Linux box. It is also the test harness: the engine is proven
//! here, against local folders and containers, before anything touches a
//! phone (ROADMAP §2, phase 1).
//!
//! The commands and flags are part of Ferry's public surface (SPEC §24):
//! removing one, or changing what it means, is a major version.
//!
//! Each command becomes its own file, `src/cmd/<name>.rs`, registered in
//! the table below, so several people can add commands without editing the
//! same lines (AGENTS.md). Today the table only says when each arrives.

// A command-line tool's whole job is writing to the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::process::ExitCode;

use ferry_ffi::BuildInfo;

/// A command the tool will have, and the phase it arrives in.
struct Planned {
    name: &'static str,
    phase: u8,
    summary: &'static str,
}

/// The command groups of ARCHITECTURE §9.5, in the order `--help` lists them.
const PLANNED: &[Planned] = &[
    Planned {
        name: "sync",
        phase: 1,
        summary: "plan, run, approve and inspect syncs",
    },
    Planned {
        name: "ls",
        phase: 1,
        summary: "list a folder in any location",
    },
    Planned {
        name: "connection",
        phase: 1,
        summary: "add, test and remove connections",
    },
    Planned {
        name: "vault",
        phase: 1,
        summary: "unlock, lock and inspect Cryptomator vaults",
    },
    Planned {
        name: "config",
        phase: 4,
        summary: "export and import the configuration",
    },
    Planned {
        name: "git",
        phase: 5,
        summary: "clone a repository and run its one-button sync",
    },
    Planned {
        name: "serve",
        phase: 6,
        summary: "serve locations over HTTPS and WebDAV",
    },
];

/// Exit status for "you asked for something this build cannot do".
const EXIT_USAGE: u8 = 2;

fn help() -> String {
    let mut out = format!(
        "ferry {}\nSync-first file manager: the command-line build of the Ferry core.\n\n\
         Usage: ferry <command> [options]\n       ferry --version | --help\n\nCommands:\n",
        BuildInfo::current()
    );
    for p in PLANNED {
        out.push_str(&format!(
            "  {:<12} {} (arrives in phase {})\n",
            p.name, p.summary, p.phase
        ));
    }
    out.push_str(
        "\nNo command is built yet. This binary exists so the build, the version\n\
         plumbing and the release pipeline are real from the first commit.\n\
         See ROADMAP.md for what arrives when.\n",
    );
    out
}

/// Runs the tool. Returns the exit status and what to print, split by stream.
fn run(args: &[String]) -> (u8, String, String) {
    let Some(first) = args.first().map(String::as_str) else {
        return (0, help(), String::new());
    };
    match first {
        "--version" | "-V" | "version" => (
            0,
            format!("ferry {}\n", BuildInfo::current()),
            String::new(),
        ),
        "--help" | "-h" | "help" => (0, help(), String::new()),
        name => match PLANNED.iter().find(|p| p.name == name) {
            Some(p) => (
                EXIT_USAGE,
                String::new(),
                format!(
                    "ferry: '{}' is not built yet. It arrives in phase {}. See ROADMAP.md.\n",
                    p.name, p.phase
                ),
            ),
            None => (
                EXIT_USAGE,
                String::new(),
                format!("ferry: '{name}' is not a ferry command. Try 'ferry --help'.\n"),
            ),
        },
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (status, out, err) = run(&args);
    print!("{out}");
    eprint!("{err}");
    ExitCode::from(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn version_prints_the_build_identity() {
        let (status, out, err) = run(&args(&["--version"]));
        assert_eq!(status, 0);
        assert!(out.starts_with(&format!("ferry {}", env!("CARGO_PKG_VERSION"))));
        assert!(err.is_empty());
    }

    #[test]
    fn no_arguments_prints_help() {
        let (status, out, _) = run(&[]);
        assert_eq!(status, 0);
        assert!(out.contains("Usage: ferry"));
    }

    #[test]
    fn a_planned_command_fails_and_says_when_it_arrives() {
        let (status, out, err) = run(&args(&["sync", "run"]));
        assert_eq!(status, EXIT_USAGE);
        assert!(out.is_empty());
        assert!(err.contains("arrives in phase 1"));
    }

    #[test]
    fn an_unknown_command_fails_without_pretending() {
        let (status, _, err) = run(&args(&["teleport"]));
        assert_eq!(status, EXIT_USAGE);
        assert!(err.contains("not a ferry command"));
    }
}

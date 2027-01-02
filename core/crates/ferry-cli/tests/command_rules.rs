//! What the files of `src/cmd` may not use (ARCHITECTURE §15.2).
//!
//! A command may run in the daemon, where this process's terminal, folder,
//! environment and end are somebody else's. It reaches its caller by `App`
//! only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

/// What is refused, and what to use instead.
const REFUSED: &[(&str, &str)] = &[
    ("print!(", "app.out"),
    ("println!(", "app.out"),
    ("eprint!(", "app.out"),
    ("eprintln!(", "app.out"),
    ("dbg!(", "app.out"),
    ("io::stdout", "app.out"),
    ("io::stderr", "app.out"),
    ("io::stdin", "app.read or app.read_line"),
    ("env::", "app.caller.variable"),
    ("current_dir", "app.at"),
    ("path::absolute", "app.at, before it"),
    ("process::exit", "a Failure"),
    ("process::abort", "a Failure"),
    (
        "thread::sleep",
        "tokio::time::sleep, so that the command can be stopped",
    ),
    ("ctrl_c", "app.caller.stopped"),
    ("/dev/tty", "app.caller.ask"),
    (
        ".wait().await",
        "app.ended, which stops the work with the command",
    ),
];

/// The exceptions, each with its reason.
const ALLOWED: &[(&str, &str, &str)] = &[
    ("daemon.rs", "env::", "never run by a daemon; starts one"),
    ("daemon.rs", "current_dir", "gives the new daemon a folder"),
    ("daemon.rs", "path::absolute", "after app.at"),
    ("location.rs", "path::absolute", "after app.at"),
    (
        "github.rs",
        ".wait().await",
        "a sign-in has a guard of its own",
    ),
];

#[test]
fn a_command_reaches_its_caller_by_the_app_only() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cmd");
    let mut wrong = Vec::new();
    let mut needed = vec![false; ALLOWED.len()];
    let mut files = 0;
    // The parts of a command may be in a folder of their own.
    let mut paths = vec![folder];
    while let Some(path) = paths.pop() {
        if path.is_dir() {
            paths.extend(
                std::fs::read_dir(path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        files += 1;
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap();
            for (refused, instead) in REFUSED {
                if !code.contains(refused) {
                    continue;
                }
                let allowed = ALLOWED
                    .iter()
                    .position(|(file, what, _)| *file == name && what == refused);
                match allowed {
                    Some(at) => needed[at] = true,
                    None => wrong.push(format!("{name}:{}: {refused}: use {instead}", number + 1)),
                }
            }
        }
    }
    assert!(files > 20, "found only {files} files");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for (needed, allowed) in needed.iter().zip(ALLOWED) {
        assert!(needed, "no longer needed: {allowed:?}");
    }
}

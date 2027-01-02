//! Text for a shell on the computer. **The one place where a path becomes
//! part of a command** (SPEC §8.12).
//!
//! What SSH sends is one string, which the computer gives to whatever
//! shell the account has: `sh`, `bash`, `zsh`, `fish`, `tcsh`. They do not
//! agree on how to quote. So the command is always `exec /bin/sh -c '…'`,
//! with nothing between the quotes that any of them treats specially, and
//! every byte of a path that is not a plain letter, digit or one of `/._-`
//! is written as an octal number that `printf` in that `sh` turns back.
//!
//! Commands for files on a computer without SFTP ([`super::shell`]) take
//! another road: the login shell only starts `/bin/sh`, which then reads
//! them from its input. No other shell ever sees them, so a path is a
//! [`word`] there, and a small file's content is [`text`].

use std::fmt::Write as _;

/// The command that runs `then` in `folder`, a path as the computer has it.
/// `None` is the home folder, where a command starts by itself.
///
/// A folder that cannot be entered is said on the terminal, by the shell's
/// own message, and `then` runs in the home folder.
///
/// `then` is this crate's own text, never a person's: it must not contain a
/// single quote, a `!`, a line break, or a backslash other than the `\0` of
/// an octal number, which every shell leaves alone.
pub(super) fn run_in(folder: Option<&str>, then: &str) -> String {
    debug_assert!(
        !then
            .replace("\\0", "")
            .contains(['\'', '\\', '!', '\n', '\r'])
    );
    let mut script = String::from("exec /bin/sh -c '");
    if let Some(folder) = folder {
        enter(&mut script, folder);
    }
    script.push_str(then);
    script.push('\'');
    script
}

/// Text for `sh` that goes to `folder`.
fn enter(script: &mut String, folder: &str) {
    script.push_str("d=");
    spell(script, folder);
    script.push_str("; cd -- \"${d%x}\"; ");
}

/// Text for `sh` whose value is `text` and an `x`. A command's output loses
/// its line breaks at the end, and a folder's name may end in one: the x
/// keeps them, and `${d%x}` takes it off again.
fn spell(script: &mut String, text: &str) {
    script.push_str("$(printf %b \"");
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"/._-".contains(&byte) {
            script.push(char::from(byte));
        } else {
            let _ = write!(script, "\\0{byte:03o}");
        }
    }
    script.push_str("x\")");
}

/// Starts `/bin/sh` in place of the login shell. What it is to do comes over
/// its input.
pub(super) const PLAIN_SHELL: &str = "exec /bin/sh";

/// A word for a `/bin/sh` that reads its commands from its input: exactly
/// `value`, whatever is in it. **Not for a login shell.**
///
/// Between single quotes `sh` changes nothing, line breaks and bytes beyond
/// ASCII included. Only the quote itself has to stand outside.
pub(super) fn word(value: &str) -> String {
    let mut word = String::with_capacity(value.len() + 2);
    word.push('\'');
    for (index, part) in value.split('\'').enumerate() {
        if index > 0 {
            word.push_str("'\\''");
        }
        word.push_str(part);
    }
    word.push('\'');
    word
}

/// A word for the same `sh` that `printf` turns into exactly these bytes:
/// how the content of a small file travels. What is not plain text is an
/// octal number, NUL included, which no variable of a shell could hold.
pub(super) fn text(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() + bytes.len() / 4 + 2);
    text.push('\'');
    for (index, &byte) in bytes.iter().enumerate() {
        match byte {
            // printf would look for a switch there.
            b'-' if index == 0 => text.push_str("\\055"),
            b'%' => text.push_str("%%"),
            b'\n' | b'\t' => text.push(char::from(byte)),
            b' '..=b'~' if !matches!(byte, b'\'' | b'\\') => text.push(char::from(byte)),
            _ => {
                let _ = write!(text, "\\{byte:03o}");
            }
        }
    }
    text.push('\'');
    text
}

/// Starts the first of `programs` that is there, in place of the shell, and
/// prints `mark` before it does. Start-up files that print something are so
/// told apart from the program's own answer. `programs` and `mark` are this
/// crate's own text.
pub(super) fn start_first(programs: &[&str], mark: &str) -> String {
    let mut then = String::from("for p in");
    for program in programs {
        then.push(' ');
        then.push_str(program);
    }
    let _ = write!(
        then,
        "; do if test -x $p; then printf %s {mark}; exec $p; fi; done; exit 127"
    );
    run_in(None, &then)
}

/// Takes files in `folder` by the protocol of `scp`, after printing `mark`.
pub(super) fn start_scp(folder: &str, mark: &str) -> String {
    let mut then = format!("{MORE_PATH}d=");
    spell(&mut then, folder);
    let _ = write!(then, "; printf %s {mark}; exec scp -p -t \"${{d%x}}\"");
    run_in(None, &then)
}

/// Writes what comes over the input to a new file. `mark` is printed once
/// the file is open; a name that is taken is refused by the shell. With
/// `private` nobody but the account can read it meanwhile.
pub(super) fn start_cat(file: &str, mark: &str, private: bool) -> String {
    let mask = if private { "umask 077; " } else { "" };
    let mut then = format!("{MORE_PATH}LC_ALL=C; export LC_ALL; {mask}set -C; d=");
    spell(&mut then, file);
    let _ = write!(
        then,
        "; {{ printf %s {mark} >&3; exec cat; }} 3>&1 >\"${{d%x}}\""
    );
    run_in(None, &then)
}

/// The places of ordinary programs, for an account whose start-up files
/// leave `PATH` short.
pub(super) const MORE_PATH: &str =
    "PATH=$PATH:/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin:/opt/bin; export PATH; ";

/// Adds the places where people have `mosh-server` that a command over SSH
/// does not look in: it gets a shorter `PATH` than a terminal does.
const WIDER_PATH: &str = "PATH=$PATH:/usr/local/bin:/opt/homebrew/bin:\
                          /home/linuxbrew/.linuxbrew/bin:/opt/local/bin; export PATH; ";

/// What is printed when there is no `mosh-server`.
pub(super) const NO_MOSH: &str = "ferry-no-mosh";

/// What is printed when there is one.
pub(super) const MOSH: &str = "ferry-mosh-here";

/// Asks whether the computer has `mosh-server`.
pub(super) fn has_mosh() -> String {
    run_in(
        None,
        &format!("{WIDER_PATH}command -v mosh-server >/dev/null 2>&1 && echo {MOSH}"),
    )
}

/// Starts `mosh-server` with the account's own shell in `folder`, `first`
/// run before it. `first` may be any text for `sh`.
///
/// It is the program inside the terminal that goes to the folder, so that a
/// folder that is gone is said there, as in a terminal over SSH.
pub(super) fn start_mosh(folder: Option<&str>, first: &str) -> String {
    let mut inside = first.to_owned();
    if let Some(folder) = folder {
        enter(&mut inside, folder);
    }
    inside.push_str(LOGIN_SHELL);
    let mut then = format!(
        "{WIDER_PATH}command -v mosh-server >/dev/null 2>&1 || {{ echo {NO_MOSH}; exit 0; }}; p="
    );
    spell(&mut then, &inside);
    // mosh-server wants a UTF-8 locale and has a place for one to fall back
    // on. Computers name them differently, and some cannot list them.
    // A week without a word from the app ends the session there: an app the
    // system ended never says goodbye. `-s` answers from the address the
    // app reached.
    then.push_str(
        "; l=$(locale -a 2>/dev/null | grep -iE \"^(C|en_US)[.]utf-?8$\" | head -n 1); \
         test -n \"$l\" || l=$(locale -a 2>/dev/null | grep -iE \"utf-?8$\" | head -n 1); \
         MOSH_SERVER_NETWORK_TMOUT=604800; export MOSH_SERVER_NETWORK_TMOUT; \
         exec mosh-server new -s -c 256 -l \"LANG=${l:-C.UTF-8}\" -- /bin/sh -c \"${p%x}\" 2>&1",
    );
    run_in(None, &then)
}

/// Starts the account's own shell as a login shell.
pub(super) const LOGIN_SHELL: &str = "exec \"${SHELL:-/bin/sh}\" -l";

/// Text for `sh` that is put together of this crate's own text and of values
/// that may be anything: each value becomes a variable, spelled as a path is.
pub(super) struct Script(String);

impl Script {
    pub(super) fn new() -> Self {
        Self(String::new())
    }

    /// `name` is `value` from here on.
    pub(super) fn set(mut self, name: &'static str, value: &str) -> Self {
        let _ = write!(self.0, "{name}=");
        spell(&mut self.0, value);
        let _ = write!(self.0, "; {name}=${{{name}%x}}; ");
        self
    }

    /// This crate's own text, under the rules of [`run_in`].
    pub(super) fn then(mut self, text: &str) -> Self {
        self.0.push_str(text);
        self
    }

    /// The command that runs it, whatever shell the account has.
    pub(super) fn command(&self) -> String {
        run_in(None, &self.0)
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::print_stderr)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// Names a person, or somebody who means harm, could give a folder.
    const NAMES: [&str; 20] = [
        "plain",
        "two words",
        " lead and trail ",
        "it's",
        "a\"b",
        "$(touch pwned)",
        "`touch pwned`",
        "$HOME",
        "-rf",
        "--",
        "a;touch pwned",
        "a&&touch pwned",
        "back\\slash",
        "\\0101",
        "%s%n",
        "new\nline",
        "ends in a line break\n",
        "!!",
        "*?[a]{b,c}~",
        "grüße 日本 🙂",
    ];

    #[test]
    fn every_name_arrives_whole_in_every_shell_here() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let mut tried = 0;
        for shell in ["sh", "bash", "zsh", "dash", "ksh", "csh", "tcsh", "fish"] {
            let there = Command::new(shell)
                .args(["-c", "exit 0"])
                .stdin(Stdio::null())
                .output()
                .is_ok_and(|out| out.status.success());
            if !there {
                eprintln!("skipped: no {shell} on this machine");
                continue;
            }
            tried += 1;
            for name in NAMES {
                let folder = root.join(name);
                std::fs::create_dir_all(&folder).unwrap();
                let command = run_in(folder.to_str(), "pwd -P; echo .");
                let out = Command::new(shell)
                    .args(["-c", &command])
                    .current_dir(&root)
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                assert_eq!(
                    String::from_utf8_lossy(&out.stdout),
                    format!("{}\n.\n", folder.display()),
                    "{shell} with {name:?}: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
        }
        assert!(tried >= 2, "no shells to test with");
        for entry in walk(&root) {
            assert!(!entry.ends_with("pwned"), "a name was run: {entry}");
        }
    }

    fn walk(root: &std::path::Path) -> Vec<String> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(root).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() {
                found.extend(walk(&entry.path()));
            }
            // The folders made above contain the word; a file made by
            // running one is called exactly that.
            if name == "pwned" {
                found.push(name);
            }
        }
        found
    }

    /// Runs `script` as a computer does: a login shell starts `sh`, which
    /// reads the script from its input.
    fn over_the_input(login: &str, folder: &std::path::Path, script: &str) -> Option<Vec<u8>> {
        use std::io::Write as _;
        let mut child = Command::new(login)
            .args(["-c", PLAIN_SHELL])
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let mut input = child.stdin.take().unwrap();
        input.write_all(script.as_bytes()).unwrap();
        drop(input);
        Some(child.wait_with_output().unwrap().stdout)
    }

    #[test]
    fn a_word_and_a_text_arrive_whole_through_every_login_shell_here() {
        let root = tempfile::tempdir().unwrap();
        let every_byte: Vec<u8> = (0..=255).chain((0..=255).rev()).collect();
        let long = "n".repeat(255);
        let mut names: Vec<&str> = NAMES.to_vec();
        names.extend(["'", "''", "a'b'c", "\r", "\t", "~", "#", "&", "%d", &long]);
        let mut tried = 0;
        for login in ["sh", "bash", "zsh", "dash", "ksh", "csh", "tcsh", "fish"] {
            let mut script = String::new();
            let mut wanted = Vec::new();
            for name in &names {
                let _ = writeln!(script, "printf '%s.' {}", word(name));
                wanted.extend_from_slice(name.as_bytes());
                wanted.push(b'.');
            }
            let _ = writeln!(script, "printf {}", text(&every_byte));
            wanted.extend_from_slice(&every_byte);
            // Each of them first: a text that begins with a dash is none of
            // printf's switches.
            for first in 0..=255 {
                let _ = writeln!(script, "printf {}", text(&[first, b'-', b'n']));
                wanted.extend_from_slice(&[first, b'-', b'n']);
            }
            let Some(shown) = over_the_input(login, root.path(), &script) else {
                eprintln!("skipped: no {login} on this machine");
                continue;
            };
            tried += 1;
            assert!(shown == wanted, "{login}");
        }
        assert!(tried >= 2, "no shells to test with");
        assert!(walk(root.path()).is_empty(), "a name was run");
    }

    #[test]
    fn a_folder_that_is_gone_still_leaves_a_shell() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let out = Command::new("sh")
            .args(["-c", &run_in(Some("/no/such folder"), "pwd -P")])
            .current_dir(&home)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_end(),
            home.to_str().unwrap()
        );
        assert!(!out.stderr.is_empty(), "the person is told");
    }

    #[test]
    fn a_value_arrives_whole_in_a_script() {
        for shell in ["sh", "bash", "zsh", "dash", "csh", "tcsh", "fish"] {
            for name in NAMES {
                let script = Script::new().set("v", name).then("printf %s \"$v\"");
                let out = Command::new(shell)
                    .args(["-c", &script.command()])
                    .stdin(Stdio::null())
                    .output();
                let Ok(out) = out else { break };
                assert_eq!(String::from_utf8_lossy(&out.stdout), name, "{shell}");
            }
        }
    }

    #[test]
    fn without_a_folder_nothing_is_added() {
        assert_eq!(run_in(None, "echo ok"), "exec /bin/sh -c 'echo ok'");
    }
}

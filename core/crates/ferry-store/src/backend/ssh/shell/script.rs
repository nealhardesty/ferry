//! What is said to the computer's `/bin/sh`: the functions it is given at
//! the start, and the form of a question and its answer.
//!
//! **Nothing is believed before its end was seen.** A question is one
//! compound command, so a shell that got only the first half of it, because
//! the line was cut, finds a mistake in it and does nothing. Its answer ends
//! with a mark no file can contain, since it is made up by chance for this
//! connection, and the command's own status behind it. An answer without
//! that end is no answer.
//!
//! All variables and functions are this crate's own text. A path or a
//! content comes in through [`quote::word`] and [`quote::text`] and no
//! other way.

use std::fmt::Write as _;

use super::tools::{Hands, Style, Summing, Tools};
use crate::backend::ssh::quote::{self, word};

/// What every shell is told first: to speak plain English and universal
/// time, whatever the account prefers.
///
/// The `sleep` of `f_beat` is left behind when its loop is ended, so it holds
/// nothing of the channel, which would stay open as long as it sleeps.
const MANNERS: &str = "\
LC_ALL=C; LANG=C; TZ=UTC0; export LC_ALL LANG TZ
unset TMOUT CDPATH ENV BASH_ENV QUOTING_STYLE TIME_STYLE
unset BLOCK_SIZE LS_BLOCK_SIZE DF_BLOCK_SIZE BLOCKSIZE POSIXLY_CORRECT
set -f
f_run() { e=$(\"$@\" 2>&1 >/dev/null); s=$?; }
f_out() { { e=$(\"$@\" 2>&1 >&3); s=$?; } 3>&1; }
f_beat() { (while sleep 5 2>/dev/null; do echo . >&2; done) >/dev/null & b=$!; }
f_rest() { kill \"$b\" 2>/dev/null; wait \"$b\" 2>/dev/null; }
";

/// The first thing said to a shell.
pub(super) fn manners(mark: &str) -> String {
    format!("{}\n{MANNERS}M={}\n", quote::MORE_PATH, word(mark))
}

/// The functions that fit the computer's programs.
pub(super) fn functions(tools: &Tools) -> String {
    let mut text = String::new();
    let style = tools.style;
    let _ = writeln!(text, "f_stat() {{ {} \"$@\"; }}", style.command());
    // One file: y and what it is, or n and why not.
    text.push_str(
        "f_one() {\n\
         if o=$(f_stat \"$1\" 2>&1); then printf '%sy%s\\n' \"$M\" \"$o\"\n\
         else printf '%sn%s\\n' \"$M\" \"$o\"; fi\n}\n",
    );
    // Several: a and a line for each, in order. ls sorts, and prints names
    // that may hold line breaks, so it is asked for one at a time.
    if style.is_ls() {
        text.push_str("f_all() { for f do f_one \"$f\"; done; }\n");
    } else {
        text.push_str(
            "f_all() {\n\
             if o=$(f_stat \"$@\" 2>&1); then printf '%sa%s\\n' \"$M\" \"$o\"\n\
             else for f do f_one \"$f\"; done; fi\n}\n",
        );
    }
    // A path and the folders above it, from the top. What is there is
    // looked at with one program; the first that is not is looked at alone,
    // for its reason: that a shell cannot see it is no proof that it is
    // gone.
    text.push_str(
        "f_way() {\n\
         n=\n\
         for f do\n\
         shift\n\
         if [ -z \"$n\" ]; then\n\
         if [ -e \"$f\" ] || [ -L \"$f\" ]; then set -- \"$@\" \"$f\"; else n=$f; fi\n\
         fi\n\
         done\n\
         [ $# -eq 0 ] || f_all \"$@\"\n\
         [ -z \"$n\" ] || f_one \"$n\"\n}\n",
    );
    let sum = match tools.summing {
        Some(Summing::Cksum) => "cksum <\"$1\"",
        Some(Summing::Sha256) => "sha256sum <\"$1\"",
        None => "echo none",
    };
    let _ = writeln!(text, "f_sum() {{ {sum}; }}");
    // The disk a folder is on, or nothing when no program says it: its
    // number, and its device and where it is mounted. Either alone misses
    // some: the parts of one Btrfs disk share a mount and differ in the
    // number, and one disk mounted twice has one number.
    let number = match style {
        Style::StatC => "stat -c %d \"$1\" 2>/dev/null",
        Style::StatF => "stat -f %d \"$1\" 2>/dev/null",
        Style::LsFullTime | Style::LsE | Style::LsPlain => ":",
    };
    let _ = write!(
        text,
        "f_disk() {{\n\
         a=$({number}); \
         b=$(df -Pk \"$1\" 2>/dev/null | {{ read -r a; read -r a b c d p m && printf '%s %s' \"$a\" \"$m\"; }})\n\
         [ -z \"$a$b\" ] || printf '%s' \"$a $b\"\n}}\n",
    );
    // Whether two folders are on one disk. mv would copy from disk to disk
    // without saying so, and a cut line would leave half a folder. What is
    // not known counts as another disk.
    text.push_str(
        "f_same() { a=$(f_disk \"$1\"); [ -n \"$a\" ] && [ \"$a\" = \"$(f_disk \"$2\")\" ]; }\n",
    );
    // Renames to a name that is free.
    let _ = write!(
        text,
        "f_move() {{\n\
         if [ -e \"$2\" ] || [ -L \"$2\" ]; then s=1; e='File exists'; return; fi\n\
         f_run mv {} \"$1\" \"$2\"\n\
         if [ \"$s\" -eq 0 ] && {{ [ -e \"$1\" ] || [ -L \"$1\" ]; }}; then s=1; e='File exists'; fi\n}}\n",
        tools.move_new
    );
    // Gives a finished temporary file a name that is free. A hard link is
    // refused by the disk itself when the name is taken. Where the disk has
    // none, it is looked and then renamed. Should a folder have taken the
    // name in the same moment, the link is inside it, and is taken out.
    text.push_str(
        "f_place() {\n\
         if [ -e \"$2\" ] || [ -L \"$2\" ]; then s=1; e='File exists'; return; fi\n\
         f_run ln \"$1\" \"$2\"\n\
         if [ \"$s\" -eq 0 ]; then\n\
         if [ -d \"$2\" ]; then rm -f \"$2/${1##*/}\"; s=1; e='File exists'\n\
         else rm -f \"$1\" 2>/dev/null; fi\n\
         return\n\
         fi\n\
         case $e in *'File exists'*) ;; *) f_move \"$1\" \"$2\" ;; esac\n}\n",
    );
    // Puts a temporary file in an old one's place, in one step: both are in
    // one folder. Should a folder have come there, nothing is replaced.
    text.push_str(
        "f_over() {\n\
         if [ -d \"$2\" ]; then s=1; e='Is a directory'; return; fi\n\
         f_run mv -f \"$1\" \"$2\"\n\
         if [ \"$s\" -eq 0 ] && [ -d \"$2\" ]; then\n\
         rm -f \"$2/${1##*/}\"; s=1; e='Is a directory'\n\
         fi\n}\n",
    );
    // The program find hands files to.
    let _ = writeln!(text, "L={}", word(&listing(style)));
    text
}

/// What is done with a batch of files find has found. Each begins with the
/// mark and a letter; `b` closes the batch and says how many there are.
///
/// `find` does not say everywhere that a program it started failed
/// (BusyBox), so each batch answers for itself. A file that is gone by the
/// time it is looked at is none; anything else that fails is said (`x`).
/// `xargs` with nothing to hand over starts its program all the same.
fn listing(style: Style) -> String {
    // The shell prints the names, and the program only what the files are.
    // That of uutils would change a name that is not UTF-8, and that of the
    // BSDs leaves out the last line break after one that ends in one.
    let one = style.command();
    format!(
        "m=$0\n\
         [ \"$#\" -gt 0 ] || exit 0\n\
         printf \"${{m}}p%s\\n\" \"$@\"; printf '%sl\\n' \"$m\"\n\
         {{ {one} \"$@\" 2>/dev/null; s=$?; }}\n\
         if [ \"$s\" -eq 0 ]; then printf '%sb%s\\n' \"$m\" \"$#\"; exit 0; fi\n\
         printf '%sr\\n' \"$m\"; n=0\n\
         for f do\n\
         if o=$({one} \"$f\" 2>&1); then\n\
         printf '%sp%s\\n%so%s\\n' \"$m\" \"$f\" \"$m\" \"$o\"; n=$((n+1))\n\
         else case $o in\n\
         *'No such file or directory'|*'No such file or directory (os error 2)') ;;\n\
         *) printf '%sx%s\\n' \"$m\" \"$o\" ;;\n\
         esac; fi\n\
         done\n\
         printf '%sb%s\\n' \"$m\" \"$n\"\n"
    )
}

/// Lists a folder, or everything below it. `folder` has no slash at its end.
pub(super) fn list(tools: &Tools, folder: &str, deep: bool) -> String {
    let prune = if deep { "" } else { "-prune " };
    let inside = word(&format!("{folder}/."));
    let folder = word(if folder.is_empty() { "/" } else { folder });
    let found = format!("find \"$d\" ! -name . {prune}");
    let listed = match tools.hands {
        Hands::Many => format!("f_out {found}-exec /bin/sh -c \"$L\" \"$M\" {{}} +"),
        Hands::One => format!("f_out {found}-exec /bin/sh -c \"$L\" \"$M\" {{}} ';'"),
        // The status of a pipe is that of its end, so find's own stands
        // behind its messages.
        Hands::Piped => format!(
            "f_find() {{ {{ {found}-print0; echo \"=$?\" >&2; }} |\n\
             xargs -0 /bin/sh -c \"$L\" \"$M\"; }}\n\
             f_out f_find\n\
             case $e in *=0) ;; *) s=1 ;; esac\n\
             e=${{e%=*}}"
        ),
    };
    format!(
        "d={inside}\n\
         {listed}\n\
         [ -d {folder} ] || {{ s=1; e='No such file or directory'; }}"
    )
}

/// A whole question, the `number`th on its line.
pub(super) fn question(number: u32, body: &str, slow: bool) -> String {
    let (beat, rest) = if slow {
        ("f_beat\n", "f_rest\n")
    } else {
        ("", "")
    };
    format!(
        "{{ s=0; e=\n{beat}{body}\n{rest}\
         printf '\\n%s{number}:%s\\n%s\\n%s{number}.\\n' \"$M\" \"$s\" \"$e\" \"$M\"\n\
         }} </dev/null\n"
    )
}

/// What begins the end of an answer.
pub(super) fn end_of(mark: &str, number: u32) -> String {
    format!("\n{mark}{number}:")
}

/// What ends it.
pub(super) fn very_end_of(mark: &str, number: u32) -> String {
    format!("\n{mark}{number}.\n")
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::print_stderr)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    /// Of `rm 'foo'\''bar'` the first half is a command too, and about
    /// another file. Cut at any byte, a question does nothing.
    #[test]
    fn half_a_question_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("foo");
        std::fs::write(&other, "x").unwrap();
        let wanted = format!("{}'bar", other.display());
        let start = manners("~mark~");
        let asked = question(1, &format!("f_run rm {}", word(&wanted)), true);
        let mut tried = 0;
        for shell in ["sh", "dash", "ash", "bash", "ksh", "zsh"] {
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
            for length in 0..asked.len() {
                std::fs::write(&wanted, "x").unwrap();
                let mut child = Command::new(shell)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                let mut input = child.stdin.take().unwrap();
                input.write_all(start.as_bytes()).unwrap();
                input.write_all(&asked.as_bytes()[..length]).unwrap();
                drop(input);
                child.wait().unwrap();
                assert!(other.exists(), "{shell}, cut at {length}: another file");
                // From the closing brace on it is whole.
                let whole = length > asked.rfind('}').unwrap();
                assert!(
                    whole || std::path::Path::new(&wanted).exists(),
                    "{shell}, cut at {length}: {}",
                    &asked[..length]
                );
            }
        }
        assert!(tried > 0);
    }
}

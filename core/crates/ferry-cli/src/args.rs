//! Reading a command line.
//!
//! Hand-written and small: the tool has a fixed table of commands, each
//! with a handful of flags, and the same table drives parsing, `--help`
//! and the shell completions, so the three cannot disagree.

use std::collections::{BTreeMap, VecDeque};
use std::str::FromStr;

use crate::fail::Failure;

/// One `--flag` a command takes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Flag {
    /// Its long name, without the dashes.
    pub name: &'static str,
    /// A one-letter form, when it has one.
    pub short: Option<char>,
    /// What its value is called in help. `None` for a switch.
    pub value: Option<&'static str>,
    /// One line for help.
    pub help: &'static str,
}

impl Flag {
    /// A switch: on when present.
    pub(crate) const fn switch(name: &'static str, help: &'static str) -> Self {
        Self {
            name,
            short: None,
            value: None,
            help,
        }
    }

    /// A flag that takes a value.
    pub(crate) const fn value(name: &'static str, value: &'static str, help: &'static str) -> Self {
        Self {
            name,
            short: None,
            value: Some(value),
            help,
        }
    }

    /// The same flag, with a one-letter form.
    pub(crate) const fn short(mut self, short: char) -> Self {
        self.short = Some(short);
        self
    }
}

/// The flags every command takes, wherever they appear on the line.
pub(crate) const GLOBAL: &[Flag] = &[
    Flag::value(
        "data-dir",
        "DIR",
        "where ferry keeps its database (or FERRY_DATA_DIR)",
    ),
    Flag::switch("json", "print the result as JSON"),
    Flag::value(
        "secrets",
        "STORE",
        "where secrets are kept: keychain, keyring, systemd, file or memory (or FERRY_SECRETS)",
    ),
    Flag::switch(
        "password-stdin",
        "read the vault password, or a connection's secret, from standard input",
    ),
    Flag::value(
        "wait",
        "SECONDS",
        "how long to wait for another ferry that has the data folder open (10)",
    ),
    Flag::switch("help", "show help for the command").short('h'),
];

/// A parsed command line: what was given without a flag, and the flags.
#[derive(Debug, Clone, Default)]
pub(crate) struct Args {
    positional: VecDeque<String>,
    values: BTreeMap<&'static str, String>,
}

impl Args {
    /// Reads `raw` against the flags a command takes and the global ones.
    /// `--name value`, `--name=value` and `-n value` are all read; `--`
    /// ends the flags.
    pub(crate) fn parse(raw: &[String], flags: &[Flag]) -> Result<Self, Failure> {
        let mut args = Self::default();
        let known = || flags.iter().chain(GLOBAL);
        let mut raw = raw.iter();
        let mut only_positional = false;
        while let Some(word) = raw.next() {
            if only_positional || word == "-" || !word.starts_with('-') {
                args.positional.push_back(word.clone());
                continue;
            }
            if word == "--" {
                only_positional = true;
                continue;
            }
            let (name, inline) = match word.strip_prefix("--") {
                Some(long) => match long.split_once('=') {
                    Some((name, value)) => (name, Some(value.to_owned())),
                    None => (long, None),
                },
                None => (&word[1..], None),
            };
            let found = if word.starts_with("--") {
                known().find(|flag| flag.name == name)
            } else {
                let mut letters = name.chars();
                match (letters.next(), letters.next()) {
                    (Some(letter), None) => known().find(|flag| flag.short == Some(letter)),
                    _ => None,
                }
            };
            let Some(flag) = found.copied() else {
                return Err(Failure::usage(format!(
                    "'{word}' is not a flag of this command"
                )));
            };
            let value = match (flag.value, inline) {
                (Some(_), Some(value)) => value,
                (Some(what), None) => raw.next().cloned().ok_or_else(|| {
                    Failure::usage(format!(
                        "--{} needs a value: --{} {what}",
                        flag.name, flag.name
                    ))
                })?,
                (None, Some(_)) => {
                    return Err(Failure::usage(format!("--{} takes no value", flag.name)));
                }
                (None, None) => String::new(),
            };
            args.values.insert(flag.name, value);
        }
        Ok(args)
    }

    /// Whether a switch was given.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// A flag's value, when it was given.
    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// A flag's value, which the command cannot do without.
    pub(crate) fn required(&self, name: &str) -> Result<&str, Failure> {
        self.value(name)
            .ok_or_else(|| Failure::usage(format!("--{name} is needed")))
    }

    /// A flag's value as a number.
    pub(crate) fn number<T: FromStr>(&self, name: &str) -> Result<Option<T>, Failure> {
        self.value(name)
            .map(|text| {
                text.parse::<T>()
                    .map_err(|_| Failure::usage(format!("--{name} {text}: not a number it can be")))
            })
            .transpose()
    }

    /// The next argument given without a flag, which must be there.
    pub(crate) fn next(&mut self, what: &str) -> Result<String, Failure> {
        self.positional
            .pop_front()
            .ok_or_else(|| Failure::usage(format!("missing {what}")))
    }

    /// The next argument given without a flag, if any.
    pub(crate) fn maybe(&mut self) -> Option<String> {
        self.positional.pop_front()
    }

    /// Every argument left.
    pub(crate) fn rest(&mut self) -> Vec<String> {
        self.positional.drain(..).collect()
    }

    /// Fails if anything is left over: a typo is not ignored.
    pub(crate) fn done(&self) -> Result<(), Failure> {
        match self.positional.front() {
            None => Ok(()),
            Some(extra) => Err(Failure::usage(format!("'{extra}' was not expected"))),
        }
    }

    /// Takes over the flags of `earlier`, read before the command's name.
    pub(crate) fn inherit(&mut self, earlier: Self) {
        for (name, value) in earlier.values {
            self.values.entry(name).or_insert(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAGS: &[Flag] = &[
        Flag::switch("recursive", "all of it").short('r'),
        Flag::value("sort", "KEY", "the order"),
    ];

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn flags_and_arguments_are_told_apart_in_any_order() {
        let mut args = Args::parse(
            &words(&["a", "-r", "--sort=size", "b", "--json", "--data-dir", "/d"]),
            FLAGS,
        )
        .unwrap();
        assert!(args.has("recursive") && args.has("json"));
        assert_eq!(args.value("sort"), Some("size"));
        assert_eq!(args.value("data-dir"), Some("/d"));
        assert_eq!(args.next("first").unwrap(), "a");
        assert_eq!(args.maybe().as_deref(), Some("b"));
        args.done().unwrap();
    }

    #[test]
    fn two_dashes_end_the_flags_and_one_dash_is_an_argument() {
        let mut args = Args::parse(&words(&["-", "--", "--json", "-r"]), FLAGS).unwrap();
        assert!(!args.has("json"));
        assert_eq!(args.rest(), ["-", "--json", "-r"]);
    }

    #[test]
    fn what_is_wrong_is_said() {
        for (line, says) in [
            (vec!["--nope"], "not a flag"),
            (vec!["--sort"], "needs a value"),
            (vec!["--json=yes"], "takes no value"),
            (vec!["-x"], "not a flag"),
            (vec!["--r"], "not a flag"),
            (vec!["-recursive"], "not a flag"),
        ] {
            let failure = Args::parse(&words(&line), FLAGS).unwrap_err();
            assert_eq!(failure.exit(), 2);
            assert!(
                failure.text().contains(says),
                "{line:?}: {}",
                failure.text()
            );
        }
        let args = Args::parse(&words(&["--sort", "x", "extra"]), FLAGS).unwrap();
        assert!(args.done().is_err());
        assert!(args.number::<u32>("sort").is_err());
        assert!(args.required("data-dir").is_err());
    }
}

//! `ferry pause`: holds every sync, or one, until a time or until `ferry
//! resume` (SPEC §28.6).

use std::sync::Arc;

use ferry_daemon::now_ms;
use serde::Serialize;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action, out};

pub(crate) const COMMAND: Command = Command {
    name: "pause",
    summary: "hold all syncs, or one, for a while or until 'ferry resume'",
    about: "What is paused starts no run by itself. A run under way ends first, and 'ferry sync\n\
            run' still works. A pause outlasts a restart. What was missed meanwhile is one run.\n\n  \
            ferry pause\n  ferry pause for 2h\n  ferry pause Photos for 1d",
    actions: &[action!(
        "",
        "[<sync>] [for <time>]",
        "hold it: 30m, 2h, 1h30m, 3d",
        &[],
        run
    )],
};

/// What `pause` and `resume` print.
#[derive(Serialize)]
struct Held {
    /// The sync. `None`: all of them.
    sync: Option<String>,
    until_ms: Option<i64>,
}

const UNITS: &[(&[&str], i64)] = &[
    (&["m", "min", "minute", "minutes"], 60_000),
    (&["h", "hour", "hours"], 3_600_000),
    (&["d", "day", "days"], 86_400_000),
    (&["w", "week", "weeks"], 604_800_000),
];

/// Reads `2h`, `1h30m`, `90 minutes`.
fn time(text: &str) -> Option<i64> {
    let mut rest = text.trim();
    let mut all = 0_i64;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let count: i64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let (_, unit) = UNITS
            .iter()
            .find(|(names, _)| names.contains(&&rest[..end]))?;
        all = all.checked_add(count.checked_mul(*unit)?)?;
        rest = rest[end..].trim_start();
    }
    (all > 0).then_some(all)
}

/// Divides the words into the sync's name and the time.
fn read(mut words: Vec<String>) -> Result<(Option<String>, Option<i64>), Failure> {
    let mut lasts = None;
    if let Some(at) = words.iter().rposition(|word| word == "for")
        // A sync may be called "for".
        && (at + 1 < words.len() || at == 1)
    {
        let text = words.split_off(at)[1..].join(" ");
        lasts = Some(time(&text).ok_or_else(|| {
            Failure::usage(format!(
                "\"{text}\" is not a time: write 30m, 2h, 1h30m or 3d"
            ))
        })?);
    }
    if words.len() > 1 {
        return Err(Failure::usage(
            "one sync at a time, its name in quotes if it has spaces: ferry pause \"My photos\" \
             for 2h",
        ));
    }
    Ok((words.pop(), lasts))
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let (name, lasts) = read(args.rest())?;
    let sync = match &name {
        Some(name) => Some(app.sync(name).await?.sync),
        None => None,
    };
    let core = app.core().await?;
    let until_ms = lasts.map(|lasts| now_ms().saturating_add(lasts));
    core.pause(sync.as_ref().map(|sync| sync.id), until_ms)?;
    let held = Held {
        sync: sync.map(|sync| sync.settings.name),
        until_ms,
    };
    app.out.result(&held, |held| {
        let (what, resume) = match &held.sync {
            Some(name) => (format!("\"{name}\" is"), format!("ferry resume \"{name}\"")),
            None => ("All syncs are".to_owned(), "ferry resume".to_owned()),
        };
        match lasts {
            Some(lasts) => format!(
                "{what} paused for {}, or until '{resume}'.",
                out::lasting(lasts)
            ),
            None => format!("{what} paused until '{resume}'."),
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read_as_people_write_it() {
        for (text, minutes) in [
            ("2h", 120),
            ("1h30m", 90),
            ("1h 30m", 90),
            ("90 minutes", 90),
            ("3d", 3 * 24 * 60),
            ("1 week", 7 * 24 * 60),
        ] {
            assert_eq!(time(text), Some(minutes * 60_000), "{text}");
        }
        for text in [
            "",
            "2",
            "h",
            "0m",
            "2 fortnights",
            "-1h",
            "99999999999999999999h",
        ] {
            assert_eq!(time(text), None, "{text}");
        }
    }

    #[test]
    fn a_name_and_a_time_are_told_apart() {
        let read = |words: &[&str]| read(words.iter().map(|word| (*word).to_owned()).collect());
        let hour = Some(3_600_000);
        assert_eq!(read(&[]).unwrap(), (None, None));
        assert_eq!(read(&["for", "1h"]).unwrap(), (None, hour));
        assert_eq!(read(&["Photos"]).unwrap(), (Some("Photos".into()), None));
        assert_eq!(read(&["for"]).unwrap(), (Some("for".into()), None));
        let both = (Some("Photos".into()), hour);
        assert_eq!(read(&["Photos", "for", "1", "hour"]).unwrap(), both);
        assert!(read(&["Photos", "for"]).is_err());
        assert!(read(&["My", "photos"]).is_err());
    }
}

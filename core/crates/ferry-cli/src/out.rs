//! Everything the tool writes to the terminal goes through here.
//!
//! One module, so that `--json` is honoured by every command the same way.
//! Where the bytes go is the caller's to say ([`crate::caller`]): this
//! process's terminal, or one at the other end of the daemon's socket.

use std::sync::Arc;

use serde::Serialize;

use crate::caller::Caller;
use crate::fail::Failure;

/// Where results go, and in which form.
#[derive(Clone)]
pub(crate) struct Out {
    json: bool,
    caller: Arc<dyn Caller>,
}

impl Out {
    pub(crate) fn new(json: bool, caller: Arc<dyn Caller>) -> Self {
        Self { json, caller }
    }

    /// Whether `--json` was given.
    pub(crate) const fn is_json(&self) -> bool {
        self.json
    }

    fn err(&self, text: &str) {
        self.caller.err(text.as_bytes());
    }

    /// A command's result: `value` as JSON with `--json`, and otherwise
    /// what `human` makes of it.
    pub(crate) fn result<T: Serialize>(&self, value: &T, human: impl FnOnce(&T) -> String) {
        if self.json {
            match serde_json::to_string_pretty(value) {
                Ok(text) => self.caller.out(format!("{text}\n").as_bytes()),
                Err(error) => self.err(&format!(
                    "ferry: the result could not be written: {error}\n"
                )),
            }
        } else {
            let mut text = human(value);
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            self.caller.out(text.as_bytes());
        }
    }

    /// Text for a person, whatever the mode: help, completions.
    pub(crate) fn text(&self, text: &str) {
        self.caller.out(text.as_bytes());
    }

    /// File content, exactly as it is.
    pub(crate) fn bytes(&self, bytes: &[u8]) {
        self.caller.out(bytes);
    }

    /// Something worth saying beside the result, on standard error. Not
    /// said with `--json`, where standard error carries only a failure.
    pub(crate) fn note(&self, text: &str) {
        if !self.json {
            self.err(&format!("{text}\n"));
        }
    }

    /// A line that replaces itself, for progress. Only on a terminal.
    pub(crate) fn progress(&self, text: &str) {
        if !self.json && self.caller.shows_progress() {
            self.caller.progress(format!("\r\x1b[2K{text}").as_bytes());
        }
    }

    /// Clears what [`Out::progress`] left.
    pub(crate) fn progress_done(&self) {
        if !self.json && self.caller.shows_progress() {
            self.err("\r\x1b[2K");
        }
    }

    /// A failure, on standard error: a sentence, or with `--json` one
    /// object `{"error": {…}}` with the same fields the API's error has.
    pub(crate) fn failure(&self, failure: &Failure) {
        if matches!(failure, Failure::Quiet(_)) {
            return;
        }
        if self.json {
            let error = match failure {
                Failure::Usage(text) => serde_json::json!({
                    "kind": "usage", "code": "cli.usage", "retryable": false,
                    "waiting": false, "path": null, "message": text,
                }),
                Failure::Busy(code, text) => serde_json::json!({
                    "kind": "busy", "code": code, "retryable": true,
                    "waiting": true, "path": null, "message": text,
                }),
                Failure::Core(error) => serde_json::to_value(error).unwrap_or_default(),
                Failure::DaemonCame => serde_json::json!({
                    "kind": "busy", "code": failure.code(), "retryable": true,
                    "waiting": true, "path": null, "message": failure.text(),
                }),
                Failure::Quiet(_) => serde_json::Value::Null,
            };
            let object = serde_json::json!({ "error": error, "exit": failure.exit() });
            self.err(&format!("{object}\n"));
        } else {
            self.err(&format!("ferry: {}\n", failure.text()));
            if let Some(hint) = failure.hint() {
                self.err(&format!("{hint}\n"));
            }
        }
    }
}

/// Rows as aligned columns, with a heading. Columns whose heading ends in
/// `>` are right-aligned (the `>` is not shown).
pub(crate) fn table(headings: &[&str], rows: &[Vec<String>]) -> String {
    let right: Vec<bool> = headings.iter().map(|h| h.ends_with('>')).collect();
    let headings: Vec<&str> = headings.iter().map(|h| h.trim_end_matches('>')).collect();
    let mut widths: Vec<usize> = headings.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    let mut line = |cells: Vec<&str>| {
        let last = cells.len().saturating_sub(1);
        let mut text = String::new();
        for (index, cell) in cells.iter().enumerate() {
            let pad = widths[index].saturating_sub(cell.chars().count());
            if right[index] {
                text.push_str(&" ".repeat(pad));
                text.push_str(cell);
            } else {
                text.push_str(cell);
                if index != last {
                    text.push_str(&" ".repeat(pad));
                }
            }
            if index != last {
                text.push_str("  ");
            }
        }
        out.push_str(text.trim_end());
        out.push('\n');
    };
    line(headings.clone());
    for row in rows {
        line(row.iter().map(String::as_str).collect());
    }
    out
}

/// A size the way people read one: `1.4 MB`. Powers of 1,000, as Finder
/// and Files show.
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["kB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// How long something takes or took, as people say it: `1 hour 30 minutes`,
/// `12 days`.
pub(crate) fn lasting(ms: i64) -> String {
    const UNITS: [(i64, &str); 3] = [(1440, "day"), (60, "hour"), (1, "minute")];
    let count = |count: i64, unit: &str| {
        let s = if count == 1 { "" } else { "s" };
        format!("{count} {unit}{s}")
    };
    // A pause of two hours has lost some milliseconds when it is shown.
    let minutes = (ms + 30_000) / 60_000;
    let Some(at) = UNITS.iter().position(|(length, _)| minutes >= *length) else {
        return "less than a minute".to_owned();
    };
    let (length, unit) = UNITS[at];
    let (whole, rest) = (minutes / length, minutes % length);
    let text = count(whole, unit);
    match UNITS.get(at + 1) {
        // Nobody asks after the hours of twelve days.
        Some((smaller, unit)) if whole < 3 && rest >= *smaller => {
            format!("{text} {}", count(rest / smaller, unit))
        }
        _ => text,
    }
}

/// Unix milliseconds as `2026-12-22 14:03:07` in UTC. Hand-written so the
/// tool needs no calendar crate (days-from-civil, Howard Hinnant's public
/// domain algorithm, run backwards).
pub(crate) fn time(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_the_way_files_shows_them() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1000), "1.0 kB");
        assert_eq!(size(1_440_000), "1.4 MB");
        assert_eq!(size(999_960), "1.0 MB");
        assert_eq!(size(5_000_000_000), "5.0 GB");
    }

    #[test]
    fn times_are_civil_dates_in_utc() {
        assert_eq!(time(0), "1970-01-01 00:00:00");
        assert_eq!(time(1_700_000_000_000), "2023-11-14 22:13:20");
        assert_eq!(time(951_782_400_000), "2000-02-29 00:00:00");
        assert_eq!(time(-1000), "1969-12-31 23:59:59");
        assert_eq!(time(1_798_761_599_000), "2026-12-31 23:59:59");
    }

    #[test]
    fn a_table_aligns_its_columns() {
        let text = table(
            &["ID>", "NAME", "SIZE>"],
            &[
                vec!["1".into(), "Papers".into(), "12".into()],
                vec!["12".into(), "A".into(), "1024".into()],
            ],
        );
        assert_eq!(
            text,
            "ID  NAME    SIZE\n 1  Papers    12\n12  A       1024\n"
        );
    }
}

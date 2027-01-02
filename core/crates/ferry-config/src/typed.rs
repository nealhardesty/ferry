//! A line for the setup file as it is typed in a command: `mode=mirror`,
//! `folders=~/Photos,NAS:photos`. Text needs no quotes, and a list no
//! brackets, though both may be written as in the file.

use toml_edit::Value as Toml;

use crate::setup::Value;

/// The lines that hold several.
const LISTS: [&str; 6] = [
    "folders",
    "when",
    "skip",
    "only_on_networks",
    "computers",
    "not_on",
];

/// The lines that hold a number.
const NUMBERS: [&str; 4] = ["port", "guard_percent", "trash_days", "max_file_size"];

/// The lines that are on or off.
const SWITCHES: [&str; 11] = [
    "enabled",
    "trash",
    "review_first_run",
    "include_git",
    "only_on_power",
    "only_on_wifi",
    "only_with_tailscale",
    "not_on_low_power",
    "bucket_in_address",
    "unattended",
    "mosh",
];

/// Reads `key=value`. Nothing after the `=` takes the line out. What does
/// not fit its key stays text, and the file's reader says what is wrong.
///
/// # Errors
///
/// Says how it is written, when there is no `=` or no key.
pub fn line_typed(text: &str) -> Result<(String, Option<Value>), String> {
    let (key, value) = text
        .split_once('=')
        .map(|(key, value)| (key.trim(), value.trim()))
        .filter(|(key, _)| !key.is_empty())
        .ok_or_else(|| format!("\"{text}\": a line is written key=value, as mode=mirror"))?;
    if value.is_empty() {
        return Ok((key.to_owned(), None));
    }
    let quoted = value.starts_with(['"', '\'', '[']);
    let value = match value.parse::<Toml>() {
        Ok(Toml::String(text)) if quoted => one(key, text.value()),
        Ok(Toml::Array(array)) if array.iter().all(Toml::is_str) => Value::List(
            array
                .iter()
                .filter_map(Toml::as_str)
                .map(str::to_owned)
                .collect(),
        ),
        Ok(Toml::Integer(number)) if NUMBERS.contains(&key) => Value::Number(*number.value()),
        Ok(Toml::Boolean(on)) if SWITCHES.contains(&key) => Value::Switch(*on.value()),
        _ if LISTS.contains(&key) => Value::List(pieces(value)),
        _ => Value::Text(value.to_owned()),
    };
    Ok((key.to_owned(), Some(value)))
}

fn one(key: &str, text: &str) -> Value {
    if LISTS.contains(&key) {
        Value::List(vec![text.to_owned()])
    } else {
        Value::Text(text.to_owned())
    }
}

/// What stands between the commas. Those of `cron 0 3 * * 1,5` belong to
/// it.
fn pieces(text: &str) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    for piece in text.split(',').map(str::trim) {
        let goes_on = piece.starts_with(|letter: char| letter.is_ascii_digit() || letter == '*')
            && !piece.contains(':');
        match pieces.last_mut() {
            Some(last) if last.starts_with("cron ") && goes_on => {
                last.push(',');
                last.push_str(piece);
            }
            _ if piece.is_empty() => {}
            _ => pieces.push(piece.to_owned()),
        }
    }
    pieces
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn typed(text: &str) -> Option<Value> {
        line_typed(text).unwrap().1
    }

    fn list(list: &[&str]) -> Option<Value> {
        Some(Value::List(
            list.iter().map(|text| (*text).to_owned()).collect(),
        ))
    }

    #[test]
    fn a_line_is_typed_without_the_signs_of_the_file() {
        let text = |text: &str| Some(Value::Text(text.to_owned()));
        assert_eq!(typed("mode=mirror"), text("mirror"));
        assert_eq!(typed("address=192.168.1.20"), text("192.168.1.20"));
        assert_eq!(typed("port = 2222"), Some(Value::Number(2222)));
        assert_eq!(typed("trash=false"), Some(Value::Switch(false)));
        assert_eq!(typed("skip="), None);
        // A name that looks like a number is a name.
        assert_eq!(typed("user=1234"), text("1234"));
        assert_eq!(typed("share=true"), text("true"));
        assert_eq!(typed(r#"user="a b""#), text("a b"));
        assert_eq!(
            typed("folders=~/Photos, NAS:photos"),
            list(&["~/Photos", "NAS:photos"])
        );
        assert_eq!(
            typed(r#"folders=["~/a, b","NAS:"]"#),
            list(&["~/a, b", "NAS:"])
        );
        assert!(line_typed("mirror").is_err());
        assert!(line_typed("=x").is_err());
    }

    #[test]
    fn the_commas_of_cron_are_its_own() {
        assert_eq!(
            typed("when=change, cron 0 3 * * 1,5, 02:00"),
            list(&["change", "cron 0 3 * * 1,5", "02:00"])
        );
        assert_eq!(typed("when=02:00,14:00"), list(&["02:00", "14:00"]));
    }
}

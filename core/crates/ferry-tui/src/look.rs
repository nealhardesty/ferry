//! Colours and characters. Every status has a character and a word beside
//! its colour (SPEC §28.9), so that none of them is needed to read it.

use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;

/// What the terminal can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// Colours, unless the person wants none.
    pub colour: bool,
    /// Characters beyond ASCII.
    pub unicode: bool,
}

/// How something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    /// Needs a person.
    Needs,
    /// Waits, and will go on by itself.
    Waits,
    /// Under way.
    Busy,
    /// Nothing to say about it.
    Fine,
    /// Switched off or paused.
    Off,
    /// Went wrong.
    Bad,
}

const ASCII: border::Set<'static> = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

impl Look {
    /// From the variables that say so: `NO_COLOR`, `TERM` and the locale.
    #[must_use]
    pub fn of(variable: impl Fn(&str) -> Option<String>) -> Self {
        let set = |name: &str| variable(name).filter(|value| !value.is_empty());
        let locale = set("LC_ALL")
            .or_else(|| set("LC_CTYPE"))
            .or_else(|| set("LANG"))
            .unwrap_or_default()
            .to_lowercase();
        let term = set("TERM").unwrap_or_default();
        Self {
            colour: set("NO_COLOR").is_none() && term != "dumb" && !term.starts_with("vt"),
            unicode: locale.contains("utf-8") || locale.contains("utf8"),
        }
    }

    fn pick(self, unicode: &'static str, ascii: &'static str) -> &'static str {
        if self.unicode { unicode } else { ascii }
    }

    /// The character of a status.
    #[must_use]
    pub fn sign(self, mood: Mood) -> &'static str {
        match mood {
            Mood::Needs => "!",
            Mood::Waits => "~",
            Mood::Busy => self.pick("●", "*"),
            Mood::Fine => self.pick("✓", "+"),
            Mood::Off => self.pick("–", "-"),
            Mood::Bad => self.pick("✗", "x"),
        }
    }

    /// Where a text was cut.
    #[must_use]
    pub fn more(self) -> &'static str {
        self.pick("…", "~")
    }

    /// Between two things on one line.
    #[must_use]
    pub fn dot(self) -> &'static str {
        self.pick("·", "|")
    }

    /// Between the folders of a sync, by its mode.
    #[must_use]
    pub fn arrow(self, mode: &str) -> &'static str {
        match mode {
            "mirror" => self.pick("⇒", "=>"),
            "add-only" => self.pick("→", "->"),
            _ => self.pick("⇄", "<->"),
        }
    }

    /// A horizontal line of one column.
    #[must_use]
    pub fn across(self) -> &'static str {
        self.pick("─", "-")
    }

    /// A vertical line of one row.
    #[must_use]
    pub fn down(self) -> &'static str {
        self.pick("│", "|")
    }

    /// Eight heights, for a small chart, lowest first.
    #[must_use]
    pub fn heights(self) -> [&'static str; 8] {
        if self.unicode {
            ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"]
        } else {
            ["_", "_", "-", "-", "=", "=", "#", "#"]
        }
    }

    /// The border of a page that lies over another.
    #[must_use]
    pub fn border(self) -> border::Set<'static> {
        if self.unicode { border::ROUNDED } else { ASCII }
    }

    fn colour(self, colour: Color) -> Style {
        // The sixteen colours that every theme has chosen for itself, so
        // that light and dark both work.
        if self.colour {
            Style::new().fg(colour)
        } else {
            Style::new()
        }
    }

    /// The colour of a status.
    #[must_use]
    pub fn mood(self, mood: Mood) -> Style {
        match mood {
            Mood::Needs => self.colour(Color::Yellow).add_modifier(Modifier::BOLD),
            Mood::Waits => self.colour(Color::Yellow),
            Mood::Busy => self.colour(Color::Cyan),
            Mood::Fine => self.colour(Color::Green),
            Mood::Off => self.quiet(),
            Mood::Bad => self.colour(Color::Red).add_modifier(Modifier::BOLD),
        }
    }

    /// What is less important.
    #[must_use]
    pub fn quiet(self) -> Style {
        Style::new().add_modifier(Modifier::DIM)
    }

    /// A heading.
    #[must_use]
    pub fn title(self) -> Style {
        Style::new().add_modifier(Modifier::BOLD)
    }

    /// A key that can be pressed.
    #[must_use]
    pub fn key(self) -> Style {
        self.colour(Color::Cyan).add_modifier(Modifier::BOLD)
    }

    /// The row that the keys act on; `here` when this part has the keys.
    #[must_use]
    pub fn chosen(self, here: bool) -> Style {
        if here {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_says_what_it_can_show() {
        let look = |pairs: &[(&str, &str)]| {
            Look::of(|name| {
                pairs
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, value)| (*value).to_owned())
            })
        };
        let usual = look(&[("TERM", "xterm-256color"), ("LANG", "en_US.UTF-8")]);
        assert!(usual.colour && usual.unicode);
        let plain = look(&[("TERM", "xterm"), ("NO_COLOR", "1"), ("LC_ALL", "C")]);
        assert!(!plain.colour && !plain.unicode);
        // An empty NO_COLOR does not count, by its own rule.
        assert!(look(&[("TERM", "xterm"), ("NO_COLOR", "")]).colour);
    }
}

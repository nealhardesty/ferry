//! Draws the screen (SPEC §28.9). It changes nothing but the places for the
//! mouse and how far a text is scrolled.

use ferry_wire::state::SyncState;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::widgets::{Block, Clear, Widget};
use serde_json::Value;

use crate::app::{
    App, Entry, Hit, List, Page, Picker, Tab, What, day, did, mood, mood_of_run, result_words, took,
};
use crate::form::{Form, Row, Takes};
use crate::link::Link;
use crate::look::{Look, Mood};
use crate::words::{clean, count, cut, cut_start, lasting, moment, short_moment, size, width};

/// The width from which the list and the chosen one are side by side.
const TWO_PANES: u16 = 66;

/// Draws everything.
pub fn draw(app: &mut App, frame: &mut Frame<'_>) {
    let area = frame.area();
    let mut paint = Paint {
        look: app.look,
        hits: Vec::new(),
        cursor: None,
        buffer: frame.buffer_mut(),
    };
    if area.width < 30 || area.height < 8 {
        paint.text(
            area.x,
            area.y,
            area.width,
            "Ferry needs more room.",
            Style::new(),
        );
    } else if matches!(app.link, Link::Up(_)) {
        whole(app, &mut paint, area);
    } else {
        without_daemon(app, &mut paint, area);
    }
    let Paint { hits, cursor, .. } = paint;
    app.hits = hits;
    if let Some(cursor) = cursor {
        frame.set_cursor_position(cursor);
    }
}

struct Paint<'a> {
    look: Look,
    hits: Vec<(Rect, Hit)>,
    cursor: Option<Position>,
    buffer: &'a mut Buffer,
}

impl Paint<'_> {
    /// Writes a text, cut to so many columns. How many it took.
    fn text(&mut self, x: u16, y: u16, columns: u16, text: &str, style: Style) -> u16 {
        let text = cut(text, usize::from(columns), self.look.more());
        if self.buffer.area.contains(Position::new(x, y)) {
            self.buffer
                .set_stringn(x, y, &text, usize::from(columns), style);
        }
        columns_of(&text)
    }

    /// Writes a text that ends at the right.
    fn right(&mut self, area: Rect, y: u16, text: &str, style: Style) -> u16 {
        let wide = columns_of(text).min(area.width);
        self.text(area.right() - wide, y, wide, text, style)
    }

    /// Writes a text over several rows. How many it took.
    fn wrapped(&mut self, area: Rect, text: &str, style: Style) -> u16 {
        let lines = wrap(text, usize::from(area.width));
        let mut row = 0;
        for line in lines.iter().take(usize::from(area.height)) {
            self.text(area.x, area.y + row, area.width, line, style);
            row += 1;
        }
        row
    }

    fn across(&mut self, area: Rect, y: u16) {
        let quiet = self.look.quiet();
        for x in area.left()..area.right() {
            self.text(x, y, 1, self.look.across(), quiet);
        }
    }

    /// The row that the keys act on.
    fn chosen(&mut self, x: u16, y: u16, columns: u16, here: bool) {
        let style = self.look.chosen(here);
        self.buffer.set_style(Rect::new(x, y, columns, 1), style);
    }

    fn hit(&mut self, x: u16, y: u16, columns: u16, hit: Hit) {
        self.hits.push((Rect::new(x, y, columns, 1), hit));
    }

    /// Keys with what they do, over as many rows as it takes, the last one
    /// at the bottom of the area. How many rows.
    fn keys(&mut self, area: Rect, all: &[(&str, String)]) -> u16 {
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut used = 0;
        for (at, (key, label)) in all.iter().enumerate() {
            let wide = columns_of(key) + 1 + columns_of(label) + 3;
            if used > 0 && used + wide > area.width + 3 {
                rows.push(Vec::new());
                used = 0;
            }
            used += wide;
            if let Some(row) = rows.last_mut() {
                row.push(at);
            }
        }
        let number = u16::try_from(rows.len()).unwrap_or(1).min(area.height);
        for (row, keys) in (0..number).zip(&rows) {
            let y = area.bottom() - number + row;
            let mut x = area.x;
            for (key, label) in keys.iter().filter_map(|at| all.get(*at)) {
                let style = self.look.key();
                x += self.text(x, y, area.right().saturating_sub(x), key, style) + 1;
                x += self.text(x, y, area.right().saturating_sub(x), label, Style::new()) + 3;
            }
        }
        number
    }

    /// A page over the others, in the middle. What is inside of it.
    fn over(&mut self, area: Rect, columns: u16, rows: u16, title: &str) -> Rect {
        let (columns, rows) = (columns.min(area.width), rows.min(area.height));
        let place = Rect::new(
            area.x + (area.width - columns) / 2,
            area.y + (area.height - rows) / 3,
            columns,
            rows,
        );
        Clear.render(place, self.buffer);
        let block = Block::bordered()
            .border_set(self.look.border())
            .title(format!(" {title} "))
            .title_style(self.look.title());
        let inner = block.inner(place);
        block.render(place, self.buffer);
        Rect {
            x: inner.x + 1,
            width: inner.width.saturating_sub(2),
            ..inner
        }
    }
}

fn columns_of(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// A text in lines of at most so many columns, broken between words where
/// that goes.
fn wrap(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let mut word = word.to_owned();
            if !line.is_empty() && width(&line) + 1 + width(&word) > columns {
                lines.push(std::mem::take(&mut line));
            } else if !line.is_empty() {
                line.push(' ');
            }
            while width(&word) > columns && columns > 1 {
                let first = cut(&word, columns, "");
                word = word[first.len()..].to_owned();
                lines.push(first);
            }
            line.push_str(&word);
        }
        lines.push(line);
    }
    lines
}

/// The part of a list that is shown, so that the chosen row is in it.
fn window(at: usize, number: usize, rows: u16) -> std::ops::Range<usize> {
    let rows = usize::from(rows);
    let from = (at + 1).saturating_sub(rows);
    from..number.min(from + rows)
}

fn row(at: usize) -> u16 {
    u16::try_from(at).unwrap_or(u16::MAX)
}

// --------------------------------------------------------------- the frame

fn whole(app: &mut App, paint: &mut Paint<'_>, area: Rect) {
    tabs(app, paint, area);
    status(
        app,
        paint,
        Rect {
            y: area.y + 1,
            ..area
        },
    );
    paint.across(area, area.y + 2);
    let body = Rect {
        y: area.y + 3,
        height: area.height - 5,
        ..area
    };
    let foot = area.bottom() - 1;
    paint.across(area, foot - 1);
    let full = app
        .pages
        .iter()
        .rposition(|page| matches!(page, Page::List(_) | Page::Form(_) | Page::Output { .. }));
    if full.is_none() {
        tab(app, paint, body);
    }
    // The uppermost page that fills the body, and the small ones over it.
    let from = full.unwrap_or(0);
    let last = app.pages.len().saturating_sub(1);
    let mut pages = std::mem::take(&mut app.pages);
    for (at, page) in pages.iter_mut().enumerate().skip(from) {
        // Only what has the keys can be clicked.
        paint.hits.clear();
        draw_page(app, paint, body, page, at == last);
    }
    app.pages = pages;
    foot_line(
        app,
        paint,
        Rect {
            y: foot,
            height: 1,
            ..area
        },
    );
}

fn tabs(app: &App, paint: &mut Paint<'_>, area: Rect) {
    let mut x = area.x + 1;
    x += paint.text(x, area.y, 5, "Ferry", app.look.title());
    let whole: u16 = Tab::ALL.iter().map(|tab| columns_of(tab.name()) + 4).sum();
    let short = area.width < whole + 6;
    for (number, tab) in (1..).zip(Tab::ALL) {
        x += 2;
        let number: i32 = number;
        let here = tab == app.tab;
        let label = if short && !here {
            number.to_string()
        } else {
            format!("{number} {}", tab.name())
        };
        let room = area.right().saturating_sub(x);
        let style = if here {
            app.look.chosen(true)
        } else {
            Style::new()
        };
        let wide = paint.text(x, area.y, room, &label, style);
        if app.pages.is_empty() {
            paint.hit(x, area.y, wide, Hit::Tab(tab));
        }
        x += wide;
    }
}

/// The line under the tabs: what needs somebody, or what has happened, or
/// that all is well.
fn status(app: &App, paint: &mut Paint<'_>, area: Rect) {
    let line = Rect {
        x: area.x + 1,
        width: area.width - 2,
        ..area
    };
    let needs = app.needs();
    if needs.is_empty() {
        let text = match &app.since {
            Some(since) => format!("{since}. Nothing needs you."),
            None if !app.knows_state => app.look.more().to_owned(),
            None if app.all_paused() => "All syncs are paused. P lets them go on.".to_owned(),
            None if app.state.syncs.is_empty() => String::new(),
            None => "Nothing needs you.".to_owned(),
        };
        paint.text(line.x, line.y, line.width, &text, app.look.quiet());
        return;
    }
    let names: Vec<&str> = needs.iter().map(|(name, _)| name.as_str()).collect();
    let separator = format!(" {} ", app.look.dot());
    let number = needs.len();
    let mut text = format!(
        "{number} {} you: {}",
        if number == 1 { "needs" } else { "need" },
        names.join(&separator)
    );
    if let Some(since) = &app.since {
        text = format!("{text}. {since}");
    }
    let next = "n next one";
    let room = line.width.saturating_sub(columns_of(next) + 2);
    paint.text(line.x, line.y, room, &text, app.look.mood(Mood::Needs));
    paint.right(line, line.y, next, Style::new());
    let at = line.right() - columns_of(next);
    paint.text(at, line.y, 1, "n", app.look.key());
    paint.hit(line.x, line.y, line.width, Hit::Next);
}

fn foot_line(app: &App, paint: &mut Paint<'_>, area: Rect) {
    let line = Rect {
        x: area.x + 1,
        width: area.width - 2,
        ..area
    };
    let mut room = line.width;
    if app.pages.is_empty() {
        let right = ": commands   ? keys";
        let at = line.right().saturating_sub(columns_of(right));
        paint.right(line, line.y, right, Style::new());
        paint.text(at, line.y, 1, ":", app.look.key());
        paint.text(at + 13, line.y, 1, "?", app.look.key());
        paint.hit(at, line.y, 10, Hit::Commands);
        paint.hit(at + 13, line.y, 6, Hit::Keys);
        room = room.saturating_sub(columns_of(right) + 2);
    }
    if app.finding || !app.find.is_empty() {
        let used = paint.text(
            line.x,
            line.y,
            room,
            &format!("/{}", app.find),
            app.look.title(),
        );
        if app.finding {
            paint.cursor = Some(Position::new(line.x + used, line.y));
        }
        return;
    }
    if let Some(said) = &app.said {
        let style = if said.wrong {
            app.look.mood(Mood::Bad)
        } else {
            Style::new()
        };
        paint.text(line.x, line.y, room, &said.text, style);
        return;
    }
    let busy = app
        .state
        .syncs
        .values()
        .find(|sync| sync.progress.is_some())
        .map(|sync| format!("{}: {}", clean(&sync.name), under_way(app, sync)))
        .or_else(|| app.under_way().map(str::to_owned));
    if let Some(busy) = busy {
        paint.text(line.x, line.y, room, &busy, app.look.mood(Mood::Busy));
    }
}

/// How far a run is, in words.
fn under_way(app: &App, sync: &SyncState) -> String {
    let Some(progress) = &sync.progress else {
        return String::new();
    };
    if progress.comparing {
        return "comparing the folders".to_owned();
    }
    let path = progress.path.as_deref().unwrap_or_default();
    let name = clean(path.rsplit('/').next().unwrap_or(path));
    let mut text = if name.is_empty() {
        "copying".to_owned()
    } else {
        format!("copying {name}")
    };
    if progress.bytes_total > 0 {
        text.push_str(&format!(
            "  {} of {}",
            size(progress.bytes_done),
            size(progress.bytes_total)
        ));
    } else if progress.items_total > 0 {
        text.push_str(&format!(
            "  {} of {}",
            progress.items_done, progress.items_total
        ));
    }
    if let Some(speed) = app.speed(progress) {
        text.push_str(&format!("  {}/s", size(speed)));
    }
    text
}

// ------------------------------------------------------------- without it

fn without_daemon(app: &App, paint: &mut Paint<'_>, area: Rect) {
    let inner = Rect {
        x: area.x + 3,
        y: area.y + 1,
        width: area.width.saturating_sub(6).min(70),
        height: area.height - 2,
    };
    paint.text(inner.x, inner.y, inner.width, "Ferry", app.look.title());
    let (text, key) = match &app.link {
        _ if app.starting => ("Starting.".to_owned(), None),
        Link::Looking | Link::Up(_) => (String::new(), None),
        Link::Down => (
            "The daemon is not running. It is the part of Ferry that syncs, \
             also while this screen is closed."
                .to_owned(),
            Some("start it"),
        ),
        Link::Other(version) => (
            format!(
                "The daemon that runs is version {version}, and this is another one. \
                 What it is doing now is stopped and goes on afterwards; nothing is lost."
            ),
            Some("start this version in its place"),
        ),
        Link::Refused(why) => (clean(why), Some("start it again")),
    };
    let body = Rect {
        y: inner.y + 2,
        height: inner.height.saturating_sub(4),
        ..inner
    };
    let mut used = paint.wrapped(body, &text, Style::new());
    if let Some(why) = &app.not_started {
        let rest = Rect {
            y: body.y + used + 1,
            height: body.height.saturating_sub(used + 1),
            ..body
        };
        used += 1 + paint.wrapped(rest, &clean(why), app.look.mood(Mood::Bad));
    }
    let _ = used;
    let mut keys = Vec::new();
    if let Some(label) = key {
        keys.push(("Enter", label.to_owned()));
    }
    keys.push(("q", "leave".to_owned()));
    paint.keys(inner, &keys);
}

// ---------------------------------------------------------------- the tabs

fn tab(app: &App, paint: &mut Paint<'_>, area: Rect) {
    if app.tab == Tab::Syncs && app.is_new() {
        welcome(app, paint, area);
        return;
    }
    let settings = app.tab == Tab::Settings;
    let (list, detail) = if settings || area.width < TWO_PANES {
        // One above the other, where there is no room side by side.
        let rows = row(app.listed().len()).clamp(1, area.height / 2);
        (
            Rect {
                height: rows,
                ..area
            },
            Rect {
                x: area.x + 1,
                y: area.y + rows + 1,
                width: area.width - 2,
                height: area.height.saturating_sub(rows + 1),
            },
        )
    } else {
        let wide = (area.width * 7 / 20).min(44);
        for y in area.top()..area.bottom() {
            paint.text(area.x + wide, y, 1, app.look.down(), app.look.quiet());
        }
        (
            Rect {
                width: wide,
                ..area
            },
            Rect {
                x: area.x + wide + 2,
                width: area.width - wide - 3,
                ..area
            },
        )
    };
    entries(app, paint, list);
    let own: Vec<(&str, String)> = app
        .actions()
        .into_iter()
        .take_while(|entry| !entry.label.starts_with("new ") || !entry.key.is_empty())
        .filter(|entry| !entry.key.is_empty() && entry.key != "P" && entry.key != "W")
        .filter(|entry| !["1", "2", "3", "4", "5", "6", "?", "q"].contains(&entry.key))
        .map(|Entry { key, label, .. }| (key, label))
        .collect();
    let rows = paint.keys(detail, &own);
    let detail = Rect {
        height: detail.height.saturating_sub(rows + 1),
        ..detail
    };
    let mut facts = Facts {
        paint,
        area: detail,
        y: detail.y,
    };
    if let Some((name, why)) = app
        .chosen()
        .and_then(|name| app.waits(&name).map(|why| (name, why)))
    {
        facts.head(&name, "in the setup file");
        facts.gap();
        facts.sign(waiting(&why), "It is not set up yet:");
        facts.line(&why, Style::new());
        facts.gap();
        facts.line(
            "It is tried again every quarter of an hour. a tries it now.",
            app.look.quiet(),
        );
        return;
    }
    match app.tab {
        Tab::Syncs => about_sync(app, &mut facts),
        Tab::Connections => about_connection(app, &mut facts),
        Tab::Vaults => about_vault(app, &mut facts),
        Tab::Repositories => about_repository(app, &mut facts),
        Tab::Activity => about_run(app, &mut facts),
        Tab::Settings => {}
    }
}

fn welcome(app: &App, paint: &mut Paint<'_>, area: Rect) {
    let inner = Rect {
        x: area.x + 3,
        y: area.y + 1,
        width: area.width.saturating_sub(6).min(72),
        height: area.height.saturating_sub(1),
    };
    let secrets = match app.info.as_ref().map(|info| info.secrets.as_str()) {
        Some("keychain") => "Passwords are kept in the login keychain.",
        Some("keyring") => "Passwords are kept in the keyring of this desktop.",
        Some("systemd") => "Passwords are kept in a file that systemd encrypts for you.",
        Some("file") => "Passwords are kept in a file that only you can read; it is not encrypted.",
        _ => "Passwords are not kept: they are forgotten when the daemon stops.",
    };
    let file = app.value(&What::Path)["file"].as_str().map(clean);
    let text = format!(
        "Nothing is set up yet.\n\n\
         A sync keeps two or more folders the same: on this computer, on a NAS, on a \
         computer over SSH, in a bucket, on Google Drive, or encrypted in a vault. \
         A first run never deletes anything.\n\n\
         {secrets}\n\n\
         Everything you set up is in one text file, which is yours to change:\n{}",
        file.unwrap_or_default()
    );
    paint.wrapped(inner, &text, Style::new());
    let keys = [
        ("N", "make a sync".to_owned()),
        ("K", "connect something".to_owned()),
        ("E", "open the setup file".to_owned()),
        ("q", "leave".to_owned()),
    ];
    paint.keys(inner, &keys);
}

/// The list on the left: a status, a name, and a word on the right.
fn entries(app: &App, paint: &mut Paint<'_>, area: Rect) {
    if app.tab == Tab::Settings {
        setting_rows(app, paint, area);
        return;
    }
    let names = app.listed();
    if names.is_empty() {
        let what = match app.tab {
            Tab::Syncs => What::Setup,
            Tab::Connections => What::Connections,
            Tab::Vaults => What::Vaults,
            Tab::Repositories => What::Repositories,
            Tab::Activity | Tab::Settings => What::Runs,
        };
        let text = match app.wrong(&what) {
            Some(why) => why.to_owned(),
            None if !app.knows(&what) => app.look.more().to_owned(),
            None if !app.find.is_empty() => "Nothing has that in its name.".to_owned(),
            None => match app.tab {
                Tab::Syncs => "No syncs yet.",
                Tab::Connections => "No connections yet.",
                Tab::Vaults => "No vaults yet.",
                Tab::Repositories => "No repositories yet.",
                Tab::Activity | Tab::Settings => "Nothing has run yet.",
            }
            .to_owned(),
        };
        let inner = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(2),
            ..area
        };
        paint.wrapped(inner, &text, app.look.quiet());
        return;
    }
    let at = app.chosen_at();
    for (place, index) in window(at, names.len(), area.height).enumerate() {
        let name = &names[index];
        let y = area.y + row(place);
        let (mood, label, after) = entry(app, name);
        paint.text(area.x + 1, y, 1, app.look.sign(mood), app.look.mood(mood));
        let wide = columns_of(&after);
        let room = area.width.saturating_sub(5 + wide + u16::from(wide > 0));
        paint.text(area.x + 3, y, room, &clean(&label), Style::new());
        let inner = Rect {
            width: area.width - 1,
            ..area
        };
        paint.right(inner, y, &after, app.look.quiet());
        if index == at {
            paint.chosen(area.x, y, area.width, app.pages.is_empty());
        }
        paint.hit(area.x, y, area.width, Hit::Row(index));
    }
}

fn entry(app: &App, name: &str) -> (Mood, String, String) {
    let label = name.to_owned();
    if let Some(why) = app.waits(name) {
        return (waiting(&why), label, "waits".to_owned());
    }
    match app.tab {
        Tab::Syncs => {
            let Some(sync) = app.state.syncs.values().find(|sync| sync.name == name) else {
                return (Mood::Fine, label, String::new());
            };
            let mood = mood(sync);
            (mood, label, sync_word(app, sync, mood))
        }
        Tab::Connections => {
            let has = app.entry(&What::Connections, name);
            let (mood, _) = connection_state(has);
            (mood, label, app.setting("connection", name, "kind"))
        }
        Tab::Vaults => {
            let has = app.entry(&What::Vaults, name);
            if has["vault"]["keep_password"] == true {
                (Mood::Fine, label, "opens".to_owned())
            } else if has["unlocked"] == true {
                (Mood::Fine, label, "open".to_owned())
            } else {
                (Mood::Off, label, "locked".to_owned())
            }
        }
        Tab::Repositories => {
            let repo = app.entry(&What::Repositories, name);
            let mood = match (repo["attention"].is_null(), repo["last_sync_ms"].as_i64()) {
                (false, _) => Mood::Needs,
                (true, None) => Mood::Off,
                _ => Mood::Fine,
            };
            let branch = repo["branch"].as_str().map(clean).unwrap_or_default();
            (mood, label, cut(&branch, 12, app.look.more()))
        }
        Tab::Activity => app.run(name).map_or_else(
            || (Mood::Off, label, String::new()),
            |run| {
                let at = run["started_ms"].as_i64().unwrap_or(0);
                (
                    mood_of_run(run),
                    app.name_of(run),
                    short_moment(at, app.now),
                )
            },
        ),
        Tab::Settings => (Mood::Fine, label, String::new()),
    }
}

/// The word beside a sync's name.
fn sync_word(app: &App, sync: &SyncState, mood: Mood) -> String {
    if let Some(progress) = &sync.progress {
        let (done, total) = if progress.bytes_total > 0 {
            (progress.bytes_done, progress.bytes_total)
        } else {
            (progress.items_done, progress.items_total)
        };
        return match total {
            0 => "comparing".to_owned(),
            _ => format!("{}%", done.saturating_mul(100).min(total * 100) / total),
        };
    }
    match mood {
        Mood::Busy => "running".to_owned(),
        Mood::Off if sync.standing == "off" => "off".to_owned(),
        Mood::Off => "paused".to_owned(),
        Mood::Needs => match sync.needs.first().map(|need| need.kind.as_str()) {
            Some("approval") => "approve?".to_owned(),
            Some("conflicts") => count(
                i64::try_from(sync.conflicts).unwrap_or(0),
                "conflict",
                "conflicts",
            ),
            Some("problems") => "problems".to_owned(),
            _ => "needs you".to_owned(),
        },
        Mood::Bad => "failed".to_owned(),
        Mood::Waits => "waiting".to_owned(),
        Mood::Fine => sync
            .last_run
            .as_ref()
            .map(|run| short_moment(run.ended_ms.unwrap_or(run.started_ms), app.now))
            .unwrap_or_default(),
    }
}

fn connection_state(has: &Value) -> (Mood, String) {
    match has["state"].as_str().unwrap_or("unknown") {
        "ok" | "connected" | "online" => (Mood::Fine, "it answers".to_owned()),
        "unknown" => (Mood::Off, "not used yet".to_owned()),
        "unreachable" | "offline" => (Mood::Waits, "it does not answer".to_owned()),
        "auth" | "needs_auth" | "needs_sign_in" => {
            (Mood::Needs, "the sign-in was refused".to_owned())
        }
        other => (Mood::Needs, clean(&other.replace('_', " "))),
    }
}

fn setting_rows(app: &App, paint: &mut Paint<'_>, area: Rect) {
    let rows = app.settings();
    let at = app.chosen_at();
    for (place, index) in window(at, rows.len(), area.height).enumerate() {
        let (label, value, does) = &rows[index];
        let y = area.y + row(place);
        paint.text(area.x + 1, y, 19, label, app.look.quiet());
        let room = area.width.saturating_sub(23);
        let value = if *label == "Setup file" {
            cut_start(value, usize::from(room), app.look.more())
        } else {
            value.clone()
        };
        paint.text(area.x + 21, y, room, &value, Style::new());
        if index == at {
            paint.chosen(
                area.x,
                y,
                area.width,
                does.is_some() && app.pages.is_empty(),
            );
        }
        paint.hit(area.x, y, area.width, Hit::Row(index));
    }
}

/// Lines about the chosen one.
struct Facts<'a, 'b> {
    paint: &'a mut Paint<'b>,
    area: Rect,
    y: u16,
}

impl Facts<'_, '_> {
    fn rest(&self) -> Rect {
        Rect {
            y: self.y,
            height: self.area.bottom().saturating_sub(self.y),
            ..self.area
        }
    }

    fn head(&mut self, title: &str, right: &str) {
        let wide = columns_of(right);
        let room = self.area.width.saturating_sub(wide + 1);
        let title_style = self.paint.look.title();
        let quiet = self.paint.look.quiet();
        self.paint
            .text(self.area.x, self.y, room, &clean(title), title_style);
        self.paint.right(self.area, self.y, right, quiet);
        self.y += 1;
    }

    fn line(&mut self, text: &str, style: Style) {
        if !text.is_empty() {
            self.y += self.paint.wrapped(self.rest(), text, style);
        }
    }

    fn sign(&mut self, mood: Mood, text: &str) {
        if self.rest().height == 0 {
            return;
        }
        let style = self.paint.look.mood(mood);
        let sign = self.paint.look.sign(mood);
        self.paint.text(self.area.x, self.y, 1, sign, style);
        let rest = self.rest();
        let rest = Rect {
            x: rest.x + 2,
            width: rest.width.saturating_sub(2),
            ..rest
        };
        self.y += self.paint.wrapped(rest, text, style).max(1);
    }

    /// A label and its value. Nothing for an empty value.
    fn fact(&mut self, label: &str, value: &str) {
        if value.is_empty() || self.rest().height == 0 {
            return;
        }
        let quiet = self.paint.look.quiet();
        self.paint.text(self.area.x, self.y, 15, label, quiet);
        let rest = self.rest();
        let rest = Rect {
            x: rest.x + 16,
            width: rest.width.saturating_sub(16),
            ..rest
        };
        self.y += self.paint.wrapped(rest, value, Style::new()).max(1);
    }

    fn gap(&mut self) {
        self.y += 1;
    }
}

fn about_sync(app: &App, facts: &mut Facts<'_, '_>) {
    let Some(sync) = app.sync() else {
        facts.line(
            "A sync keeps two or more folders the same. N makes one.",
            app.look.quiet(),
        );
        return;
    };
    let mode = app.setting("sync", &sync.name, "mode");
    facts.head(&sync.name, &mode);
    let folders: Vec<String> = app
        .table("sync", &sync.name)
        .as_array()
        .into_iter()
        .flatten()
        .filter(|setting| setting["key"] == "folders")
        .filter_map(|setting| setting["value"].as_array())
        .flatten()
        .filter_map(|folder| folder.as_str().map(clean))
        .collect();
    let arrow = app.look.arrow(&mode);
    let one = folders.join(&format!("  {arrow}  "));
    if folders.len() == 2 && width(&one) <= usize::from(facts.area.width) {
        facts.line(&one, Style::new());
    } else {
        for (at, folder) in folders.iter().enumerate() {
            let before = if at == 0 {
                String::new()
            } else {
                format!("{arrow} ")
            };
            let room = usize::from(facts.area.width).saturating_sub(width(&before));
            let folder = cut_start(folder, room, app.look.more());
            facts.line(&format!("{before}{folder}"), Style::new());
        }
    }
    facts.gap();
    for need in &sync.needs {
        let mood = if need.kind == "failed" {
            Mood::Bad
        } else {
            Mood::Needs
        };
        facts.sign(mood, &clean(&need.words));
    }
    if sync.standing == "waiting"
        && sync.needs.is_empty()
        && sync.paused.is_none()
        && let Some(reason) = &sync.waiting_for
    {
        let words = reason.words.as_deref().unwrap_or(&reason.code);
        let again = sync.retry_at_ms.filter(|at| *at > app.now.ms);
        let again = again.map_or_else(String::new, |at| {
            format!(" Tried again at {}.", moment(at, app.now))
        });
        facts.sign(Mood::Waits, &format!("{}{again}", clean(words)));
    }
    if sync.progress.is_some() {
        facts.sign(Mood::Busy, &under_way(app, sync));
    }
    if let Some(paused) = sync.paused {
        let until = paused.until_ms.map_or_else(
            || "Paused until you let it go on".to_owned(),
            |at| format!("Paused until {}", moment(at, app.now)),
        );
        facts.sign(Mood::Off, &until);
    }
    if sync.standing == "off" {
        facts.sign(Mood::Off, "Off: it runs only when you say so");
    }
    let dot = app.look.dot();
    let last = sync.last_run.as_ref().map_or_else(
        || "it has never run".to_owned(),
        |run| {
            let copied = count(i64::try_from(run.files).unwrap_or(0), "file", "files");
            let mut parts = vec![moment(run.started_ms, app.now)];
            parts.push(if run.files == 0 {
                "no changes".to_owned()
            } else {
                format!("{copied}, {}", size(run.bytes))
            });
            parts.extend(run.ended_ms.map(|end| lasting(end - run.started_ms)));
            parts.join(&format!(" {dot} "))
        },
    );
    facts.fact("Last run", &last);
    let on_change = app.setting("sync", &sync.name, "when").contains("change");
    let next = match (on_change, sync.next_run_ms) {
        _ if sync.standing == "off" || sync.paused.is_some() => String::new(),
        (true, Some(at)) => format!("on change, or {}", moment(at, app.now)),
        (true, None) => "on change".to_owned(),
        (false, Some(at)) => moment(at, app.now),
        (false, None) => "when you say so".to_owned(),
    };
    facts.fact("Next", &next);
    let hours = day(app.value(&What::Runs), sync.id, app.now);
    if hours.iter().any(Option::is_some) && facts.rest().height > 0 {
        facts.fact("Last 24 hours", &chart(app.look, &hours));
    }
    for note in &sync.folders {
        facts.line(&clean(note), app.look.quiet());
    }
}

/// One character an hour: how much was copied, or that it went wrong.
fn chart(look: Look, hours: &[Option<Result<i64, ()>>; 24]) -> String {
    let most = hours
        .iter()
        .filter_map(|hour| hour.and_then(Result::ok))
        .max()
        .unwrap_or(0)
        .max(1);
    hours
        .iter()
        .map(|hour| match hour {
            None => " ",
            Some(Err(())) => "!",
            Some(Ok(0)) => look.dot(),
            Some(Ok(files)) => {
                let height = usize::try_from(files * 7 / most).unwrap_or(0).min(7);
                look.heights()[height]
            }
        })
        .collect()
}

fn used_by(app: &App, name: &str) -> String {
    let users: Vec<String> = app
        .users(name)
        .into_iter()
        .map(|(kind, name)| match kind.as_str() {
            "sync" => clean(&name),
            kind => format!("{} ({kind})", clean(&name)),
        })
        .collect();
    if users.is_empty() {
        "nothing yet".to_owned()
    } else {
        users.join(", ")
    }
}

fn about_connection(app: &App, facts: &mut Facts<'_, '_>) {
    let Some(name) = app.chosen() else {
        facts.line(
            "A connection is a NAS, a computer over SSH, a bucket, a WebDAV server or a \
             Google Drive. Folders on it can be in a sync. N makes one.",
            app.look.quiet(),
        );
        return;
    };
    let has = app.entry(&What::Connections, &name);
    let of = |key: &str| app.setting("connection", &name, key);
    facts.head(&name, &of("kind"));
    for key in ["address", "bucket", "account"] {
        let value = of(key);
        if !value.is_empty() {
            facts.line(&value, Style::new());
            break;
        }
    }
    facts.gap();
    let (mood, words) = connection_state(has);
    facts.sign(mood, &words);
    facts.fact("User", &of("user"));
    facts.fact("Share", &of("share"));
    facts.fact(
        "Last answered",
        &has["last_success_ms"]
            .as_i64()
            .map(|at| moment(at, app.now))
            .unwrap_or_default(),
    );
    if of("kind") != "drive" {
        let kept = if has["has_secret"] == true {
            "kept"
        } else {
            "none"
        };
        facts.fact("Password", kept);
    }
    facts.fact("Used by", &used_by(app, &name));
}

fn about_vault(app: &App, facts: &mut Facts<'_, '_>) {
    let Some(name) = app.chosen() else {
        facts.line(
            "A vault is a folder whose files are encrypted before they leave this \
             computer, in the format of Cryptomator. N makes one.",
            app.look.quiet(),
        );
        return;
    };
    let has = app.entry(&What::Vaults, &name);
    facts.head(&name, "vault");
    facts.line(&app.setting("vault", &name, "in"), Style::new());
    facts.gap();
    if has["vault"]["keep_password"] == true {
        facts.sign(
            Mood::Fine,
            "Syncs open it by themselves; its password is kept",
        );
    } else if has["unlocked"] == true {
        facts.sign(
            Mood::Fine,
            "Open until you lock it or the daemon stops. K keeps its password.",
        );
    } else {
        facts.sign(
            Mood::Off,
            "Locked: what uses it waits. u opens it, K keeps its password.",
        );
    }
    facts.fact("Used by", &used_by(app, &name));
}

fn about_repository(app: &App, facts: &mut Facts<'_, '_>) {
    let Some(name) = app.chosen() else {
        facts.line(
            "A repository here is pulled, committed and pushed in one go, by hand or by \
             itself. N adds one that is on this computer, C clones one.",
            app.look.quiet(),
        );
        return;
    };
    let repo = app.entry(&What::Repositories, &name);
    let text = |key: &str| repo[key].as_str().map(clean).unwrap_or_default();
    facts.head(&name, &text("branch"));
    facts.line(&text("path"), Style::new());
    facts.line(&text("remote_url"), app.look.quiet());
    facts.gap();
    let what = What::Repository(name.clone());
    let status = &app.value(&what)["status"];
    let number = |key: &str| status[key].as_i64().unwrap_or(0);
    if let Some(why) = app.wrong(&what) {
        facts.sign(Mood::Bad, why);
    } else if !text("attention").is_empty() {
        facts.sign(
            Mood::Needs,
            &format!("It needs you: ferry repo status {name}"),
        );
    } else if status["blocked"] == "git.remote.missing" {
        facts.sign(Mood::Off, "It has no address to sync with. e gives it one.");
    } else if let Some(why) = status["blocked"].as_str() {
        facts.sign(Mood::Needs, &clean(why));
    }
    if status.is_object() {
        facts.fact("Changed", &count(number("changed"), "file", "files"));
        facts.fact("New", &count(number("new_files"), "file", "files"));
        facts.fact("To send", &count(number("ahead"), "commit", "commits"));
        facts.fact("To get", &count(number("behind"), "commit", "commits"));
    }
    facts.fact("Syncs", &clean(&crate::form::shown(&repo["when"])));
    facts.fact(
        "Last sync",
        &repo["last_sync_ms"]
            .as_i64()
            .map_or_else(|| "never".to_owned(), |at| moment(at, app.now)),
    );
}

fn about_run(app: &App, facts: &mut Facts<'_, '_>) {
    let Some(run) = app.chosen().and_then(|id| app.run(&id)) else {
        return;
    };
    facts.head(&app.name_of(run), &format!("run {}", run["id"]));
    facts.gap();
    facts.sign(mood_of_run(run), result_words(run));
    if let Some(detail) = run["detail"].as_str() {
        facts.line(&clean(detail), Style::new());
    }
    let at = run["started_ms"].as_i64().unwrap_or(0);
    facts.fact("Started", &moment(at, app.now));
    facts.fact("Took", &took(run).unwrap_or_default());
    facts.fact("Did", &did(run));
}

// --------------------------------------------------------------- the pages

fn draw_page(app: &App, paint: &mut Paint<'_>, body: Rect, page: &mut Page, on_top: bool) {
    let inner = Rect {
        x: body.x + 1,
        width: body.width - 2,
        ..body
    };
    match page {
        Page::List(list) => draw_list(app, paint, inner, list, on_top),
        Page::Form(form) => draw_form(app, paint, inner, form, on_top),
        Page::Output {
            title,
            text,
            top,
            busy,
        } => {
            paint.text(
                inner.x,
                inner.y,
                inner.width,
                &clean(title),
                app.look.title(),
            );
            let keys = foot_of(app);
            let used = paint.keys(inner, &keys);
            let area = Rect {
                y: inner.y + 2,
                height: inner.height.saturating_sub(used + 3),
                ..inner
            };
            if busy.is_some() {
                let words = app.under_way().unwrap_or(app.look.more());
                paint.text(area.x, area.y, area.width, words, app.look.mood(Mood::Busy));
                return;
            }
            let lines: Vec<String> = text
                .lines()
                .flat_map(|line| wrap(&clean(line), usize::from(area.width)))
                .collect();
            scrolled(paint, area, &lines, top);
        }
        Page::Picker(picker) => draw_picker(app, paint, body, picker),
        Page::Commands { typed, at } => draw_commands(app, paint, body, typed, *at),
        Page::Keys { top } => {
            let lines = key_lines(app);
            let rows = row(lines.len()) + 2;
            let area = paint.over(body, 64, rows, "Keys");
            scrolled(paint, area, &lines, top);
        }
        Page::Sure { lines, .. } => {
            let wide = lines.iter().map(|line| width(line)).max().unwrap_or(0);
            let wide = u16::try_from(wide.max(30))
                .unwrap_or(70)
                .min(body.width - 6);
            let lines: Vec<String> = lines
                .iter()
                .flat_map(|line| wrap(line, usize::from(wide)))
                .collect();
            let area = paint.over(body, wide + 4, row(lines.len()) + 4, "Sure?");
            let text = Rect {
                height: area.height.saturating_sub(2),
                ..area
            };
            paint.wrapped(text, &lines.join("\n"), Style::new());
            paint.keys(area, &[("y", "yes".to_owned()), ("n", "no".to_owned())]);
        }
        Page::Secret(secret) => {
            let area = paint.over(body, 60, 6, "Password");
            let used = paint.wrapped(area, &secret.question, Style::new());
            let dots = "*".repeat(secret.typed.chars().count());
            let y = (area.y + used).min(area.bottom() - 2);
            let shown = cut_start(&dots, usize::from(area.width - 1), "");
            let wide = paint.text(area.x, y, area.width, &shown, Style::new());
            paint.cursor = Some(Position::new(area.x + wide, y));
            paint.keys(
                area,
                &[("Enter", "go on".to_owned()), ("Esc", "leave".to_owned())],
            );
        }
        Page::Typed { question, typed } => {
            let area = paint.over(body, 66, 6, "Why?");
            let used = paint.wrapped(area, question, Style::new());
            let y = (area.y + used).min(area.bottom() - 2);
            let shown = cut_start(typed, usize::from(area.width - 1), app.look.more());
            let wide = paint.text(area.x, y, area.width, &shown, app.look.title());
            paint.cursor = Some(Position::new(area.x + wide, y));
            paint.keys(
                area,
                &[("Enter", "go on".to_owned()), ("Esc", "leave".to_owned())],
            );
        }
    }
}

/// The keys of the page on top. The pages are out of `app` while they are
/// drawn, so it is asked with each kind of page here.
fn foot_of(_: &App) -> Vec<(&'static str, String)> {
    vec![
        ("j k", "move".to_owned()),
        ("Ctrl-C", "stop it".to_owned()),
        ("Esc", "back".to_owned()),
    ]
}

fn scrolled(paint: &mut Paint<'_>, area: Rect, lines: &[String], top: &mut usize) {
    *top = (*top).min(lines.len().saturating_sub(usize::from(area.height)));
    for (place, line) in lines
        .iter()
        .skip(*top)
        .take(usize::from(area.height))
        .enumerate()
    {
        paint.text(area.x, area.y + row(place), area.width, line, Style::new());
    }
}

fn key_lines(app: &App) -> Vec<String> {
    let mut lines: Vec<String> = app
        .actions()
        .into_iter()
        .filter(|entry| !entry.key.is_empty())
        .map(|entry| format!("{:<9}{}", entry.key, entry.label))
        .collect();
    lines.push(String::new());
    for (key, label) in [
        ("j k", "down and up; the arrows too"),
        ("g G", "to the first and the last"),
        ("Tab", "the next tab"),
        ("Enter", "what is most likely wanted"),
        ("n", "the next thing that needs you"),
        ("/", "find by name"),
        (":", "the list of all commands, and any command typed"),
        ("Esc", "back"),
        ("Ctrl-C", "stop what this waits for, or leave"),
    ] {
        lines.push(format!("{key:<9}{label}"));
    }
    lines
}

fn draw_list(app: &App, paint: &mut Paint<'_>, area: Rect, list: &List, on_top: bool) {
    paint.text(
        area.x,
        area.y,
        area.width,
        &clean(&list.lists.title()),
        app.look.title(),
    );
    let used = paint.keys(area, &app.keys_of_list(list));
    let mut y = area.y + 1;
    let bottom = area.bottom().saturating_sub(used + 1);
    for (mood, text) in list.head(app.now) {
        let rest = Rect {
            y,
            height: bottom.saturating_sub(y),
            ..area
        };
        let style = mood.map_or_else(Style::new, |mood| app.look.mood(mood));
        let text = match mood {
            Some(mood) => format!("{} {text}", app.look.sign(mood)),
            None => text,
        };
        y += paint.wrapped(rest, &text, style);
    }
    y += 1;
    let rows = Rect {
        y,
        height: bottom.saturating_sub(y),
        ..area
    };
    if let Some(why) = &list.wrong {
        paint.wrapped(rows, why, app.look.mood(Mood::Bad));
        return;
    }
    if list.value.is_none() {
        paint.text(
            rows.x,
            rows.y,
            rows.width,
            app.look.more(),
            app.look.quiet(),
        );
        return;
    }
    let all = list.length();
    if all == 0 {
        paint.wrapped(rows, list.nothing(), app.look.quiet());
        return;
    }
    let shown = window(list.at, all, rows.height);
    let lines = list.lines(shown.start, shown.len(), app.now);
    let before = lines.iter().map(|line| width(&line.before)).max();
    let before = u16::try_from(before.unwrap_or(0)).unwrap_or(0);
    for (place, line) in lines.iter().enumerate() {
        let y = rows.y + row(place);
        if let Some(mood) = line.mood {
            paint.text(rows.x, y, 1, app.look.sign(mood), app.look.mood(mood));
        }
        let style = line
            .mood
            .map_or_else(Style::new, |mood| app.look.mood(mood));
        paint.text(rows.x + 2, y, before, &line.before, style);
        let x = rows.x + 2 + before + u16::from(before > 0) * 2;
        let after = cut(&line.after, usize::from(rows.width / 2), app.look.more());
        let wide = columns_of(&after);
        let room = (rows.right().saturating_sub(x)).saturating_sub(wide + 2);
        let text = cut_start(&line.text, usize::from(room), app.look.more());
        paint.text(x, y, room, &text, Style::new());
        paint.right(rows, y, &after, app.look.quiet());
        let index = shown.start + place;
        if index == list.at {
            paint.chosen(rows.x, y, rows.width, on_top);
        }
        paint.hit(rows.x, y, rows.width, Hit::Row(index));
    }
}

fn draw_form(app: &App, paint: &mut Paint<'_>, area: Rect, form: &Form, on_top: bool) {
    paint.text(
        area.x,
        area.y,
        area.width,
        &clean(&form.title),
        app.look.title(),
    );
    let keys = [
        ("Ctrl-S", form.button.to_lowercase()),
        ("Ctrl-L", "setup file lines".to_owned()),
        ("Ctrl-Y", "copy the command".to_owned()),
        ("Esc", "leave".to_owned()),
    ];
    let used = paint.keys(area, &keys);
    // From the bottom: the keys, the command, what is wrong or the help.
    let typed = wrap(&form.typed(), usize::from(area.width));
    let typed_rows = row(typed.len()).min(2);
    let mut bottom = area.bottom().saturating_sub(used + typed_rows + 1);
    for (place, line) in typed.iter().take(2).enumerate() {
        paint.text(
            area.x,
            bottom + row(place),
            area.width,
            line,
            app.look.quiet(),
        );
    }
    bottom = bottom.saturating_sub(2);
    let under = Rect {
        y: bottom,
        height: 2,
        ..area
    };
    if form.busy.is_some() {
        let words = app.under_way().unwrap_or(app.look.more());
        paint.wrapped(under, words, app.look.mood(Mood::Busy));
    } else if let Some(wrong) = &form.wrong {
        paint.wrapped(under, wrong, app.look.mood(Mood::Bad));
    } else if let Row::Field(at) = form.row() {
        paint.wrapped(under, form.fields[at].help, app.look.quiet());
    }
    if form.shows_lines && !form.lines.is_empty() {
        let rows = row(form.lines.len()).min(area.height / 3);
        bottom = bottom.saturating_sub(rows + 1);
        for (place, line) in form.lines.iter().take(usize::from(rows)).enumerate() {
            paint.text(
                area.x + 2,
                bottom + row(place),
                area.width - 2,
                line,
                app.look.mood(Mood::Busy),
            );
        }
    }
    let rows = Rect {
        y: area.y + 2,
        height: bottom.saturating_sub(area.y + 3),
        ..area
    };
    let all = form.rows();
    for (place, index) in window(form.at, all.len(), rows.height).enumerate() {
        let y = rows.y + row(place);
        let here = index == form.at;
        match all[index] {
            Row::Field(at) => draw_field(app, paint, rows, y, form, at, here && on_top),
            Row::AnotherFolder => {
                paint.text(
                    rows.x + 22,
                    y,
                    rows.width - 22,
                    "+ another folder",
                    app.look.key(),
                );
                if here {
                    paint.chosen(rows.x + 22, y, 16, on_top);
                }
            }
            Row::Options => {
                let text = format!(
                    "{} {}",
                    if form.options { "-" } else { "+" },
                    form.options_line()
                );
                let wide = paint.text(rows.x, y, rows.width, &text, app.look.key());
                if here {
                    paint.chosen(rows.x, y, wide, on_top);
                }
            }
            Row::Button => {
                let text = format!("[ {} ]", form.button);
                let wide = paint.text(rows.x, y, rows.width, &text, app.look.title());
                if here {
                    paint.chosen(rows.x, y, wide, on_top);
                }
            }
        }
        paint.hit(rows.x, y, rows.width, Hit::Row(index));
    }
}

fn draw_field(
    app: &App,
    paint: &mut Paint<'_>,
    area: Rect,
    y: u16,
    form: &Form,
    at: usize,
    here: bool,
) {
    let field = &form.fields[at];
    let indent = u16::from(field.option) * 2;
    let label = if here {
        app.look.title()
    } else {
        app.look.quiet()
    };
    paint.text(area.x + indent, y, 21 - indent, field.label, label);
    let x = area.x + 22;
    let room = area.right().saturating_sub(x);
    let (shown, choice) = match field.takes {
        Takes::Choice(choices) => {
            let shown = choices
                .iter()
                .find(|(key, _)| *key == field.value)
                .map_or(field.value.as_str(), |(_, shown)| *shown);
            (format!("< {shown} >"), true)
        }
        Takes::Switch => {
            let shown = if field.value == "true" { "yes" } else { "no" };
            (format!("< {shown} >"), true)
        }
        _ => (clean(&field.value), false),
    };
    if choice {
        let wide = paint.text(x, y, room, &shown, Style::new());
        if here {
            paint.chosen(x, y, wide, true);
        }
        return;
    }
    if !here {
        let shown = cut_start(&shown, usize::from(room), app.look.more());
        paint.text(x, y, room, &shown, Style::new());
        return;
    }
    // The part of the text around the cursor.
    let before: String = shown.chars().take(form.cursor).collect();
    let left = cut_start(
        &before,
        usize::from(room.saturating_sub(2)),
        app.look.more(),
    );
    let wide = paint.text(x, y, room, &left, Style::new());
    let after: String = shown.chars().skip(form.cursor).collect();
    paint.text(x + wide, y, room.saturating_sub(wide), &after, Style::new());
    let style = Style::new().add_modifier(ratatui::style::Modifier::UNDERLINED);
    paint.buffer.set_style(Rect::new(x, y, room, 1), style);
    paint.cursor = Some(Position::new(x + wide, y));
}

fn draw_picker(app: &App, paint: &mut Paint<'_>, body: Rect, picker: &Picker) {
    let title = if picker.folder.is_empty() {
        "Where is the folder?".to_owned()
    } else {
        cut_start(&clean(&picker.folder), 50, app.look.more())
    };
    let area = paint.over(body, 66, body.height, &title);
    let top = picker.folder.is_empty();
    let uses = !top && picker.at == 0;
    let mut keys = vec![("Enter", if uses { "use it" } else { "open" }.to_owned())];
    if picker.new.is_some() {
        keys = vec![("Enter", "make it".to_owned())];
    } else if !top {
        keys.push(("Left", "up".to_owned()));
        keys.push(("n", "new folder".to_owned()));
    }
    keys.push(("Esc", "leave".to_owned()));
    let used = paint.keys(area, &keys);
    let mut area = Rect {
        height: area.height.saturating_sub(used + 1),
        ..area
    };
    if let Some(name) = &picker.new {
        let wide = paint.text(area.x, area.y, area.width, "New folder: ", app.look.title());
        let room = area.width.saturating_sub(wide + 1);
        let shown = cut_start(name, usize::from(room), app.look.more());
        let typed = paint.text(area.x + wide, area.y, room, &shown, Style::new());
        paint.cursor = Some(Position::new(area.x + wide + typed, area.y));
        return;
    }
    if let Some(wrong) = &picker.wrong {
        let used = paint.wrapped(area, wrong, app.look.mood(Mood::Bad)) + 1;
        area.y += used;
        area.height = area.height.saturating_sub(used);
    } else if picker.busy.is_some() {
        paint.text(
            area.x,
            area.y,
            area.width,
            app.look.more(),
            app.look.quiet(),
        );
        return;
    }
    let mut names: Vec<String> = Vec::new();
    if !top {
        names.push("Use this folder".to_owned());
    }
    names.extend(picker.folders.iter().map(|(name, _)| {
        if top {
            name.clone()
        } else {
            format!("{name}/")
        }
    }));
    for (place, index) in window(picker.at, names.len(), area.height).enumerate() {
        let y = area.y + row(place);
        let style = if index == 0 && !top {
            app.look.key()
        } else {
            Style::new()
        };
        paint.text(area.x, y, area.width, &names[index], style);
        if index == picker.at {
            paint.chosen(area.x, y, area.width, true);
        }
        paint.hit(area.x, y, area.width, Hit::Row(index));
    }
}

fn draw_commands(app: &App, paint: &mut Paint<'_>, body: Rect, typed: &str, at: usize) {
    let area = paint.over(body, 74, body.height, "What to do");
    let shown = format!(": {}", cut_start(typed, usize::from(area.width - 3), ""));
    let wide = paint.text(area.x, area.y, area.width, &shown, app.look.title());
    paint.cursor = Some(Position::new(area.x + wide, area.y));
    let found = app.found(typed);
    let used = paint.keys(
        area,
        &[
            ("Enter", "do it".to_owned()),
            ("Ctrl-Y", "copy the command".to_owned()),
            ("Esc", "leave".to_owned()),
        ],
    );
    // What would be typed in a shell for the chosen one.
    let bottom = area.bottom().saturating_sub(used + 1);
    if let Some(entry) = found.get(at) {
        let command = entry.does.typed();
        paint.text(area.x, bottom, area.width, &command, app.look.quiet());
    }
    let rows = Rect {
        y: area.y + 2,
        height: bottom.saturating_sub(area.y + 3),
        ..area
    };
    for (place, index) in window(at, found.len(), rows.height).enumerate() {
        let y = rows.y + row(place);
        paint.text(
            rows.x,
            y,
            rows.width - 6,
            &clean(&found[index].label),
            Style::new(),
        );
        paint.right(rows, y, found[index].key, app.look.key());
        if index == at {
            paint.chosen(rows.x, y, rows.width, true);
        }
        paint.hit(rows.x, y, rows.width, Hit::Row(index));
    }
}

/// How something looks that is in the setup file and waits.
fn waiting(why: &str) -> Mood {
    if App::asks_somebody(why) {
        Mood::Needs
    } else {
        Mood::Waits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_breaks_between_words_and_long_words_break_too() {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(wrap("a\n\nb", 8), ["a", "", "b"]);
        assert_eq!(wrap("a abcdefghij", 4), ["a", "abcd", "efgh", "ij"]);
    }

    #[test]
    fn the_chosen_row_is_always_shown() {
        assert_eq!(window(0, 3, 10), 0..3);
        assert_eq!(window(12, 30, 10), 3..13);
        assert_eq!(window(0, 0, 10), 0..0);
    }
}

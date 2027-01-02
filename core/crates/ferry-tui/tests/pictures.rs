//! The screen as text, at 80 by 24 and at 200 by 60, and what the keys do
//! (ARCHITECTURE §15.5). The pictures are in `tests/pictures`; after a
//! change that was meant, `FERRY_PICTURES=write` writes them again.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ferry_tui::app::{App, Do, Tab};
use ferry_tui::link::{Answer, Link, News};
use ferry_tui::look::Look;
use ferry_tui::words::Now;
use ferry_wire::state::{LastRun, Need, Paused, Progress, Reason, SyncState};
use ferry_wire::{DaemonInfo, State};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use serde_json::{Value, json};
use tokio::sync::oneshot;

// 2027-01-01 09:45 UTC.
const NOW: Now = Now {
    ms: 1_798_796_700_000,
    offset_minutes: 0,
};
const MINUTE: i64 = 60_000;

const PLAIN: Look = Look {
    colour: false,
    unicode: true,
};

fn sync(id: i64, name: &str, standing: &str) -> SyncState {
    SyncState {
        id,
        name: name.to_owned(),
        position: u32::try_from(id).unwrap(),
        standing: standing.to_owned(),
        overdue: false,
        waiting_for: None,
        owed_since_ms: None,
        retry_at_ms: None,
        last_run: Some(LastRun {
            id,
            started_ms: NOW.ms - 5 * MINUTE * id,
            ended_ms: Some(NOW.ms - 5 * MINUTE * id + 38_000),
            result: Some("done".to_owned()),
            why: None,
            files: 14,
            bytes: 48_000_000,
        }),
        next_run_ms: Some(NOW.ms + 10 * MINUTE),
        progress: None,
        conflicts: 0,
        problems: 0,
        paused: None,
        folders: Vec::new(),
        needs: Vec::new(),
    }
}

fn need(kind: &str, words: &str) -> Need {
    Need {
        kind: kind.to_owned(),
        words: words.to_owned(),
        command: Vec::new(),
    }
}

fn state() -> State {
    let mut photos = sync(1, "Photos", "idle");
    photos.conflicts = 1;
    photos.needs = vec![need("conflicts", "1 file changed in both folders")];
    let mut camera = sync(2, "Camera", "running");
    camera.progress = Some(Progress {
        run_id: 90,
        comparing: false,
        path: Some("2026/DSC_0192.raw".to_owned()),
        items_done: 3,
        items_total: 9,
        bytes_done: 31_000_000,
        bytes_total: 48_000_000,
    });
    let mut music = sync(3, "Music", "waiting");
    music.waiting_for = Some(Reason {
        code: "unreachable".to_owned(),
        words: Some("NAS does not answer".to_owned()),
    });
    let mut papers = sync(4, "Papers, encrypted", "needs_approval");
    papers.needs = vec![need("approval", "It would delete 212 of 800 files")];
    let mut old = sync(5, "Old laptop", "off");
    old.next_run_ms = None;
    let books = sync(6, "Books", "scheduled");
    let mut mail = sync(7, "Mail", "idle");
    mail.paused = Some(Paused { until_ms: None });
    let syncs = [photos, camera, music, papers, old, books, mail];
    State {
        syncs: syncs.into_iter().map(|sync| (sync.id, sync)).collect(),
    }
}

fn table(kind: &str, name: &str, settings: &[(&str, Value)]) -> Value {
    let settings: Vec<Value> = settings
        .iter()
        .map(|(key, value)| json!({"key": key, "value": value, "is_default": false}))
        .collect();
    json!({"kind": kind, "name": name, "settings": settings})
}

fn run(id: i64, sync: i64, ago: i64, result: &str, files: i64) -> Value {
    json!({
        "id": id, "sync_id": sync, "started_ms": NOW.ms - ago,
        "ended_ms": NOW.ms - ago + 38_000, "result": result, "detail": null,
        "counts": {
            "files_to_target": files, "files_to_hub": 0, "trashed": 0, "renamed": 0,
            "conflicts": 0, "failed": 0,
        },
    })
}

/// What the daemon would print.
fn daemon(args: &[String]) -> Value {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["config", "show", ..] => json!([
            table(
                "connection",
                "NAS",
                &[
                    ("kind", json!("smb")),
                    ("address", json!("nas.local")),
                    ("user", json!("sam")),
                ]
            ),
            table("vault", "Private", &[("in", json!("NAS:private"))]),
            table(
                "sync",
                "Photos",
                &[
                    ("folders", json!(["~/Pictures", "NAS:photos"])),
                    ("mode", json!("two-way")),
                    ("when", json!(["change", "every 15 minutes"])),
                    ("trash", json!(true)),
                    ("guard_percent", json!(25)),
                ]
            ),
            table(
                "sync",
                "Papers, encrypted",
                &[
                    (
                        "folders",
                        json!([
                            "~/Papers",
                            "Private:",
                            "/Volumes/Backup/Very/Long/Name/Papers"
                        ])
                    ),
                    ("mode", json!("mirror")),
                    ("when", json!(["02:00"])),
                ]
            ),
        ]),
        ["config", "check", ..] => json!({
            "right": true, "used": true, "mistakes": [], "problem": null, "would": [], "waits": [],
        }),
        ["config", "path", ..] => json!({
            "file": "/home/sam/.config/ferry/ferry.toml", "exists": true, "computer": "desk",
        }),
        ["config", "set", ..] => json!({
            "lines": ["[sync.Photos]", "folders = [\"~/Pictures\", \"NAS:photos\"]"],
            "mistakes": [], "done": [], "waits": [],
        }),
        ["connection", "list", ..] => json!([{
            "id": 1, "name": "NAS", "state": "ok", "has_secret": true,
            "last_success_ms": NOW.ms - 5 * MINUTE,
        }]),
        ["connection", "test", ..] => json!({"ok": true, "summary": "It works."}),
        ["vault", "list", ..] => {
            json!([{"vault": {"id": 1, "name": "Private", "keep_password": false}, "unlocked": false}])
        }
        ["repo", "list", ..] => json!([{
            "id": 1, "name": "notes", "path": "/home/sam/notes", "branch": "main",
            "remote_url": "https://example.com/sam/notes.git", "attention": null,
            "when": ["change after 30 seconds", "every 15 minutes"],
            "last_sync_ms": NOW.ms - 60 * MINUTE,
        }]),
        ["repo", "status", ..] => json!({"status": {
            "ahead": 1, "behind": 0, "changed": 2, "new_files": 0, "blocked": null,
        }}),
        ["settings", "list", ..] => json!([
            {"key": "app.screen.seen_ms", "value_json": (NOW.ms - 20 * 60 * MINUTE).to_string()},
            {"key": "git.commit_message", "value_json": "\"Update from {device}: {count} files\""},
        ]),
        ["sync", "history", _, "--run", ..] => json!([
            {"path": "2026/DSC_0191.raw", "action": "copy", "side": "target", "bytes": 48_000_000,
             "state": "done"},
            {"path": "2026/locked.raw", "action": "copy", "side": "target", "bytes": 0,
             "state": "failed", "error_message": "access was refused"},
        ]),
        ["sync", "history", ..] => json!([
            run(91, 1, 5 * MINUTE, "done", 14),
            run(89, 1, 3 * 60 * MINUTE, "done", 0),
            run(88, 1, 6 * 60 * MINUTE, "failed", 0),
            run(87, 1, 10 * 60 * MINUTE, "done", 100),
            run(80, 4, 30 * 60 * MINUTE, "done", 3),
        ]),
        ["sync", "plan", ..] => json!({"targets": [{
            "target": "Private:", "waiting": null,
            "summary": {
                "copy_to_target": 2, "bytes_to_target": 1_500_000, "copy_to_hub": 0,
                "bytes_to_hub": 0, "removes_on_target": 212, "target_files": 800,
            },
            "guards": [{"message": "It would delete 212 of 800 files in Private:."}],
            "items_not_shown": 0,
            "items": [
                {"path": "new.pdf", "action": "copy", "side": "target", "bytes": 1_500_000},
                {"path": "old/small.pdf", "action": "trash", "side": "target", "bytes": 9_000},
                {"path": "old/large.pdf", "action": "trash", "side": "target", "bytes": 9_000_000},
            ],
        }]}),
        ["sync", "conflicts", ..] => json!([{
            "id": 7, "path": "2026/IMG_2041.jpg", "raised_ms": NOW.ms - 5 * MINUTE,
            "hub": {"size": 2_100_000, "modified_ms": NOW.ms - 9 * MINUTE},
            "target": {"size": 2_200_000, "modified_ms": NOW.ms - 8 * MINUTE},
        }]),
        ["ls", ..] => json!({"entries": [
            {"name": "Pictures", "kind": "folder"},
            {"name": "notes.txt", "kind": "file"},
            {"name": "写真", "kind": "folder"},
        ]}),
        _ => json!({}),
    }
}

/// Gives every command its answer until there are none left. The commands
/// that the daemon was given.
fn settle(app: &mut App) -> Vec<String> {
    let mut given = Vec::new();
    loop {
        let todo = app.take();
        if todo.is_empty() {
            return given;
        }
        for todo in todo {
            if let Do::Call(id, args) = todo {
                given.push(args.join(" "));
                let answer = Answer {
                    status: Some(0),
                    out: daemon(&args).to_string(),
                    err: String::new(),
                };
                app.news(News::Done(id, answer));
            }
        }
    }
}

fn info() -> DaemonInfo {
    DaemonInfo {
        version: "0.13.0".to_owned(),
        protocol: 1,
        pid: 4711,
        started_ms: NOW.ms - 90 * MINUTE,
        started_by: "person".to_owned(),
        data_dir: "/home/sam/.local/share/ferry".to_owned(),
        secrets: "file".to_owned(),
    }
}

fn app(look: Look) -> App {
    let mut app = App::new(look, NOW);
    app.news(News::Link(Link::Up(Box::new(info()))));
    app.news(News::State(state()));
    settle(&mut app);
    app
}

fn press(app: &mut App, keys: &str) -> Vec<String> {
    let mut given = Vec::new();
    for letter in keys.chars() {
        let code = match letter {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            '\t' => KeyCode::Tab,
            letter => KeyCode::Char(letter),
        };
        app.key(code.into());
        given.extend(settle(app));
    }
    given
}

fn ctrl(app: &mut App, letter: char) -> Vec<Do> {
    app.key(KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL));
    app.take()
}

fn terminal(app: &mut App, columns: u16, rows: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(columns, rows)).unwrap();
    terminal.draw(|frame| ferry_tui::draw(app, frame)).unwrap();
    terminal
}

fn text(app: &mut App, columns: u16, rows: u16) -> String {
    let terminal = terminal(app, columns, rows);
    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..rows {
        let mut line = String::new();
        let mut skip = 0;
        for x in 0..columns {
            let symbol = buffer[(x, y)].symbol();
            // A wide letter takes the cell after it too.
            if skip == 0 {
                line.push_str(symbol);
                skip = ferry_tui::words::width(symbol).max(1);
            }
            skip -= 1;
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

/// Compares with the picture that is kept.
fn picture(name: &str, app: &mut App) {
    for (columns, rows) in [(80, 24), (200, 60)] {
        let drawn = text(app, columns, rows);
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/pictures/{name}-{columns}x{rows}.txt"));
        if std::env::var("FERRY_PICTURES").is_ok_and(|value| value == "write") {
            std::fs::write(&file, &drawn).unwrap();
        }
        let kept = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(
            kept == drawn,
            "{} is different now. If that was meant: FERRY_PICTURES=write\n{drawn}",
            file.display()
        );
    }
}

#[test]
fn every_tab_has_its_picture() {
    let mut app = app(PLAIN);
    picture("syncs", &mut app);
    for (key, name) in [
        ("2", "connections"),
        ("3", "vaults"),
        ("4", "repositories"),
        ("5", "activity"),
        ("6", "settings"),
    ] {
        press(&mut app, key);
        picture(name, &mut app);
    }
}

#[test]
fn every_page_has_its_picture() {
    for (keys, name) in [
        ("\n", "preview"),
        ("j\n", "conflicts"),
        ("h\n", "files"),
        ("N", "new-sync"),
        ("N\t\n", "places"),
        ("N\t\n\n", "picker"),
        ("2N", "new-connection"),
        ("2D", "remove"),
        (":tras", "commands"),
        ("?", "keys"),
        ("W", "why"),
    ] {
        let mut app = app(PLAIN);
        press(&mut app, keys);
        picture(name, &mut app);
    }
}

#[test]
fn a_new_computer_and_no_daemon_have_their_pictures() {
    let mut app = App::new(PLAIN, NOW);
    app.news(News::Link(Link::Up(Box::new(info()))));
    app.news(News::State(State::default()));
    for todo in app.take() {
        if let Do::Call(id, args) = todo {
            let out = if args[1] == "show" {
                json!([])
            } else {
                daemon(&args)
            };
            let answer = Answer {
                status: Some(0),
                out: out.to_string(),
                err: String::new(),
            };
            app.news(News::Done(id, answer));
        }
    }
    settle(&mut app);
    picture("welcome", &mut app);

    let mut app = App::new(PLAIN, NOW);
    app.news(News::Link(Link::Down));
    picture("no-daemon", &mut app);
    // Enter starts it, once.
    app.key(KeyCode::Enter.into());
    app.key(KeyCode::Enter.into());
    assert!(matches!(app.take()[..], [Do::StartDaemon]));
}

#[test]
fn without_colours_and_without_unicode_all_is_still_said() {
    let bare = Look {
        colour: false,
        unicode: false,
    };
    for tab in Tab::ALL {
        let mut app = app(bare);
        app.tab = tab;
        app.tick(NOW);
        settle(&mut app);
        let drawn = text(&mut app, 80, 24);
        assert!(drawn.is_ascii(), "{drawn}");
        let terminal = terminal(&mut app, 80, 24);
        let coloured = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .any(|cell| cell.fg != Color::Reset || cell.bg != Color::Reset);
        assert!(!coloured);
    }
    // With colours the letters are the same.
    let mut plain = app(PLAIN);
    let mut coloured = app(Look {
        colour: true,
        unicode: true,
    });
    assert_eq!(text(&mut plain, 80, 24), text(&mut coloured, 80, 24));
}

#[test]
fn no_size_of_the_terminal_breaks_it() {
    for keys in ["", "N", ":", "?", "\n", "2D", "6", "W"] {
        let mut app = app(PLAIN);
        press(&mut app, keys);
        for columns in [1, 10, 30, 41, 66, 67, 132] {
            for rows in [1, 7, 8, 9, 12, 25] {
                let _ = terminal(&mut app, columns, rows);
            }
        }
    }
}

#[test]
fn approval_is_given_on_the_preview_only() {
    let mut app = app(PLAIN);
    // What needs somebody is on top, and Enter shows what it wants to do.
    assert_eq!(app.chosen().unwrap(), "Papers, encrypted");
    press(&mut app, "\n");
    let given = press(&mut app, "a");
    assert_eq!(given[0], "sync approve Papers, encrypted");
    assert!(app.pages.is_empty());
    // And not on it nothing is run.
    press(&mut app, "\n");
    let given = press(&mut app, "D");
    assert!(given.is_empty(), "{given:?}");
}

#[test]
fn n_goes_from_one_need_to_the_next() {
    let mut app = app(PLAIN);
    press(&mut app, "3n");
    assert_eq!(app.tab, Tab::Syncs);
    assert_eq!(app.chosen().unwrap(), "Papers, encrypted");
    press(&mut app, "n");
    assert_eq!(app.chosen().unwrap(), "Photos");
    press(&mut app, "n");
    assert_eq!(app.chosen().unwrap(), "Papers, encrypted");
}

/// The first sync with this need, which its screen answers.
fn needing(kind: &str, command: &[&str]) -> App {
    let mut app = app(PLAIN);
    let mut sync = sync(1, "Photos", "idle");
    let mut need = need(kind, "Somebody is needed.");
    need.command = command.iter().map(|&word| word.to_owned()).collect();
    sync.needs = vec![need];
    let mut state = state();
    state.syncs = [(1, sync)].into();
    app.news(News::State(state));
    settle(&mut app);
    app
}

#[test]
fn another_way_to_the_files_is_asked_about_and_then_taken() {
    let mut app = needing("other_way", &["connection", "files", "Pi"]);
    assert!(press(&mut app, "\n").is_empty(), "nothing before a yes");
    assert!(text(&mut app, 80, 24).contains("Pi no longer gives its files"));
    assert!(press(&mut app, "\u{1b}").is_empty(), "a no changes nothing");
    press(&mut app, "\n");
    let given = press(&mut app, "y");
    assert_eq!(given[0], "connection files --json --other-way -- Pi");
}

#[test]
fn a_folder_that_came_with_a_backup_is_picked_where_it_is_missed() {
    let mut app = needing("folder", &["location", "pick", "Pictures", "FOLDER"]);
    press(&mut app, "\n");
    press(&mut app, "~/Pictures");
    assert!(text(&mut app, 80, 24).contains("Where is Pictures?"));
    let Some(Do::Call(_, args)) = ctrl(&mut app, 's').pop() else {
        panic!("the form gives no command");
    };
    assert_eq!(args[..4], ["location", "pick", "Pictures", "~/Pictures"]);
}

#[test]
fn a_form_is_checked_while_it_is_typed_in_and_does_its_command() {
    let mut app = app(PLAIN);
    press(&mut app, "N");
    press(&mut app, "Pics\t~/Pictures\tNAS:photos");
    let drawn = text(&mut app, 80, 24);
    assert!(
        drawn.contains("ferry config set --new sync Pics folders=~/Pictures,NAS:photos"),
        "{drawn}"
    );
    assert!(!drawn.contains("folders = ["), "{drawn}");
    assert!(ctrl(&mut app, 'l').is_empty());
    assert!(text(&mut app, 80, 24).contains("folders = ["));
    let todo = ctrl(&mut app, 's');
    let Some(Do::Call(id, args)) = todo.into_iter().next() else {
        panic!("the form gives no command");
    };
    assert_eq!(
        args,
        [
            "config",
            "set",
            "--new",
            "sync",
            "Pics",
            "folders=~/Pictures,NAS:photos",
            "mode=two-way",
            "--json"
        ]
    );
    // What the daemon says against it is said in the form, which stays.
    app.news(News::Done(
        id,
        Answer {
            status: Some(1),
            out: String::new(),
            err: r#"{"error":{"message":"There is no connection NAS."}}"#.to_owned(),
        },
    ));
    assert!(text(&mut app, 80, 24).contains("There is no connection NAS."));
}

#[test]
fn a_new_connection_is_trusted_signed_in_and_tried() {
    let mut app = app(PLAIN);
    press(&mut app, "2N");
    // One further: a computer over SSH.
    app.key(KeyCode::Right.into());
    press(&mut app, "\tPi\tpi.local");
    let Some(Do::Call(id, _)) = ctrl(&mut app, 's').pop() else {
        panic!("the form gives no command");
    };
    let done = |status, err: &str| Answer {
        status: Some(status),
        out: "{}".to_owned(),
        err: err.to_owned(),
    };
    app.news(News::Done(id, done(0, "")));
    let call = |app: &mut App, first: &str| {
        let todo = app.take();
        todo.into_iter()
            .find_map(|todo| match todo {
                Do::Call(id, args) if args.join(" ").starts_with(first) => Some((id, args)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {first}"))
    };
    let (id, _) = call(&mut app, "connection trust");
    app.news(News::Done(
        id,
        done(1, "ferry: the computer shows SHA256:abc123. [ssh.host_key]"),
    ));
    assert!(text(&mut app, 80, 24).contains("SHA256:abc123"));
    app.key(KeyCode::Char('y').into());
    let (id, args) = call(&mut app, "connection trust");
    assert_eq!(args[4..], ["SHA256:abc123", "--", "Pi"]);
    app.news(News::Done(id, done(0, "")));
    let (id, _) = call(&mut app, "secrets ask");
    let (answer, mut answered) = oneshot::channel();
    app.news(News::Ask(id, "Password of Pi: ".to_owned(), answer));
    app.paste("correct horse\n");
    // Nothing of it is ever drawn.
    assert!(!text(&mut app, 80, 24).contains("correct"));
    app.key(KeyCode::Enter.into());
    let typed = answered.try_recv().unwrap();
    assert!(!format!("{typed:?}").contains("correct"));
    app.news(News::Done(id, done(0, "")));
    call(&mut app, "connection test");
}

#[test]
fn removing_a_connection_takes_what_uses_it_along() {
    let mut app = app(PLAIN);
    press(&mut app, "2D");
    let given = press(&mut app, "y");
    let removed: Vec<&str> = given
        .iter()
        .filter(|command| command.contains(" remove "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        removed,
        [
            "sync remove Photos",
            "sync remove Papers, encrypted",
            "vault remove Private",
            "connection remove NAS"
        ]
    );
}

#[test]
fn every_key_of_a_tab_does_one_thing() {
    for tab in Tab::ALL {
        let mut app = app(PLAIN);
        app.tab = tab;
        app.tick(NOW);
        settle(&mut app);
        let mut keys: Vec<&str> = app
            .actions()
            .iter()
            .map(|entry| entry.key)
            .filter(|key| !key.is_empty())
            .collect();
        let all = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all, "{tab:?}");
        // And none of them is one that moves.
        assert!(
            !keys
                .iter()
                .any(|key| ["j", "k", "g", "G", "n", "/", ":"].contains(key))
        );
    }
}

#[test]
fn ctrl_c_stops_what_is_waited_for_and_otherwise_leaves() {
    let mut app = app(PLAIN);
    press(&mut app, "2");
    app.key(KeyCode::Char('t').into());
    app.take();
    assert!(matches!(ctrl(&mut app, 'c')[..], [Do::Stop(_)]));
    app.key(KeyCode::Esc.into());
    assert!(matches!(ctrl(&mut app, 'c')[..], [Do::Quit]));
}

#[test]
fn what_waits_in_the_setup_file_is_shown_and_can_be_changed() {
    let mut app = app(PLAIN);
    press(&mut app, "1");
    // Asked for again, and now something waits.
    app.tick(Now {
        ms: NOW.ms + 60_000,
        ..NOW
    });
    for todo in app.take() {
        if let Do::Call(id, args) = todo {
            let out = if args[1] == "check" {
                json!({
                    "right": true, "used": true, "mistakes": [], "problem": null, "would": [],
                    "waits": [{"kind": "sync", "name": "Films", "line": 9,
                               "why": "there is no folder ~/Films here"}],
                })
            } else {
                daemon(&args)
            };
            let answer = Answer {
                status: Some(0),
                out: out.to_string(),
                err: String::new(),
            };
            app.news(News::Done(id, answer));
        }
    }
    assert_eq!(app.listed()[0], "Films");
    press(&mut app, "g");
    let drawn = text(&mut app, 80, 24);
    assert!(drawn.contains("there is no folder ~/Films here"), "{drawn}");
    // A disk that is away needs nobody, and the others still do.
    assert!(drawn.contains("2 need you: "), "{drawn}");
    assert!(!drawn.contains("need you: Films"), "{drawn}");
    app.key(KeyCode::Char('e').into());
    assert!(text(&mut app, 80, 24).contains("Edit Films"));
}

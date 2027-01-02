//! Ferry's terminal screen: a view of the daemon (ARCHITECTURE §15.5, SPEC
//! §28.9).
//!
//! It learns how the syncs are from the daemon, and does everything by
//! giving it the same commands that a person types. Closing it stops
//! nothing.
//!
//! [`app`] holds what is shown and what the keys do, [`view`] draws it,
//! [`link`] talks to the daemon, and [`open`] is the terminal.

pub mod app;
pub mod form;
pub mod link;
pub mod look;
mod view;
pub mod words;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyEventKind,
};
use crossterm::execute;
use futures_util::StreamExt;
use tokio::sync::{mpsc, oneshot};

use crate::app::{App, Do};
use crate::link::{Host, News};
use crate::look::Look;
use crate::words::Now;
pub use view::draw;

/// How often the clock on the screen goes on.
const TICK: Duration = Duration::from_millis(500);

/// Shows the screen until somebody leaves it.
///
/// # Errors
///
/// When the terminal cannot be used.
pub async fn open(host: Arc<dyn Host>) -> io::Result<()> {
    // Also puts the terminal right again when something panics.
    let mut terminal = ratatui::try_init()?;
    let _ = execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste);
    let ended = run(&host, &mut terminal).await;
    let _ = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::try_restore()?;
    ended
}

fn now(host: &Arc<dyn Host>) -> Now {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    Now {
        ms: i64::try_from(since.unwrap_or_default().as_millis()).unwrap_or(i64::MAX),
        offset_minutes: host.offset_minutes(),
    }
}

async fn run(host: &Arc<dyn Host>, terminal: &mut ratatui::DefaultTerminal) -> io::Result<()> {
    let mut app = App::new(Look::of(|name| std::env::var(name).ok()), now(host));
    let (tell, mut news) = mpsc::unbounded_channel();
    let watching = tokio::spawn(link::watch(Arc::clone(host), tell.clone()));
    let mut keys = EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    let mut stops: BTreeMap<u64, oneshot::Sender<()>> = BTreeMap::new();
    let mut ended = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut gone = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?;
    // A key while the screen is there. What a Ctrl-C stops while another
    // program has the terminal is that program alone.
    let _interrupts = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    loop {
        terminal.draw(|frame| draw(&mut app, frame))?;
        tokio::select! {
            event = keys.next() => match event {
                Some(Ok(event)) => heard(&mut app, event),
                // The terminal is gone.
                Some(Err(error)) => return Err(error),
                None => break,
            },
            Some(first) = news.recv() => {
                app.news(first);
                // All that is there already, and then one picture of it.
                while let Ok(more) = news.try_recv() {
                    app.news(more);
                }
            }
            _ = tick.tick() => app.tick(now(host)),
            _ = ended.recv() => break,
            _ = gone.recv() => break,
        }
        stops.retain(|_, stop| !stop.is_closed());
        for todo in app.take() {
            match todo {
                Do::Call(id, args) => {
                    let (stop, stopped) = oneshot::channel();
                    stops.insert(id, stop);
                    tokio::spawn(link::call(
                        Arc::clone(host),
                        id,
                        args,
                        stopped,
                        tell.clone(),
                    ));
                }
                Do::Stop(id) => {
                    if let Some(stop) = stops.remove(&id) {
                        let _ = stop.send(());
                    }
                }
                Do::Copy(text) => copy(&text)?,
                Do::Edit(file) => {
                    // The keys belong to the editor meanwhile.
                    drop(keys);
                    edit(terminal, &file, &mut app).await?;
                    keys = EventStream::new();
                }
                Do::InTerminal(args) => {
                    drop(keys);
                    let words = host.program(&args);
                    let wrong = away(terminal, async {
                        let ended = program(&words).await;
                        let _ = io::stdout().write_all(b"\nEnter goes back to the screen.\n");
                        let _ = tokio::task::spawn_blocking(|| {
                            io::stdin().read_line(&mut String::new())
                        })
                        .await;
                        ended
                    })
                    .await?;
                    app.edited(wrong.err().map(|error| error.to_string()));
                    keys = EventStream::new();
                }
                Do::StartDaemon => {
                    let (host, tell) = (Arc::clone(host), tell.clone());
                    tokio::spawn(async move {
                        if let Err(why) = host.start_daemon().await {
                            let _ = tell.send(News::NotStarted(why));
                        }
                    });
                }
                Do::Quit => {
                    watching.abort();
                    return Ok(());
                }
            }
        }
    }
    watching.abort();
    Ok(())
}

fn heard(app: &mut App, event: Event) {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
        Event::Mouse(mouse) => app.mouse(mouse),
        Event::Paste(text) => app.paste(&text),
        _ => {}
    }
}

/// Puts a text on the clipboard of the terminal, which is the person's own
/// also when this runs on another computer (OSC 52).
fn copy(text: &str) -> io::Result<()> {
    let text = data_encoding::BASE64.encode(text.as_bytes());
    let mut out = io::stdout();
    write!(out, "\u{1b}]52;c;{text}\u{7}")?;
    out.flush()
}

/// Opens a file in the editor that the person has named, in this terminal.
async fn edit(
    terminal: &mut ratatui::DefaultTerminal,
    file: &str,
    app: &mut App,
) -> io::Result<()> {
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|name| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| "vi".to_owned());
    // It may bring arguments along: `code --wait`.
    let words = words::split_line(&editor).unwrap_or_else(|| vec![editor.clone()]);
    let ended = away(terminal, program(&[words, vec![file.to_owned()]].concat())).await?;
    app.edited(ended.err().map(|error| format!("{editor}: {error}")));
    Ok(())
}

/// Runs a program in this terminal until it ends.
async fn program(words: &[String]) -> io::Result<()> {
    let Some((program, args)) = words.split_first() else {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    };
    tokio::process::Command::new(program)
        .args(args)
        .status()
        .await
        .map(drop)
}

/// Gives the terminal to something else, and draws the screen again after.
async fn away<T>(
    terminal: &mut ratatui::DefaultTerminal,
    what: impl Future<Output = T>,
) -> io::Result<T> {
    let _ = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::try_restore()?;
    let result = what.await;
    // All of it is new, so the next picture is drawn whole.
    *terminal = ratatui::try_init()?;
    let _ = execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste);
    Ok(result)
}

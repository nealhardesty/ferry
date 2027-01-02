//! The way to the daemon (ARCHITECTURE §15.3): its state as it changes, and
//! commands given to it. Nothing else of Ferry can be reached from here.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use ferry_wire::{
    Bytes, CallRequest, ConnectError, DaemonInfo, FromDaemon, Hidden, State, ToDaemon, frame,
};
use tokio::sync::{mpsc, oneshot};

/// What the screen needs of the program it is in.
pub trait Host: Send + Sync {
    /// This build, as the daemon is told it.
    fn version(&self) -> String;
    /// Where a daemon listens, if one does.
    fn socket(&self) -> Option<PathBuf>;
    /// A command line as the daemon wants it: with the folder and the
    /// variables it was typed with.
    fn request(&self, args: &[String]) -> CallRequest;
    /// The program and its arguments that give this command line in a
    /// terminal.
    fn program(&self, args: &[String]) -> Vec<String>;
    /// Starts a daemon of this version, in place of one that runs. The
    /// error is in words.
    fn start_daemon(&self) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>>;
    /// Opens an address in the browser. Whether one was started.
    fn open(&self, address: &str) -> bool;
    /// Minutes east of UTC.
    fn offset_minutes(&self) -> i32;
}

/// Whether there is a daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Not known yet.
    Looking,
    /// It answers.
    Up(Box<DaemonInfo>),
    /// None runs.
    Down,
    /// It is another version: which.
    Other(String),
    /// It will not talk: why.
    Refused(String),
}

/// What comes from the daemon, and from commands given to it.
#[derive(Debug)]
pub enum News {
    /// The link changed.
    Link(Link),
    /// How every sync is.
    State(State),
    /// A command ended.
    Done(u64, Answer),
    /// A command says how far it is.
    Progress(u64, String),
    /// A command asks for a secret. Dropping the sender says that nobody
    /// answers.
    Ask(u64, String, oneshot::Sender<Hidden>),
    /// The daemon that was asked for did not start: why.
    NotStarted(String),
}

/// How a command ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// Its exit status. `None`: the daemon went away meanwhile.
    pub status: Option<u8>,
    /// What it printed.
    pub out: String,
    /// What it said beside that.
    pub err: String,
}

/// How long until somebody who is not there is looked for again.
const AGAIN: Duration = Duration::from_millis(700);

/// The most that is kept of what a command prints.
const MOST: usize = 16 * 1024 * 1024;

/// Follows the daemon's state for ever, whether it comes or goes.
pub async fn watch(host: Arc<dyn Host>, news: mpsc::UnboundedSender<News>) {
    loop {
        let link = match host.socket() {
            None => Link::Down,
            Some(socket) => match ferry_wire::connect(&socket, &host.version()).await {
                Ok((info, connection)) => {
                    if news.send(News::Link(Link::Up(Box::new(info)))).is_err() {
                        return;
                    }
                    if let Ok(mut watching) = connection.watch().await {
                        while let Ok(Some(state)) = watching.next().await {
                            if news.send(News::State(state.clone())).is_err() {
                                return;
                            }
                        }
                    }
                    Link::Down
                }
                Err(ConnectError::OtherVersion(other)) => Link::Other(other.0.version.clone()),
                Err(ConnectError::Nobody(_)) => Link::Down,
                Err(error) => Link::Refused(error.to_string()),
            },
        };
        if news.send(News::Link(link)).is_err() {
            return;
        }
        tokio::time::sleep(AGAIN).await;
    }
}

/// Gives a command to the daemon and reports how it goes. Dropping `stop`'s
/// sender lets it go on; sending through it is Ctrl-C.
pub async fn call(
    host: Arc<dyn Host>,
    id: u64,
    args: Vec<String>,
    stop: oneshot::Receiver<()>,
    news: mpsc::UnboundedSender<News>,
) {
    let answer = carry_out(&host, id, &args, stop, &news)
        .await
        .unwrap_or_else(|why| Answer {
            err: why,
            ..Answer::default()
        });
    let _ = news.send(News::Done(id, answer));
}

const GONE: &str = "the daemon went away before the command had ended";

async fn carry_out(
    host: &Arc<dyn Host>,
    id: u64,
    args: &[String],
    mut stop: oneshot::Receiver<()>,
    news: &mpsc::UnboundedSender<News>,
) -> Result<Answer, String> {
    let socket = host.socket().ok_or("no daemon is running")?;
    let (_, connection) = ferry_wire::connect(&socket, &host.version())
        .await
        .map_err(|error| error.to_string())?;
    let (mut from, mut to) = connection.split();
    // Everything that is said goes through here, so that no message is cut
    // in two by another.
    let (say, mut said) = mpsc::unbounded_channel();
    let _ = say.send(ToDaemon::Run(host.request(args)));
    let (heard, mut hear) = mpsc::channel(16);
    let reading = tokio::spawn(async move {
        while let Ok(Some(message)) = frame::read::<_, FromDaemon>(&mut from).await {
            if heard.send(message).await.is_err() {
                break;
            }
        }
    });
    let writing = tokio::spawn(async move {
        while let Some(message) = said.recv().await {
            if frame::write(&mut to, &message).await.is_err() {
                break;
            }
        }
        to
    });
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut may_stop = true;
    let status = loop {
        let message = tokio::select! {
            message = hear.recv() => message,
            told = &mut stop, if may_stop => {
                may_stop = false;
                if told.is_ok() {
                    let _ = say.send(ToDaemon::Stop);
                }
                continue;
            }
        };
        match message {
            Some(FromDaemon::Started) => {}
            Some(FromDaemon::Out { bytes }) => keep(&mut out, &bytes),
            Some(FromDaemon::Err { bytes }) => {
                // A line that replaces itself is progress, and no message.
                let text = String::from_utf8_lossy(&bytes.0);
                match text.strip_prefix("\r\u{1b}[2K") {
                    Some(line) if !line.is_empty() => {
                        let _ = news.send(News::Progress(id, line.to_owned()));
                    }
                    Some(_) => {}
                    None => keep(&mut err, &bytes),
                }
            }
            // The screen has no standard input to give.
            Some(FromDaemon::Want { .. }) => {
                let _ = say.send(ToDaemon::Input {
                    bytes: Bytes::default(),
                    failed: None,
                });
            }
            Some(FromDaemon::Ask { question }) => {
                let (answer, answered) = oneshot::channel();
                let _ = news.send(News::Ask(id, question, answer));
                let say = say.clone();
                tokio::spawn(async move {
                    let answer = match answered.await {
                        Ok(text) => ToDaemon::Answer {
                            text: Some(text),
                            failed: None,
                        },
                        Err(_) => ToDaemon::Answer {
                            text: None,
                            failed: Some("nothing was typed".to_owned()),
                        },
                    };
                    let _ = say.send(answer);
                });
            }
            Some(FromDaemon::Open { address }) => {
                let _ = say.send(ToDaemon::Opened {
                    ok: host.open(&address),
                });
            }
            Some(FromDaemon::Exit { status }) => break Some(status),
            Some(FromDaemon::Refused { why, .. }) => return Err(why),
            Some(_) | None => {
                keep(&mut err, &Bytes::from(GONE.as_bytes()));
                break None;
            }
        }
    };
    reading.abort();
    drop(say);
    drop(writing);
    Ok(Answer {
        status,
        out: String::from_utf8_lossy(&out).into_owned(),
        err: String::from_utf8_lossy(&err).into_owned(),
    })
}

fn keep(all: &mut Vec<u8>, more: &Bytes) {
    let room = MOST.saturating_sub(all.len());
    all.extend_from_slice(&more.0[..more.0.len().min(room)]);
}

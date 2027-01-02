//! A command carried out by the daemon, seen from the terminal that gave it
//! (ARCHITECTURE §15.3): its output is written here, its questions are
//! asked here, and its exit status is this process's.

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferry_ffi::BuildInfo;
use ferry_wire::frame;
use ferry_wire::{
    Bytes, CallRequest, ConnectError, Connection, DaemonInfo, FromDaemon, Hidden, ToDaemon,
};
use tokio::sync::mpsc;

use crate::caller::{OTHER_VARIABLES, open_browser, read_input, write_err, write_out};
use crate::prompt;

/// How a command given to the daemon came out.
pub(crate) enum Outcome {
    /// It ended, with this status.
    Ended(u8),
    /// The daemon went away before it began: nothing was done, and it can
    /// be given again.
    NotBegun,
    /// The daemon would not begin it, and says why.
    Refused(String),
    /// The daemon went away while it ran.
    Lost,
}

/// Connects to the daemon at `socket`.
pub(crate) async fn connect(socket: &Path) -> Result<(DaemonInfo, Connection), ConnectError> {
    ferry_wire::connect(socket, &BuildInfo::current().summary()).await
}

/// The command as it was typed here.
pub(crate) fn request(args: &[String]) -> CallRequest {
    let variables: BTreeMap<String, Hidden> = std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            (name.starts_with("FERRY_") || OTHER_VARIABLES.contains(&name.as_str()))
                .then(|| (name, Hidden::from(value.to_string_lossy().into_owned())))
        })
        .collect();
    CallRequest {
        args: args.to_vec(),
        folder: std::env::current_dir()
            .ok()
            .and_then(|folder| folder.into_os_string().into_string().ok()),
        terminal: std::io::stderr().is_terminal(),
        variables,
    }
}

/// Sends messages in order, whoever they come from.
type Sender = mpsc::UnboundedSender<ToDaemon>;

/// Ctrl-C is passed on, so that the command winds down in the daemon. A
/// second one does not wait for that.
async fn pass_on_interrupts(to: Sender, asking: Arc<AtomicBool>) {
    let mut before = false;
    while tokio::signal::ctrl_c().await.is_ok() {
        prompt::restore_terminal();
        let _ = to.send(ToDaemon::Stop);
        if before || asking.load(Ordering::SeqCst) {
            // Long enough for the message to go; closing the connection
            // would stop the command as well.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            std::process::exit(130);
        }
        before = true;
    }
}

/// Answers a question on a thread of its own, so that output and Ctrl-C go
/// on meanwhile.
fn answer(
    to: &Sender,
    asking: &Arc<AtomicBool>,
    answer: impl FnOnce() -> ToDaemon + Send + 'static,
) {
    let (to, asking) = (to.clone(), Arc::clone(asking));
    std::thread::spawn(move || {
        asking.store(true, Ordering::SeqCst);
        let answer = answer();
        asking.store(false, Ordering::SeqCst);
        // An error means that the command has ended.
        let _ = to.send(answer);
    });
}

fn input(most: u32) -> ToDaemon {
    match read_input(
        usize::try_from(most)
            .unwrap_or(usize::MAX)
            .min(frame::PIECE),
    ) {
        Ok(bytes) => ToDaemon::Input {
            bytes: Bytes(bytes),
            failed: None,
        },
        Err(error) => ToDaemon::Input {
            bytes: Bytes::default(),
            failed: Some(error.to_string()),
        },
    }
}

fn secret(question: &str) -> ToDaemon {
    match prompt::from_terminal(question) {
        Ok(text) => ToDaemon::Answer {
            text: Some(Hidden::from(text.as_str().to_owned())),
            failed: None,
        },
        Err(why) => ToDaemon::Answer {
            text: None,
            failed: Some(why),
        },
    }
}

/// Gives the command line `args` to the daemon and is its terminal until it
/// ends.
pub(crate) async fn run(connection: Connection, args: &[String]) -> Outcome {
    let (mut from, mut writer) = connection.split();
    let (to, mut queue) = mpsc::unbounded_channel();
    let writing = tokio::spawn(async move {
        while let Some(message) = queue.recv().await {
            if frame::write(&mut writer, &message).await.is_err() {
                break;
            }
        }
        // Kept until the command has ended: closing it says that nobody is
        // there any more.
        writer
    });
    let _ = to.send(ToDaemon::Run(request(args)));
    let asking = Arc::new(AtomicBool::new(false));
    let interrupts = tokio::spawn(pass_on_interrupts(to.clone(), Arc::clone(&asking)));
    let mut begun = false;
    let outcome = loop {
        match frame::read(&mut from).await {
            Ok(Some(message)) => match message {
                FromDaemon::Started => begun = true,
                FromDaemon::Out { bytes } => write_out(&bytes.0),
                FromDaemon::Err { bytes } => write_err(&bytes.0),
                FromDaemon::Want { most } => answer(&to, &asking, move || input(most)),
                FromDaemon::Ask { question } => answer(&to, &asking, move || secret(&question)),
                FromDaemon::Open { address } => answer(&to, &asking, move || ToDaemon::Opened {
                    ok: open_browser(&address),
                }),
                FromDaemon::Exit { status } => break Outcome::Ended(status),
                FromDaemon::Refused { stopping: true, .. } if !begun => break Outcome::NotBegun,
                FromDaemon::Refused { why, .. } if !begun => break Outcome::Refused(why),
                _ => break Outcome::Lost,
            },
            Ok(None) | Err(_) if !begun => break Outcome::NotBegun,
            Ok(None) | Err(_) => break Outcome::Lost,
        }
    };
    interrupts.abort();
    drop(to);
    drop(writing);
    outcome
}

//! The daemon's end of the socket (ARCHITECTURE §15.3).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ferry_ffi::Core;
use ferry_wire::frame::{self, WireError};
use ferry_wire::socket::{Listener, this_user};
use ferry_wire::{Bytes, CallRequest, DaemonInfo, FromDaemon, PROTOCOL, State, ToDaemon};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::call::{Call, Caller};
use crate::folders::Known;
use crate::outbox::Outbox;
use crate::state::Keeper;

/// How long a connection has to say what it wants.
const FIRST_WORDS: Duration = Duration::from_secs(10);

/// How long a reader that does not read holds the daemon up once it stops.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// The most commands at once. The next ones wait for their turn.
const AT_ONCE: usize = 64;

/// The stack of a command's thread: what the main thread of a program has,
/// because that is where the same command runs without a daemon.
const STACK: usize = 8 << 20;

/// What carries out a command: the tool.
pub trait Commands: Send + Sync + 'static {
    /// Carries out a command and returns its exit status. Called on a
    /// thread of its own, which it may block.
    fn run(&self, call: Arc<Call>) -> u8;

    /// The command's name, for the log: `sync run`. Never an argument,
    /// which may be somebody's name for something.
    fn name(&self, args: &[String]) -> String;

    /// Where secrets are kept now: `ferry secrets move` changes it.
    fn secrets(&self) -> String;
}

/// The server, listening and not yet serving.
pub struct Server {
    listener: Listener,
    shared: Arc<Shared>,
}

struct Shared {
    info: DaemonInfo,
    core: Arc<Core>,
    commands: Arc<dyn Commands>,
    state: Arc<Keeper>,
    turns: Semaphore,
    stop: CancellationToken,
}

impl Server {
    /// Listens at `socket` for this user. Hold the lock on the data folder
    /// before calling this. `known` is how the folders are kept an eye on.
    ///
    /// # Errors
    ///
    /// When the socket cannot be made, or the core has stopped.
    pub fn new(
        socket: &Path,
        info: DaemonInfo,
        core: Arc<Core>,
        commands: Arc<dyn Commands>,
        known: &Known,
    ) -> std::io::Result<Self> {
        let _inside = ferry_ffi::runtime::handle()
            .map_err(std::io::Error::other)?
            .enter();
        Ok(Self {
            listener: Listener::bind(socket, this_user())?,
            shared: Arc::new(Shared {
                info,
                state: Keeper::start(&core, known).map_err(std::io::Error::other)?,
                core,
                commands,
                turns: Semaphore::new(AT_ONCE),
                stop: CancellationToken::new(),
            }),
        })
    }

    /// Cancel it to stop the daemon.
    #[must_use]
    pub fn stop_token(&self) -> CancellationToken {
        self.shared.stop.clone()
    }

    /// Serves until it is told to stop, then until every command has ended
    /// or `patience` is over. Returns whether they all ended. The socket is
    /// gone when this returns; the core still runs.
    pub async fn serve(self, patience: Duration) -> bool {
        let Self { listener, shared } = self;
        let connections = TaskTracker::new();
        loop {
            let accepted = tokio::select! {
                biased;
                () = shared.stop.cancelled() => break,
                accepted = listener.accept() => accepted,
            };
            match accepted {
                Ok(Some(stream)) => {
                    connections.spawn(serve(Arc::clone(&shared), stream));
                }
                Ok(None) => shared.log("a connection of another user was turned away"),
                // Out of descriptors, most likely: it passes.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
        drop(listener);
        connections.close();
        tokio::time::timeout(patience, connections.wait())
            .await
            .is_ok()
    }
}

impl Shared {
    fn log(&self, line: &str) {
        self.core.log_note("daemon".to_owned(), line.to_owned());
    }
}

async fn say(to: &mut OwnedWriteHalf, message: &FromDaemon) -> Result<(), WireError> {
    frame::write(to, message).await
}

/// The refusal of a daemon that is stopping: nothing was started, and the
/// one who asked tries again.
fn stopping() -> FromDaemon {
    FromDaemon::Refused {
        why: "the daemon is stopping".to_owned(),
        stopping: true,
    }
}

/// One connection, from hello to its end.
async fn serve(shared: Arc<Shared>, stream: UnixStream) {
    let (from, mut to) = stream.into_split();
    let error = match converse(&shared, from, &mut to).await {
        Ok(None) => return,
        Ok(Some(mut from)) => {
            // Kept whole until the process ends, which closes it: that is
            // how whoever told the daemon to stop knows that it is gone.
            // Not one of the connections that stopping waits for.
            tokio::spawn(async move {
                let _: Result<Option<ToDaemon>, _> = frame::read(&mut from).await;
                drop(to);
            });
            return;
        }
        Err(error) => error,
    };
    if matches!(error, WireError::Size(_) | WireError::Unknown) {
        // The error quotes nothing of what was sent.
        shared.log(&format!("a connection was closed: {error}"));
        let refused = FromDaemon::Refused {
            why: error.to_string(),
            stopping: false,
        };
        let _ = tokio::time::timeout(LAST_WORDS, say(&mut to, &refused)).await;
    }
}

/// The next message, if it comes soon and the daemon does not stop first.
async fn soon(shared: &Shared, from: &mut OwnedReadHalf) -> Result<Option<ToDaemon>, WireError> {
    tokio::select! {
        biased;
        () = shared.stop.cancelled() => Ok(None),
        read = tokio::time::timeout(FIRST_WORDS, frame::read(from)) => read.unwrap_or(Ok(None)),
    }
}

/// Returns the connection's other half when it told the daemon to stop, and
/// waits for that.
async fn converse(
    shared: &Arc<Shared>,
    mut from: OwnedReadHalf,
    to: &mut OwnedWriteHalf,
) -> Result<Option<OwnedReadHalf>, WireError> {
    let same = match soon(shared, &mut from).await? {
        Some(ToDaemon::Hello { version, protocol }) => {
            version == shared.info.version && protocol == PROTOCOL
        }
        Some(_) => return Err(WireError::Unknown),
        None => {
            if shared.stop.is_cancelled() {
                say(to, &stopping()).await?;
            }
            return Ok(None);
        }
    };
    let info = DaemonInfo {
        secrets: shared.commands.secrets(),
        ..shared.info.clone()
    };
    let hello = if same {
        FromDaemon::Hello(info)
    } else {
        FromDaemon::OtherVersion(info)
    };
    say(to, &hello).await?;
    match soon(shared, &mut from).await? {
        Some(ToDaemon::Shutdown) => {
            shared.log("told to stop");
            say(to, &FromDaemon::Stopping).await?;
            shared.stop.cancel();
            return Ok(Some(from));
        }
        Some(ToDaemon::Run(request)) if same => command(shared, request, from, to).await?,
        Some(ToDaemon::Watch) if same => watch(shared, from, to).await?,
        Some(_) => return Err(WireError::Unknown),
        None if shared.stop.is_cancelled() => say(to, &stopping()).await?,
        None => {}
    }
    Ok(None)
}

/// Carries out one command.
async fn command(
    shared: &Arc<Shared>,
    request: CallRequest,
    mut from: OwnedReadHalf,
    to: &mut OwnedWriteHalf,
) -> Result<(), WireError> {
    let turn = tokio::select! {
        biased;
        () = shared.stop.cancelled() => None,
        turn = shared.turns.acquire() => turn.ok(),
    };
    let Some(_turn) = turn else {
        return say(to, &stopping()).await;
    };
    let name = shared.commands.name(&request.args);
    let outbox = Arc::new(Outbox::default());
    let mut caller = Caller::new(request, Arc::clone(&outbox), &shared.stop);
    // Said before anything is done: a caller that never hears it may give
    // the command again.
    say(to, &FromDaemon::Started).await?;
    let (ended, mut end) = oneshot::channel();
    let thread = {
        let (commands, call) = (Arc::clone(&shared.commands), Arc::clone(&caller.call));
        std::thread::Builder::new()
            .name("ferry-command".to_owned())
            .stack_size(STACK)
            .spawn(move || {
                // A panic drops `ended`, which says enough.
                let _ = ended.send(commands.run(call));
            })
    };
    if let Err(error) = thread {
        let words = format!("ferry: the daemon could not start a thread: {error}\n");
        let bytes = Bytes::from(words.as_bytes());
        say(to, &FromDaemon::Err { bytes }).await?;
        return say(to, &FromDaemon::Exit { status: 1 }).await;
    }
    shared.log(&format!("{name}: started"));

    // Read by a task of its own: a message that is half read must not be
    // dropped because something else happened.
    let (heard, mut hear) = mpsc::channel(4);
    let reader = tokio::spawn(async move {
        while let Ok(Some(message)) = frame::read(&mut from).await {
            if heard.send(message).await.is_err() {
                break;
            }
        }
    });
    let over = CancellationToken::new();
    // Goes on until the connection ends, whatever has ended before.
    let listening = async {
        let (mut reading, mut told, mut running) = (true, false, true);
        loop {
            tokio::select! {
                status = &mut end, if running => {
                    running = false;
                    let status = status.unwrap_or(1);
                    outbox.finish(FromDaemon::Exit { status });
                    over.cancel();
                }
                () = shared.stop.cancelled(), if !told => {
                    told = true;
                    caller.stop();
                }
                message = hear.recv(), if reading => match message {
                    Some(ToDaemon::Stop) => caller.stop(),
                    Some(answer @ (ToDaemon::Input { .. }
                        | ToDaemon::Answer { .. }
                        | ToDaemon::Opened { .. })) => caller.answer(answer),
                    // Gone, or not to be understood: nobody to work for.
                    _ => {
                        reading = false;
                        caller.leave();
                    }
                },
                else => std::future::pending::<()>().await,
            }
        }
    };
    let writing = async {
        while let Some(message) = outbox.next().await {
            if say(to, &message).await.is_err() {
                outbox.close();
                break;
            }
        }
        // The caller may be gone, and the command go on.
        over.cancelled().await;
    };
    let cut_off = async {
        over.cancelled().await;
        shared.stop.cancelled().await;
        tokio::time::sleep(LAST_WORDS).await;
    };
    tokio::select! {
        () = listening => {}
        () = writing => {}
        () = cut_off => {}
    }
    reader.abort();
    shared.log(&format!("{name}: ended"));
    Ok(())
}

/// Sends the state of every sync, and then what changes. A reader that
/// falls behind is sent the newest state when it is ready for one, never
/// every one between.
async fn watch(
    shared: &Arc<Shared>,
    mut from: OwnedReadHalf,
    to: &mut OwnedWriteHalf,
) -> Result<(), WireError> {
    let mut newest = shared.state.watch();
    let sending = async {
        let mut sent: Option<Arc<State>> = None;
        loop {
            let now = newest.borrow_and_update().clone();
            if let Some(now) = now {
                for part in now.parts_since(sent.as_deref()) {
                    say(to, &FromDaemon::State(part)).await?;
                }
                sent = Some(now);
            }
            tokio::select! {
                biased;
                () = shared.stop.cancelled() => return say(to, &FromDaemon::Stopping).await,
                changed = newest.changed() => if changed.is_err() {
                    return Ok(());
                },
            }
        }
    };
    let cut_off = async {
        shared.stop.cancelled().await;
        tokio::time::sleep(LAST_WORDS).await;
    };
    tokio::select! {
        sent = sending => sent,
        // It has nothing more to say: this is how its end is noticed.
        _ = frame::read::<_, ToDaemon>(&mut from) => Ok(()),
        () = cut_off => Ok(()),
    }
}

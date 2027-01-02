//! The client the app uses: a session, a socket and a clock.

use std::fmt;
use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use tokio::net::UdpSocket;
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};
use tokio::time::{sleep, timeout};

use crate::predict::Predict;
use crate::screen::Size;
use crate::seal::Key;
use crate::session::{Ended, Link, SILENT_AFTER, Session, TooMuch};

/// When nothing is heard, a socket is given up for a new one after this.
const SOCKET_AGE: Duration = Duration::from_secs(10);
/// The pause after a socket could not be made or did not work.
const SOCKET_PAUSE: Duration = Duration::from_secs(1);
/// How long making a socket may take.
const SOCKET_WITHIN: Duration = Duration::from_secs(5);

/// A socket on its way.
pub type MakingSocket = Pin<Box<dyn Future<Output = io::Result<UdpSocket>> + Send>>;

/// Makes the sockets a session talks through: one at the start, and another
/// whenever the network changed or the last one stopped working.
pub trait Sockets: Send + Sync + 'static {
    /// A new socket, connected to the server.
    fn open(&self, server: SocketAddr) -> MakingSocket;
}

/// Sockets on whichever network the system prefers.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSockets;

impl Sockets for SystemSockets {
    fn open(&self, server: SocketAddr) -> MakingSocket {
        Box::pin(async move {
            let any: SocketAddr = match server {
                SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
                SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
            };
            let socket = UdpSocket::bind(any).await?;
            socket.connect(server).await?;
            Ok(socket)
        })
    }
}

/// What a session is begun with.
#[derive(Debug)]
pub struct Options {
    /// The computer, and the port `mosh-server` printed.
    pub server: SocketAddr,
    /// The key it printed.
    pub key: Key,
    /// The size of the app's terminal.
    pub size: Size,
    /// When typed text is shown before the computer has answered.
    pub predict: Predict,
}

/// What a session gives the app.
#[derive(Clone, PartialEq, Eq)]
pub enum Output {
    /// Bytes for the app's terminal, to be given to it whole and in order.
    Bytes(Vec<u8>),
    /// A program on the computer wants this text on the clipboard. It is
    /// never done by the bytes: whether to ask the person, to do it or to
    /// ignore it is the app's decision.
    Clipboard(String),
}

/// What is shown is the person's, so only its length is printed.
impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(f, "Bytes({})", bytes.len()),
            Self::Clipboard(text) => write!(f, "Clipboard({})", text.len()),
        }
    }
}

/// How it stands with the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// It was not heard from yet. `mosh-server` waits 60 seconds for a client.
    Connecting {
        /// The start.
        since: SystemTime,
    },
    /// All is well.
    Open,
    /// No word from it for more than six seconds. The session goes on, and
    /// what is typed is kept and sent.
    Waiting {
        /// The last word.
        since: SystemTime,
    },
    /// The session is over.
    Ended(Ended),
}

/// A terminal session over mosh. Dropping it closes it.
pub struct Client {
    shared: Arc<Shared>,
    state: watch::Receiver<State>,
    probed: watch::Receiver<bool>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("state", &*self.state.borrow())
            .finish_non_exhaustive()
    }
}

struct Shared {
    inner: Mutex<Inner>,
    /// Something for the task that talks to the server.
    poke: Notify,
    /// Something for the one who reads the output.
    output: Notify,
    new_socket: AtomicBool,
}

struct Inner {
    session: Session,
    clock: Clock,
    server: SocketAddr,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The time since the start, sleep included: the clock for intervals stands
/// still on iOS and Android while the device sleeps, the clock of the wall
/// does not, and of the two the larger step is taken.
struct Clock {
    now: Duration,
    interval: Instant,
    wall: SystemTime,
}

impl Clock {
    fn new() -> Self {
        Self {
            now: Duration::ZERO,
            interval: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    fn now(&mut self) -> Duration {
        let (interval, wall) = (Instant::now(), SystemTime::now());
        let by_wall = wall.duration_since(self.wall).unwrap_or_default();
        self.now += interval
            .saturating_duration_since(self.interval)
            .max(by_wall);
        (self.interval, self.wall) = (interval, wall);
        self.now
    }
}

impl Client {
    /// Begins a session with a `mosh-server` that is running. Returns at once;
    /// [`state`](Self::state) tells when the computer has answered. Must be
    /// called within a Tokio runtime, whose timers and sockets are used.
    pub fn start(options: Options, sockets: impl Sockets) -> io::Result<Self> {
        let runtime = Handle::try_current().map_err(io::Error::other)?;
        let Options {
            server,
            key,
            size,
            predict,
        } = options;
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                session: Session::new(&key, size, predict),
                clock: Clock::new(),
                server,
            }),
            poke: Notify::new(),
            output: Notify::new(),
            new_socket: AtomicBool::new(false),
        });
        let (tell, state) = watch::channel(State::Connecting {
            since: SystemTime::now(),
        });
        let (tell_probed, probed) = watch::channel(false);
        runtime.spawn(talk(Arc::clone(&shared), sockets, tell, tell_probed));
        Ok(Self {
            shared,
            state,
            probed,
        })
    }

    fn with<T>(&self, act: impl FnOnce(&mut Session, Duration) -> T) -> T {
        let result = {
            let mut inner = self.shared.lock();
            let now = inner.clock.now();
            act(&mut inner.session, now)
        };
        self.shared.poke.notify_one();
        self.shared.output.notify_one();
        result
    }

    /// The next thing for the app; waits for it. `None` when the session has
    /// ended and everything was given. Whoever reads slowly loses nothing but
    /// the screens in between: each call leads straight to the newest, and
    /// nothing piles up. One reader at a time.
    pub async fn next_output(&self) -> Option<Output> {
        loop {
            {
                let mut inner = self.shared.lock();
                let now = inner.clock.now();
                if let Some(text) = inner.session.clipboard() {
                    return Some(Output::Clipboard(text));
                }
                if let Some(bytes) = inner.session.output(now) {
                    return Some(Output::Bytes(bytes));
                }
                if inner.session.finished() {
                    return None;
                }
            }
            self.shared.output.notified().await;
        }
    }

    /// Sends typed bytes, as the app's terminal gives them.
    pub fn send(&self, typed: &[u8]) -> Result<(), TooMuch> {
        self.with(|session, now| session.send(typed, now))
    }

    /// The app's terminal has a new size. The next output draws all of it.
    pub fn resize(&self, size: Size) {
        self.with(|session, now| session.resize(size, now));
    }

    /// The network changed, or the app came back to the front: a new socket is
    /// made and the computer is spoken to at once. The client finds out by
    /// itself as well, only later.
    pub fn network_changed(&self) {
        self.shared.new_socket.store(true, Ordering::Relaxed);
        self.with(Session::hurry);
    }

    /// The same, when the computer has another address on the new network.
    pub fn move_to(&self, server: SocketAddr) {
        self.shared.lock().server = server;
        self.network_changed();
    }

    /// The app's terminal is a new one: the next output draws everything.
    pub fn redraw(&self) {
        self.with(|session, _| session.redraw());
    }

    /// Ends the session and the shell in it. The last output and the state
    /// follow when the computer has confirmed it, or after four seconds.
    pub fn close(&self) {
        self.with(Session::close);
    }

    /// Waits until [`WIDTH_PROBE`](crate::WIDTH_PROBE) has ended on the
    /// computer, or the session has. Never comes back where the probe was
    /// not put in front of the shell, so give it a limit.
    pub async fn probed(&self) {
        let _ = self.probed.clone().wait_for(|probed| *probed).await;
    }

    /// How it stands.
    pub fn state(&self) -> State {
        *self.state.borrow()
    }

    /// Follows how it stands.
    pub fn watch(&self) -> watch::Receiver<State> {
        self.state.clone()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.close();
    }
}

/// Talks to the server until the session is over.
async fn talk(
    shared: Arc<Shared>,
    sockets: impl Sockets,
    tell: watch::Sender<State>,
    tell_probed: watch::Sender<bool>,
) {
    let mut socket: Option<UdpSocket> = None;
    // When the socket was made, or may be made at the earliest.
    let mut made = Duration::ZERO;
    let mut buffer = vec![0; 1 << 16];
    loop {
        let (now, server, since) = {
            let mut inner = shared.lock();
            (inner.clock.now(), inner.server, inner.session.since())
        };
        let asked = shared.new_socket.swap(false, Ordering::Relaxed);
        let stale = now >= since + SILENT_AFTER && now >= made + SOCKET_AGE;
        if asked || socket.is_some() && stale {
            socket = None;
            made = now;
        }
        if socket.is_none() && now >= made {
            socket = match timeout(SOCKET_WITHIN, sockets.open(server)).await {
                Ok(Ok(new)) => Some(new),
                Ok(Err(_)) | Err(_) => None,
            };
            made = if socket.is_some() {
                shared.lock().session.speak(now);
                now
            } else {
                now + SOCKET_PAUSE
            };
        }

        // Datagrams are made only for a socket that can take them: what is
        // made and not sent would count as lost, and wait.
        let mut wake = None;
        if let Some(open) = &socket {
            let (datagrams, next) = {
                let mut inner = shared.lock();
                let now = inner.clock.now();
                let datagrams = inner.session.poll(now);
                (
                    datagrams,
                    inner.session.wake(now).map(|t| t.saturating_sub(now)),
                )
            };
            wake = next;
            let mut broken = false;
            for datagram in datagrams {
                broken |= open.send(&datagram).await.is_err_and(|e| is_broken(&e));
            }
            if broken {
                socket = None;
                made = now + SOCKET_PAUSE;
            }
        }
        let over = {
            let mut inner = shared.lock();
            let now = inner.clock.now();
            let state = state(&inner.session, now);
            tell.send_if_modified(|old| {
                // The time of the last word is worked out anew each time and
                // may come out a little different.
                let same = std::mem::discriminant(old) == std::mem::discriminant(&state);
                let changed =
                    !same || matches!(state, State::Open | State::Ended(_)) && *old != state;
                if changed {
                    *old = state;
                }
                changed
            });
            let probed = inner.session.probed();
            tell_probed.send_if_modified(|old| std::mem::replace(old, probed) != probed);
            inner.session.give_up(now);
            inner.session.done(now)
        };
        shared.output.notify_one();
        if over {
            return;
        }

        let pause = match &socket {
            Some(_) => wake.unwrap_or(SOCKET_PAUSE),
            None => SOCKET_PAUSE / 2,
        };
        tokio::select! {
            () = shared.poke.notified() => {}
            () = sleep(pause) => {}
            got = receive(socket.as_ref(), &mut buffer) => match got {
                Ok(count) => {
                    let mut inner = shared.lock();
                    let now = inner.clock.now();
                    inner.session.receive(&buffer[..count], now);
                    // Whatever else is there, before the app is told.
                    for _ in 0..64 {
                        let Some(open) = &socket else { break };
                        let Ok(count) = open.try_recv(&mut buffer) else { break };
                        inner.session.receive(&buffer[..count], now);
                    }
                }
                Err(e) if is_broken(&e) => {
                    socket = None;
                    made = now + SOCKET_PAUSE;
                }
                // Nobody at the port: the session may still come.
                Err(_) => sleep(Duration::from_millis(20)).await,
            },
        }
    }
}

async fn receive(socket: Option<&UdpSocket>, buffer: &mut [u8]) -> io::Result<usize> {
    match socket {
        Some(socket) => socket.recv(buffer).await,
        None => std::future::pending().await,
    }
}

/// Whether a socket is of no more use. That nobody listens at the other end,
/// or that there is no room at the moment, says nothing about the socket.
fn is_broken(error: &io::Error) -> bool {
    !matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::WouldBlock
            | io::ErrorKind::Interrupted
            | io::ErrorKind::OutOfMemory
    )
}

fn state(session: &Session, now: Duration) -> State {
    let ago = |at: Duration| {
        let wall = SystemTime::now();
        wall.checked_sub(now.saturating_sub(at)).unwrap_or(wall)
    };
    match session.link(now) {
        Link::Connecting => State::Connecting {
            since: ago(session.since()),
        },
        Link::Open => State::Open,
        Link::Silent(heard) => State::Waiting { since: ago(heard) },
        Link::Ended(ended) => State::Ended(ended),
    }
}

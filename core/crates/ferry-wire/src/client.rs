//! The calling side: finding out who answers, and what each kind of
//! connection is for.

use std::path::Path;
use std::time::Duration;

use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

use crate::frame::{self, WireError};
use crate::message::{DaemonInfo, FromDaemon, PROTOCOL, ToDaemon};
use crate::socket;
use crate::state::State;

/// How long the daemon has to say hello. It does nothing else before.
const HELLO: Duration = Duration::from_secs(10);

/// Why there is no connection.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// Nobody listens there.
    #[error("no daemon answers: {0}")]
    Nobody(std::io::Error),
    /// A daemon of another version answers. It can still be told to stop.
    #[error("the daemon is ferry {}", .0.0.version)]
    OtherVersion(Box<(DaemonInfo, Connection)>),
    /// It turned the connection away.
    #[error("the daemon refused: {0}")]
    Refused(String),
    /// What came back was not an answer.
    #[error(transparent)]
    Wire(#[from] WireError),
}

/// A connection to a daemon that has said hello.
#[derive(Debug)]
pub struct Connection {
    stream: UnixStream,
}

/// Connects to the daemon at `socket`, as the build called `version`.
///
/// # Errors
///
/// [`ConnectError`].
pub async fn connect(
    socket: &Path,
    version: &str,
) -> Result<(DaemonInfo, Connection), ConnectError> {
    let stream = socket::connect(socket)
        .await
        .map_err(ConnectError::Nobody)?;
    let mut connection = Connection { stream };
    connection
        .send(&ToDaemon::Hello {
            version: version.to_owned(),
            protocol: PROTOCOL,
        })
        .await?;
    let answer = tokio::time::timeout(HELLO, connection.next())
        .await
        .map_err(|_| {
            ConnectError::Nobody(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "it does not say hello",
            ))
        })??;
    match answer {
        Some(FromDaemon::Hello(info)) => Ok((info, connection)),
        Some(FromDaemon::OtherVersion(info)) => {
            Err(ConnectError::OtherVersion(Box::new((info, connection))))
        }
        Some(FromDaemon::Refused { why, .. }) => Err(ConnectError::Refused(why)),
        Some(_) => Err(WireError::Unknown.into()),
        None => Err(WireError::CutShort.into()),
    }
}

impl Connection {
    /// Sends a message.
    ///
    /// # Errors
    ///
    /// [`WireError`].
    pub async fn send(&mut self, message: &ToDaemon) -> Result<(), WireError> {
        frame::write(&mut self.stream, message).await
    }

    /// The next message. `None` when the daemon closed the connection.
    ///
    /// # Errors
    ///
    /// [`WireError`].
    pub async fn next(&mut self) -> Result<Option<FromDaemon>, WireError> {
        frame::read(&mut self.stream).await
    }

    /// Both directions apart, for a command: it is listened to and
    /// answered at the same time.
    #[must_use]
    pub fn split(self) -> (OwnedReadHalf, OwnedWriteHalf) {
        self.stream.into_split()
    }

    /// Tells the daemon to stop, and waits until it has let go.
    ///
    /// # Errors
    ///
    /// [`WireError`] when it could not be told. Once it has been, a
    /// connection that ends in any way means that it is gone.
    pub async fn shut_down(mut self) -> Result<(), WireError> {
        self.send(&ToDaemon::Shutdown).await?;
        while let Ok(Some(_)) = self.next().await {}
        Ok(())
    }

    /// Asks for the state of every sync, kept up to date.
    ///
    /// # Errors
    ///
    /// [`WireError`].
    pub async fn watch(mut self) -> Result<Watching, WireError> {
        self.send(&ToDaemon::Watch).await?;
        Ok(Watching {
            connection: self,
            state: State::default(),
        })
    }
}

/// The state of every sync, as it changes.
#[derive(Debug)]
pub struct Watching {
    connection: Connection,
    state: State,
}

impl Watching {
    /// Waits for the next change and returns the whole state. `None` when
    /// the daemon stopped.
    ///
    /// # Errors
    ///
    /// [`WireError`].
    pub async fn next(&mut self) -> Result<Option<&State>, WireError> {
        loop {
            match self.connection.next().await? {
                Some(FromDaemon::State(part)) => {
                    let more = part.more;
                    self.state.apply(part);
                    if !more {
                        return Ok(Some(&self.state));
                    }
                }
                Some(FromDaemon::Stopping | FromDaemon::Refused { .. }) | None => return Ok(None),
                Some(_) => return Err(WireError::Unknown),
            }
        }
    }
}

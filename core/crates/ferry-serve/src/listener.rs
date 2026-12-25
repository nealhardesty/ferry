//! Accepting connections and speaking HTTP/1.1 on them.
//!
//! # Where the phase 6 server attaches
//!
//! * **Addresses.** [`bind_loopback`] is the only function in this crate
//!   that opens a listening socket, and it can only produce one on
//!   127.0.0.1. Listening on the local network or a tailnet (SPEC §12.5)
//!   is a second function beside it, added in phase 6 with its review.
//! * **TLS.** [`serve_connection`] takes any byte stream. A TLS listener
//!   (rustls with a certificate from Ferry's authority, SPEC §12.6)
//!   performs its handshake on the accepted socket and passes the
//!   resulting stream to the same function; nothing below changes.
//! * **Routes.** What a connection can reach is the [`Site`] it is given.

use std::convert::Infallible;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};

use crate::site::Site;

/// The largest request head accepted. A player's request is a few hundred
/// bytes.
const MAX_HEAD_BYTES: usize = 16 * 1024;

/// How many `accept` failures in a row end the listener, so that whoever
/// owns it can open another (see `LoopbackPlayer::recover`).
const MAX_ACCEPT_FAILURES: u32 = 8;

/// The limits a listener keeps.
#[derive(Clone, Debug)]
pub(crate) struct Limits {
    /// The most connections served at once.
    pub(crate) max_connections: usize,
    /// How long a client may take to send a request's head.
    pub(crate) header_read_timeout: Duration,
    /// How long responses in progress get when the listener stops.
    pub(crate) shutdown_grace: Duration,
}

/// Opens a listening socket on 127.0.0.1. Port 0 asks the system for a
/// free one.
///
/// The address is not a parameter. This function cannot listen anywhere
/// but the loopback interface.
pub(crate) fn bind_loopback(port: u16) -> io::Result<(TcpListener, SocketAddr)> {
    let address = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    let listener = std::net::TcpListener::bind(address)?;
    listener.set_nonblocking(true)?;
    let listener = TcpListener::from_std(listener)?;
    let bound = listener.local_addr()?;
    if !bound.ip().is_loopback() {
        return Err(io::Error::other(
            "the socket is not on the loopback address",
        ));
    }
    Ok((listener, bound))
}

/// Accepts connections until `shutdown` turns true or its sender is
/// dropped, then closes the socket. Also ends, closing the socket, when
/// accepting keeps failing.
pub(crate) async fn accept_loop(
    listener: TcpListener,
    site: Arc<Site>,
    limits: Limits,
    connections: Arc<AtomicUsize>,
    mut shutdown: watch::Receiver<bool>,
) {
    let permits = Arc::new(Semaphore::new(limits.max_connections.max(1)));
    let mut failures = 0_u32;
    loop {
        // Take a place before accepting, so that past the limit clients
        // wait in the system's queue instead of being served.
        let permit = tokio::select! {
            permit = Arc::clone(&permits).acquire_owned() => permit,
            () = stopped(&mut shutdown) => return,
        };
        let Ok(permit) = permit else { return };
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = stopped(&mut shutdown) => return,
        };
        let (stream, peer) = match accepted {
            Ok(pair) => pair,
            Err(_) => {
                failures += 1;
                if failures >= MAX_ACCEPT_FAILURES {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20 * u64::from(failures))).await;
                continue;
            }
        };
        failures = 0;
        if !peer.ip().is_loopback() {
            // Cannot happen on a socket bound to 127.0.0.1. Checked anyway.
            continue;
        }
        let _ = stream.set_nodelay(true);
        let site = Arc::clone(&site);
        let limits = limits.clone();
        let shutdown = shutdown.clone();
        let gauge = Gauge::enter(Arc::clone(&connections));
        tokio::spawn(async move {
            serve_connection(stream, peer, site, &limits, shutdown).await;
            drop(gauge);
            drop(permit);
        });
    }
}

/// Serves HTTP/1.1 on one connection until the client closes it, a
/// timeout passes or the listener stops.
pub(crate) async fn serve_connection<S>(
    stream: S,
    peer: SocketAddr,
    site: Arc<Site>,
    limits: &Limits,
    mut shutdown: watch::Receiver<bool>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let service = service_fn(move |request| {
        let site = Arc::clone(&site);
        async move { Ok::<_, Infallible>(site.handle(request, peer).await) }
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read_timeout)
        .max_buf_size(MAX_HEAD_BYTES)
        .max_headers(64);
    let connection = builder.serve_connection(TokioIo::new(stream), service);
    tokio::pin!(connection);
    tokio::select! {
        // An error here is the client going away or sending nonsense.
        // Either way there is nobody to tell.
        _ = connection.as_mut() => {}
        () = stopped(&mut shutdown) => {
            connection.as_mut().graceful_shutdown();
            let _ = tokio::time::timeout(limits.shutdown_grace, connection).await;
        }
    }
}

/// Completes when the listener is told to stop, or its owner is gone.
pub(crate) async fn stopped(shutdown: &mut watch::Receiver<bool>) {
    // An error means the sender was dropped, which is also a stop.
    let _ = shutdown.wait_for(|stop| *stop).await;
}

/// Counts a connection for as long as it lives.
struct Gauge(Arc<AtomicUsize>);

impl Gauge {
    fn enter(count: Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for Gauge {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

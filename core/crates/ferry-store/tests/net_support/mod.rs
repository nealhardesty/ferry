//! Shared by the S3 and WebDAV container tests: reading the test servers'
//! settings, and a TCP proxy that breaks the network on command.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Reads one setting of the local test stores (ARCHITECTURE §13.2).
///
/// These tests are `#[ignore]`d, each with a reason that names what they
/// need, so a plain `cargo test` lists them as skipped and says why. `make
/// test-stores` exports the settings and runs them. Asked to run without
/// the settings, a test fails here, naming the variable: it never passes
/// quietly (ARCHITECTURE §13.4).
pub fn setting(name: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => panic!(
            "{name} is not set. These tests need the local test stores: run `make stores-up`, \
             then `make test-stores` (or `eval \"$(scripts/stores/env.sh)\"` first)."
        ),
    }
}

/// `host:port` out of `http://host:port[/…]`.
pub fn host_port(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest).to_owned()
}

/// A folder name no other test run is using.
pub fn unique(prefix: &str) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{prefix}-{}-{nanos:x}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// What the proxy does with the next connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Pass everything through.
    None,
    /// Accept, then close at once: a connection reset.
    Reset,
    /// Accept and say nothing, for ever: a server that has gone quiet.
    Stall,
}

/// A TCP proxy in front of a real server, for injecting network faults
/// (ARCHITECTURE §6.4: the layers are shown to behave on a real backend).
pub struct FaultProxy {
    addr: SocketAddr,
    fault: Arc<AtomicU8>,
    /// How many of the next connections get the fault; `usize::MAX` for
    /// all of them.
    remaining: Arc<AtomicUsize>,
    connections: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl FaultProxy {
    /// Starts a proxy to `upstream` (`host:port`).
    pub async fn start(upstream: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let fault = Arc::new(AtomicU8::new(0));
        let remaining = Arc::new(AtomicUsize::new(0));
        let connections = Arc::new(AtomicUsize::new(0));
        let upstream = upstream.to_owned();
        let (f, r, c) = (
            Arc::clone(&fault),
            Arc::clone(&remaining),
            Arc::clone(&connections),
        );
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut client, _)) = listener.accept().await else {
                    return;
                };
                c.fetch_add(1, Ordering::SeqCst);
                let mut mode = f.load(Ordering::SeqCst);
                if mode != 0 {
                    // Take one of the faulty connections, if any are left.
                    let left = r.load(Ordering::SeqCst);
                    let took = left > 0;
                    if took && left != usize::MAX {
                        r.store(left - 1, Ordering::SeqCst);
                    }
                    if !took {
                        mode = 0;
                    }
                }
                let upstream = upstream.clone();
                tokio::spawn(async move {
                    match mode {
                        1 => drop(client),
                        2 => {
                            let _hold = client;
                            std::future::pending::<()>().await;
                        }
                        _ => {
                            if let Ok(mut server) = TcpStream::connect(&upstream).await {
                                let _ = copy_bidirectional(&mut client, &mut server).await;
                            }
                        }
                    }
                });
            }
        });
        Self {
            addr,
            fault,
            remaining,
            connections,
            task,
        }
    }

    /// `http://127.0.0.1:<port>`.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Applies `fault` to every connection from now on.
    pub fn always(&self, fault: Fault) {
        self.set(fault, usize::MAX);
    }

    /// Applies `fault` to the next `count` connections, then passes.
    pub fn next(&self, fault: Fault, count: usize) {
        self.set(fault, count);
    }

    fn set(&self, fault: Fault, count: usize) {
        self.remaining.store(count, Ordering::SeqCst);
        self.fault.store(
            match fault {
                Fault::None => 0,
                Fault::Reset => 1,
                Fault::Stall => 2,
            },
            Ordering::SeqCst,
        );
    }

    /// How many connections have been accepted.
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

impl Drop for FaultProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

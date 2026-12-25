//! A very small HTTP/1.1 server for unit tests: canned replies, recorded
//! requests, and the two ways a network fails (a connection that closes,
//! a server that never answers).
//!
//! It exists so that error mapping, signing inputs and request building
//! can be tested with no container (ARCHITECTURE §13): the tests that need
//! a real server live in `tests/` and skip loudly without one.

#![allow(clippy::unwrap_used, clippy::expect_used)]
// The recorded requests are read by the S3 and WebDAV tests. A build with
// neither (Drive alone turns the shared client on too) still compiles the
// server, for the client's own tests, and has no reader for them.
#![cfg_attr(not(any(feature = "s3", feature = "webdav")), allow(dead_code))]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// One request as the server saw it.
#[derive(Clone, Debug)]
pub(crate) struct Recorded {
    pub(crate) method: String,
    /// The request target exactly as sent: path and query, still encoded.
    pub(crate) target: String,
    /// Header names in lower case.
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Recorded {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The target without its query.
    pub(crate) fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    #[cfg_attr(not(feature = "s3"), allow(dead_code))]
    pub(crate) fn query(&self) -> &str {
        self.target.split_once('?').map_or("", |(_, query)| query)
    }
}

/// What the server does with a request.
#[derive(Clone, Debug)]
pub(crate) enum Reply {
    Http {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    /// Close the connection without a word.
    Close,
    /// Keep the connection open and never answer.
    Hang,
}

impl Reply {
    pub(crate) fn status(status: u16) -> Self {
        Self::Http {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub(crate) fn body(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self::Http {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub(crate) fn header(mut self, name: &str, value: &str) -> Self {
        if let Self::Http { headers, .. } = &mut self {
            headers.push((name.to_owned(), value.to_owned()));
        }
        self
    }
}

type Handler = Arc<dyn Fn(&Recorded) -> Reply + Send + Sync + 'static>;

/// The server. Dropping it stops it.
pub(crate) struct Mock {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Recorded>>>,
    task: JoinHandle<()>,
}

impl Mock {
    pub(crate) async fn start<F>(handler: F) -> Self
    where
        F: Fn(&Recorded) -> Reply + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handler: Handler = Arc::new(handler);
        let log = Arc::clone(&seen);
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(serve(stream, Arc::clone(&handler), Arc::clone(&log)));
            }
        });
        Self { addr, seen, task }
    }

    /// `http://127.0.0.1:<port>`.
    pub(crate) fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub(crate) fn requests(&self) -> Vec<Recorded> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// An address on this machine that nothing listens on.
pub(crate) async fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

async fn serve(mut stream: TcpStream, handler: Handler, log: Arc<Mutex<Vec<Recorded>>>) {
    let mut buffered: Vec<u8> = Vec::new();
    loop {
        let Some(request) = read_request(&mut stream, &mut buffered).await else {
            return;
        };
        let reply = handler(&request);
        let head = request.method == "HEAD";
        log.lock().unwrap().push(request);
        match reply {
            Reply::Close => return,
            Reply::Hang => {
                std::future::pending::<()>().await;
            }
            Reply::Http {
                status,
                headers,
                body,
            } => {
                let mut out = format!("HTTP/1.1 {status} Mock\r\n");
                let mut has_length = false;
                for (name, value) in &headers {
                    has_length |= name.eq_ignore_ascii_case("content-length");
                    out.push_str(&format!("{name}: {value}\r\n"));
                }
                if !has_length {
                    out.push_str(&format!("content-length: {}\r\n", body.len()));
                }
                out.push_str("\r\n");
                if stream.write_all(out.as_bytes()).await.is_err() {
                    return;
                }
                if !head && stream.write_all(&body).await.is_err() {
                    return;
                }
            }
        }
    }
}

async fn fill(stream: &mut TcpStream, buffered: &mut Vec<u8>) -> bool {
    let mut chunk = [0_u8; 16 * 1024];
    match stream.read(&mut chunk).await {
        Ok(0) | Err(_) => false,
        Ok(n) => {
            buffered.extend_from_slice(&chunk[..n]);
            true
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

async fn read_request(stream: &mut TcpStream, buffered: &mut Vec<u8>) -> Option<Recorded> {
    let head_end = loop {
        if let Some(at) = find(buffered, b"\r\n\r\n") {
            break at;
        }
        if !fill(stream, buffered).await {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buffered[..head_end]).into_owned();
    buffered.drain(..head_end + 4);
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let target = first.next()?.to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let value = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let mut body = Vec::new();
    if value("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        loop {
            let line_end = loop {
                if let Some(at) = find(buffered, b"\r\n") {
                    break at;
                }
                if !fill(stream, buffered).await {
                    return None;
                }
            };
            let size_text = String::from_utf8_lossy(&buffered[..line_end]).into_owned();
            let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
            buffered.drain(..line_end + 2);
            while buffered.len() < size + 2 {
                if !fill(stream, buffered).await {
                    return None;
                }
            }
            body.extend_from_slice(&buffered[..size]);
            buffered.drain(..size + 2);
            if size == 0 {
                break;
            }
        }
    } else if let Some(length) = value("content-length").and_then(|v| v.parse::<usize>().ok()) {
        while buffered.len() < length {
            if !fill(stream, buffered).await {
                return None;
            }
        }
        body.extend_from_slice(&buffered[..length]);
        buffered.drain(..length);
    }
    Some(Recorded {
        method,
        target,
        headers,
        body,
    })
}

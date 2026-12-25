//! A deliberately dumb HTTP/1.1 client. It sends what it is told to,
//! byte for byte, so a test can send a wrong `Host`, no `Host`, a strange
//! request line or half a request, none of which a real client library
//! will do.

use std::io;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// A response as it arrived.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// False when the connection closed before the body was all there.
    pub complete: bool,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// The parts of a registration's address.
#[derive(Debug, Clone)]
pub struct Target {
    /// `127.0.0.1:<port>`: where to connect, and the right `Host`.
    pub authority: String,
    /// The path, token included.
    pub path: String,
}

impl Target {
    pub fn of(url: &str) -> Self {
        let rest = url.strip_prefix("http://").expect("an http address");
        let (authority, path) = rest.split_once('/').expect("a path");
        Self {
            authority: authority.to_owned(),
            path: format!("/{path}"),
        }
    }

    pub fn port(&self) -> u16 {
        self.authority.rsplit_once(':').unwrap().1.parse().unwrap()
    }

    /// The token in the path.
    pub fn token(&self) -> &str {
        self.path.split('/').nth(3).unwrap()
    }
}

/// One connection.
pub struct Client {
    stream: TcpStream,
    buffered: Vec<u8>,
}

impl Client {
    pub async fn connect(authority: &str) -> io::Result<Self> {
        let stream = TcpStream::connect(authority).await?;
        stream.set_nodelay(true)?;
        Ok(Self {
            stream,
            buffered: Vec::new(),
        })
    }

    /// Sends bytes exactly as given.
    pub async fn send_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes).await
    }

    /// Sends a request with the right `Host` and the given extra headers.
    pub async fn send(
        &mut self,
        method: &str,
        target: &Target,
        headers: &[(&str, &str)],
    ) -> io::Result<()> {
        let mut text = format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\n",
            target.path, target.authority
        );
        for (name, value) in headers {
            text.push_str(&format!("{name}: {value}\r\n"));
        }
        text.push_str("\r\n");
        self.send_raw(text.as_bytes()).await
    }

    async fn fill(&mut self) -> io::Result<usize> {
        let mut chunk = vec![0_u8; 64 * 1024];
        let read = self.stream.read(&mut chunk).await?;
        self.buffered.extend_from_slice(&chunk[..read]);
        Ok(read)
    }

    /// Reads exactly `count` more bytes of body, without parsing.
    pub async fn read_some(&mut self, count: usize) -> io::Result<Vec<u8>> {
        while self.buffered.len() < count {
            if self.fill().await? == 0 {
                break;
            }
        }
        let take = count.min(self.buffered.len());
        Ok(self.buffered.drain(..take).collect())
    }

    /// Reads and throws away `count` bytes of body. Returns how many came
    /// before the connection closed.
    pub async fn skip(&mut self, count: usize) -> io::Result<usize> {
        let mut skipped = count.min(self.buffered.len());
        self.buffered.drain(..skipped);
        let mut chunk = vec![0_u8; 256 * 1024];
        while skipped < count {
            let want = chunk.len().min(count - skipped);
            let read = self.stream.read(&mut chunk[..want]).await?;
            if read == 0 {
                break;
            }
            skipped += read;
        }
        Ok(skipped)
    }

    /// Reads a response head and returns it with an empty body, leaving
    /// the body unread on the connection.
    pub async fn read_head(&mut self) -> io::Result<Reply> {
        let end = loop {
            if let Some(at) = find(&self.buffered, b"\r\n\r\n") {
                break at;
            }
            if self.fill().await? == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the connection closed before a response",
                ));
            }
        };
        let head: Vec<u8> = self.buffered.drain(..end + 4).collect();
        let head = String::from_utf8_lossy(&head[..end]).into_owned();
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or_default();
        let status = status_line
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, status_line.to_owned()))?;
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
            .collect();
        Ok(Reply {
            status,
            headers,
            body: Vec::new(),
            complete: true,
        })
    }

    /// Reads one whole response. `head` says the request was a `HEAD`.
    pub async fn read_reply(&mut self, head: bool) -> io::Result<Reply> {
        let mut reply = self.read_head().await?;
        if head || reply.status == 304 || reply.status == 204 {
            return Ok(reply);
        }
        if let Some(length) = reply
            .header("content-length")
            .and_then(|l| l.parse::<usize>().ok())
        {
            reply.body = self.read_some(length).await?;
            reply.complete = reply.body.len() == length;
            return Ok(reply);
        }
        let chunked = reply
            .header("transfer-encoding")
            .is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
        if !chunked {
            while self.fill().await? > 0 {}
            reply.body = std::mem::take(&mut self.buffered);
            return Ok(reply);
        }
        loop {
            let line_end = loop {
                if let Some(at) = find(&self.buffered, b"\r\n") {
                    break Some(at);
                }
                if self.fill().await? == 0 {
                    break None;
                }
            };
            let Some(line_end) = line_end else {
                reply.complete = false;
                return Ok(reply);
            };
            let size_line: Vec<u8> = self.buffered.drain(..line_end + 2).collect();
            let size =
                usize::from_str_radix(String::from_utf8_lossy(&size_line[..line_end]).trim(), 16)
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a chunk size"))?;
            let chunk = self.read_some(size + 2).await?;
            if chunk.len() < size + 2 {
                reply
                    .body
                    .extend_from_slice(&chunk[..chunk.len().min(size)]);
                reply.complete = false;
                return Ok(reply);
            }
            if size == 0 {
                return Ok(reply);
            }
            reply.body.extend_from_slice(&chunk[..size]);
        }
    }

    /// Waits for the server to close the connection, up to `limit`.
    /// Returns whether it did.
    pub async fn closed_within(&mut self, limit: Duration) -> bool {
        let wait = async {
            loop {
                match self.fill().await {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
            }
        };
        tokio::time::timeout(limit, wait).await.is_ok()
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// One request on a connection of its own.
pub async fn fetch(method: &str, target: &Target, headers: &[(&str, &str)]) -> Reply {
    let mut client = Client::connect(&target.authority).await.expect("connect");
    client.send(method, target, headers).await.expect("send");
    client
        .read_reply(method == "HEAD")
        .await
        .expect("a response")
}

/// `GET` with optional `Range`.
pub async fn get(target: &Target, range: Option<&str>) -> Reply {
    match range {
        Some(range) => fetch("GET", target, &[("Range", range)]).await,
        None => fetch("GET", target, &[]).await,
    }
}

/// Sends raw bytes on a new connection and reads one response.
pub async fn raw(authority: &str, bytes: &[u8]) -> io::Result<Reply> {
    let mut client = Client::connect(authority).await?;
    client.send_raw(bytes).await?;
    client.read_reply(bytes.starts_with(b"HEAD")).await
}

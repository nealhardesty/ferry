//! A WebDAV server as small as the tests need: folders of this computer,
//! served on the loopback address. Like most, it gives files no lasting IDs.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The server. It answers until the test ends.
pub struct Dav {
    port: u16,
    away: Arc<AtomicBool>,
}

impl Dav {
    /// Serves `folder`.
    pub fn new(folder: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let away = Arc::new(AtomicBool::new(false));
        let (folder, gone) = (folder.to_owned(), Arc::clone(&away));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (folder, gone) = (folder.clone(), Arc::clone(&gone));
                std::thread::spawn(move || {
                    let _ = serve(&stream, &folder, &gone);
                });
            }
        });
        Self { port, away }
    }

    /// The address of a folder on it.
    pub fn url(&self, folder: &str) -> String {
        format!("http://127.0.0.1:{}/{folder}", self.port)
    }

    /// A server that is away closes every connection without an answer.
    pub fn set_away(&self, away: bool) {
        self.away.store(away, Ordering::SeqCst);
    }
}

fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let hex = path.get(at + 1..at + 3);
        match (
            bytes[at],
            hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()),
        ) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap()
}

fn encoded(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// `Thu, 01 Jan 1970 00:00:00 GMT`
fn http_date(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).unwrap().as_secs();
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (mut year, mut left) = (1970, days);
    let leap = |year: u64| {
        (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
    };
    while left >= 365 + u64::from(leap(year)) {
        left -= 365 + u64::from(leap(year));
        year += 1;
    }
    let lengths = [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 0;
    while left >= lengths[month] {
        left -= lengths[month];
        month += 1;
    }
    let day_name =
        ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][usize::try_from(days % 7).unwrap()];
    let names = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{day_name}, {:02} {} {year} {:02}:{:02}:{:02} GMT",
        left + 1,
        names[month],
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

fn tag(path: &Path) -> String {
    let about = std::fs::metadata(path).unwrap();
    let time = about
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap();
    format!("\"{:x}-{:x}\"", about.len(), time.as_nanos())
}

fn described(folder: &Path, path: &Path) -> String {
    let about = std::fs::metadata(path).unwrap();
    let inside = path.strip_prefix(folder).unwrap().to_string_lossy();
    let slash = if about.is_dir() && !inside.is_empty() {
        "/"
    } else {
        ""
    };
    let kind = if about.is_dir() {
        "<D:collection/>"
    } else {
        ""
    };
    let size = if about.is_dir() {
        String::new()
    } else {
        format!(
            "<D:getcontentlength>{}</D:getcontentlength><D:getetag>{}</D:getetag>",
            about.len(),
            tag(path)
        )
    };
    format!(
        "<D:response><D:href>/{}{slash}</D:href><D:propstat><D:prop><D:resourcetype>{kind}\
         </D:resourcetype><D:getlastmodified>{}</D:getlastmodified>{size}</D:prop><D:status>\
         HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
        encoded(&inside),
        http_date(about.modified().unwrap())
    )
}

fn body(reader: &mut impl BufRead, headers: &BTreeMap<String, String>) -> std::io::Result<Vec<u8>> {
    let mut body = Vec::new();
    if headers
        .get("transfer-encoding")
        .is_some_and(|how| how.contains("chunked"))
    {
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let size = u64::from_str_radix(line.trim(), 16).unwrap_or(0);
            reader.take(size).read_to_end(&mut body)?;
            reader.read_line(&mut line)?;
            if size == 0 {
                return Ok(body);
            }
        }
    }
    let size = headers
        .get("content-length")
        .and_then(|size| size.parse().ok());
    reader.take(size.unwrap_or(0)).read_to_end(&mut body)?;
    Ok(body)
}

fn serve(stream: &TcpStream, folder: &Path, away: &AtomicBool) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(120)))?;
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let mut words = line.split_whitespace();
        let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let (method, path) = (method.to_owned(), path.to_owned());
        let mut headers = BTreeMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let Some((name, value)) = line.trim().split_once(':') else {
                break;
            };
            headers.insert(name.to_lowercase(), value.trim().to_owned());
        }
        if headers.contains_key("expect") {
            (&*stream).write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        let sent = body(&mut reader, &headers)?;
        if away.load(Ordering::SeqCst) {
            return Ok(());
        }
        let (status, more, answer) = answer(folder, &method, &path, &headers, &sent);
        let length = if method == "HEAD" {
            String::new()
        } else {
            format!("Content-Length: {}\r\n", answer.len())
        };
        (&*stream).write_all(format!("HTTP/1.1 {status}\r\n{length}{more}\r\n").as_bytes())?;
        (&*stream).write_all(&answer)?;
    }
}

fn within(folder: &Path, path: &str) -> PathBuf {
    // An address or only its path.
    let path = path.split_once("://").map_or(path, |(_, rest)| {
        rest.split_once('/').map_or("", |(_, path)| path)
    });
    let path = decoded(path.split('?').next().unwrap());
    assert!(!path.split('/').any(|part| part == ".."));
    folder.join(path.trim_matches('/'))
}

type Answer = (&'static str, String, Vec<u8>);

fn answer(
    folder: &Path,
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
    sent: &[u8],
) -> Answer {
    let at = within(folder, path);
    let said = |status: &'static str| (status, String::new(), Vec::new());
    let parent_is_there = |path: &Path| path.parent().is_some_and(Path::is_dir);
    match method {
        "OPTIONS" => (
            "200 OK",
            "DAV: 1\r\nAllow: OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, MKCOL, MOVE, COPY\r\n"
                .to_owned(),
            Vec::new(),
        ),
        "PROPFIND" if at.exists() => {
            let mut text = described(folder, &at);
            if at.is_dir() && headers.get("depth").map(String::as_str) != Some("0") {
                for entry in std::fs::read_dir(&at).unwrap().flatten() {
                    text.push_str(&described(folder, &entry.path()));
                }
            }
            (
                "207 Multi-Status",
                "Content-Type: application/xml; charset=utf-8\r\n".to_owned(),
                format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\">\
                     {text}</D:multistatus>"
                )
                .into_bytes(),
            )
        }
        "GET" | "HEAD" if at.is_file() => {
            let text = std::fs::read(&at).unwrap();
            let more = format!(
                "ETag: {}\r\nLast-Modified: {}\r\nAccept-Ranges: bytes\r\n",
                tag(&at),
                http_date(std::fs::metadata(&at).unwrap().modified().unwrap())
            );
            if method == "HEAD" {
                let more = format!("{more}Content-Length: {}\r\n", text.len());
                return ("200 OK", more, Vec::new());
            }
            let range = headers.get("range").and_then(|range| {
                let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
                let from: usize = from.parse().ok()?;
                let to = to.parse().unwrap_or(text.len()).min(text.len() - 1);
                (from <= to).then_some((from, to))
            });
            match range {
                Some((from, to)) => (
                    "206 Partial Content",
                    format!("{more}Content-Range: bytes {from}-{to}/{}\r\n", text.len()),
                    text[from..=to].to_vec(),
                ),
                None => ("200 OK", more, text),
            }
        }
        "PUT" if parent_is_there(&at) => {
            let was = at.exists();
            std::fs::write(&at, sent).unwrap();
            let tag = format!("ETag: {}\r\n", tag(&at));
            (
                if was { "204 No Content" } else { "201 Created" },
                tag,
                Vec::new(),
            )
        }
        "PUT" => said("409 Conflict"),
        "MKCOL" if at.exists() => said("405 Method Not Allowed"),
        "MKCOL" if !parent_is_there(&at) => said("409 Conflict"),
        "MKCOL" => {
            std::fs::create_dir(&at).unwrap();
            said("201 Created")
        }
        "DELETE" if at.is_dir() => {
            std::fs::remove_dir_all(&at).unwrap();
            said("204 No Content")
        }
        "DELETE" if at.exists() => {
            std::fs::remove_file(&at).unwrap();
            said("204 No Content")
        }
        "MOVE" | "COPY" if at.exists() => {
            let to = within(folder, &headers["destination"]);
            let was = to.exists();
            if was && headers.get("overwrite").map(String::as_str) == Some("F") {
                return said("412 Precondition Failed");
            }
            if !parent_is_there(&to) {
                return said("409 Conflict");
            }
            if method == "MOVE" {
                std::fs::rename(&at, &to).unwrap();
            } else {
                std::fs::copy(&at, &to).unwrap();
            }
            said(if was { "204 No Content" } else { "201 Created" })
        }
        "PROPFIND" | "GET" | "HEAD" | "DELETE" | "MOVE" | "COPY" => said("404 Not Found"),
        _ => said("405 Method Not Allowed"),
    }
}

//! Git's smart HTTP protocol, carried by the client the other stores use
//! (ARCHITECTURE §7.9).
//!
//! libgit2 speaks the protocol; this carries its bytes. Written from git's
//! published description of it (`gitprotocol-http`). libgit2 asks for four
//! things: what refs the server has, for reading and for writing (a GET
//! each), and an exchange of either kind (a POST each).
//!
//! libgit2 is C and blocks, so an operation runs on a blocking thread and
//! waits here for the client, which runs on the core's runtime. What the
//! operation may use (whose token, which server, whether it was canceled)
//! belongs to it alone: [`during`] puts it where the transport finds it,
//! for that thread and that time.

use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use git2::transport::{Service, SmartSubtransport, SmartSubtransportStream};
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION};
use reqwest::{Method, StatusCode};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::address::Address;
use crate::error::{Error, Kind};
use crate::net::Credentials;

/// How long a server may say nothing.
const QUIET: Duration = Duration::from_secs(60);

/// How long it may think about a push: its own checks run first.
const THINKING: Duration = Duration::from_secs(300);

/// A request up to this size is sent whole, with its length, as git does:
/// some servers in front of git take no other. A larger one is a stream.
const WHOLE: usize = 1024 * 1024;

const PIECE: usize = 256 * 1024;

/// What one operation may use.
pub(crate) struct Op {
    pub(crate) client: reqwest::Client,
    pub(crate) handle: tokio::runtime::Handle,
    pub(crate) cancel: CancellationToken,
    pub(crate) credentials: Option<Credentials>,
    pub(crate) address: Address,
    /// Where the server said the repository is, when it moved.
    pub(crate) moved: Mutex<Option<String>>,
    /// What really went wrong. libgit2 keeps only a text.
    pub(crate) failure: Mutex<Option<Error>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Op>>> = const { RefCell::new(None) };
}

/// Runs `work`, which may use the network as `op` says.
pub(crate) fn during<T>(
    op: &Arc<Op>,
    work: impl FnOnce() -> std::result::Result<T, git2::Error>,
) -> Result<T, Error> {
    struct Reset(Option<Arc<Op>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CURRENT.with(|current| *current.borrow_mut() = self.0.take());
        }
    }
    let _reset = Reset(CURRENT.with(|current| current.borrow_mut().replace(Arc::clone(op))));
    let result = work();
    let failure = op
        .failure
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    result.map_err(|error| {
        if op.cancel.is_cancelled() {
            Error::cancelled()
        } else {
            failure.unwrap_or_else(|| Error::from(error))
        }
    })
}

/// The transport libgit2 is given for `https`. Holds nothing itself.
pub(crate) struct Http;

impl Http {
    pub(crate) fn new() -> Self {
        Self
    }
}

impl SmartSubtransport for Http {
    fn action(
        &self,
        url: &str,
        action: Service,
    ) -> Result<Box<dyn SmartSubtransportStream>, git2::Error> {
        let op = CURRENT
            .with(|current| current.borrow().clone())
            .ok_or_else(|| git2::Error::from_str("no operation is under way"))?;
        // A repository's own configuration can rewrite addresses. The
        // token goes to the server it is for and to no other.
        let same = Address::parse(url).is_ok_and(|given| given.address.host() == op.address.host());
        if !same {
            return Err(op.fail(Error::new(Kind::Unsupported, "git.redirect")));
        }
        let (service, exchange) = match action {
            Service::UploadPackLs => ("git-upload-pack", false),
            Service::UploadPack => ("git-upload-pack", true),
            Service::ReceivePackLs => ("git-receive-pack", false),
            Service::ReceivePack => ("git-receive-pack", true),
        };
        if exchange {
            return Ok(Box::new(Exchange {
                op,
                service,
                state: State::Asking(Vec::new()),
            }));
        }
        let handle = op.handle.clone();
        let asked = Arc::clone(&op);
        match handle.block_on(async move { asked.refs(service).await }) {
            Ok(answer) => Ok(Box::new(Exchange {
                op,
                service,
                state: State::Answering(answer),
            })),
            Err(error) => Err(op.fail(error)),
        }
    }

    fn close(&self) -> Result<(), git2::Error> {
        Ok(())
    }
}

/// What is left of an answer.
struct Answer {
    piece: Bytes,
    rest: BoxStream<'static, reqwest::Result<Bytes>>,
}

impl Op {
    fn fail(&self, error: Error) -> git2::Error {
        let text = error.to_string();
        *self.failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
        git2::Error::from_str(&text)
    }

    fn base(&self) -> String {
        self.moved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| self.address.as_str().to_owned())
    }

    fn request(&self, method: Method, url: &str) -> reqwest::RequestBuilder {
        let request = self.client.request(method, url);
        match &self.credentials {
            Some(who) => request.basic_auth(&who.user, Some(who.secret.as_str())),
            None => request,
        }
    }

    /// Sends a request and waits for the head of its answer.
    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        patience: Duration,
    ) -> Result<reqwest::Response, Error> {
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => Err(Error::cancelled()),
            answer = tokio::time::timeout(patience, request.send()) => match answer {
                Ok(Ok(answer)) => Ok(answer),
                Ok(Err(error)) => Err(ferry_store::backend::net::client_error(&error).into()),
                Err(_) => Err(quiet()),
            },
        }
    }

    /// Asks what refs the server has.
    async fn refs(&self, service: &str) -> Result<Answer, Error> {
        let mut base = self.base();
        for _ in 0..5 {
            let url = format!("{base}/info/refs?service={service}");
            let request = self.request(Method::GET, &url).header(ACCEPT, "*/*");
            let answer = self.send(request, QUIET).await?;
            if answer.status().is_redirection() {
                base = self.follow(&answer, service)?;
                continue;
            }
            let answer = self.checked(answer, service).await?;
            let wanted = format!("application/x-{service}-advertisement");
            if content_type(&answer) != wanted {
                // A sign-in page, a captive portal, a web site: anything
                // but git.
                return Err(Error::new(Kind::Unsupported, "git.remote.odd-answer"));
            }
            *self.moved.lock().unwrap_or_else(PoisonError::into_inner) = Some(base);
            return Ok(Answer::of(answer));
        }
        Err(Error::new(Kind::Unsupported, "git.redirect").saying("too many redirects"))
    }

    /// The repository's new address, when the same server says it moved.
    fn follow(&self, answer: &reqwest::Response, service: &str) -> Result<String, Error> {
        let elsewhere = || Error::new(Kind::Unsupported, "git.redirect");
        let to = answer
            .headers()
            .get(LOCATION)
            .and_then(|to| to.to_str().ok())
            .and_then(|to| answer.url().join(to).ok())
            .ok_or_else(elsewhere)?;
        let base = to
            .as_str()
            .strip_suffix(&format!("/info/refs?service={service}"))
            .ok_or_else(elsewhere)?;
        let parsed = Address::parse(base).map_err(|_| elsewhere())?.address;
        if parsed.host() == self.address.host() {
            Ok(parsed.as_str().to_owned())
        } else {
            Err(elsewhere().saying(parsed.host()))
        }
    }

    /// The answer, or what its status means.
    async fn checked(
        &self,
        answer: reqwest::Response,
        service: &str,
    ) -> Result<reqwest::Response, Error> {
        let status = answer.status();
        if status == StatusCode::OK {
            return Ok(answer);
        }
        let said = said(answer).await;
        let error = match status {
            StatusCode::UNAUTHORIZED => Error::new(Kind::Auth, "git.auth"),
            // GitHub answers a push the token does not allow with 403, and
            // other hosts a token that has ended.
            StatusCode::FORBIDDEN
                if service == "git-receive-pack" || self.credentials.is_some() =>
            {
                Error::new(Kind::Permission, "git.remote.refused")
            }
            StatusCode::FORBIDDEN => Error::new(Kind::Auth, "git.auth"),
            StatusCode::NOT_FOUND | StatusCode::GONE => {
                Error::new(Kind::NotFound, "git.remote.not-found")
            }
            StatusCode::TOO_MANY_REQUESTS => Error::new(Kind::Quota, "store.quota"),
            StatusCode::PAYLOAD_TOO_LARGE => Error::new(Kind::Unsupported, "git.push.rejected"),
            _ if status.is_server_error() => {
                ferry_store::Error::unreachable(format!("the server answered {status}")).into()
            }
            _ => Error::new(Kind::Unsupported, "git.remote.refused"),
        };
        Err(match said {
            Some(said) => error.saying(said),
            None => error.saying(status),
        })
    }
}

fn quiet() -> Error {
    ferry_store::Error::unreachable("the server stopped answering")
        .with_reason(ferry_store::Reason::Timeout)
        .into()
}

fn content_type(answer: &reqwest::Response) -> &str {
    answer
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .and_then(|kind| kind.split(';').next())
        .unwrap_or_default()
        .trim()
}

/// The first words of a refusal, when they are words and not a page.
async fn said(answer: reqwest::Response) -> Option<String> {
    if !content_type(&answer).starts_with("text/plain") {
        return None;
    }
    let text = tokio::time::timeout(Duration::from_secs(5), async {
        let mut kept = Vec::new();
        let mut rest = answer.bytes_stream();
        while let Some(Ok(piece)) = rest.next().await {
            kept.extend_from_slice(&piece);
            if kept.len() >= 500 {
                break;
            }
        }
        kept
    })
    .await
    .ok()?;
    let text = String::from_utf8_lossy(&text);
    let text: String = text.trim().chars().take(300).collect();
    (!text.is_empty()).then_some(text)
}

impl Answer {
    fn of(answer: reqwest::Response) -> Self {
        Self {
            piece: Bytes::new(),
            rest: answer.bytes_stream().boxed(),
        }
    }
}

type Outcome = oneshot::Receiver<Result<reqwest::Response, Error>>;

enum State {
    /// libgit2 is writing its request, and all of it is here.
    Asking(Vec<u8>),
    /// It wrote more than is kept, and the request is under way.
    Streaming(mpsc::Sender<Bytes>, Outcome),
    /// The answer is being read.
    Answering(Answer),
    /// It failed; the reason is in [`Op::failure`].
    Over,
}

/// One request and its answer, as the stream libgit2 writes and reads.
struct Exchange {
    op: Arc<Op>,
    service: &'static str,
    state: State,
}

impl Exchange {
    fn post(&self) -> reqwest::RequestBuilder {
        let url = format!("{}/{}", self.op.base(), self.service);
        self.op
            .request(Method::POST, &url)
            .header(
                CONTENT_TYPE,
                format!("application/x-{}-request", self.service),
            )
            .header(ACCEPT, format!("application/x-{}-result", self.service))
    }

    fn failed(&mut self, error: Error) -> io::Error {
        self.state = State::Over;
        io::Error::other(self.op.fail(error).message().to_owned())
    }

    /// Ends the request, and waits for its answer to begin.
    fn answered(&mut self) -> Result<Answer, Error> {
        let op = Arc::clone(&self.op);
        let answer = match std::mem::replace(&mut self.state, State::Over) {
            State::Asking(body) => {
                let request = self.post().body(body);
                op.handle.block_on(op.send(request, THINKING))?
            }
            State::Streaming(pieces, outcome) => {
                drop(pieces);
                op.handle.block_on(finished(outcome))?
            }
            State::Answering(answer) => return Ok(answer),
            State::Over => return Err(Error::internal("the exchange is over")),
        };
        let answer = op.handle.block_on(op.checked(answer, self.service))?;
        if content_type(&answer) != format!("application/x-{}-result", self.service) {
            return Err(Error::new(Kind::Unsupported, "git.remote.odd-answer"));
        }
        Ok(Answer::of(answer))
    }

    /// Goes from keeping the request to sending it piece by piece.
    fn stream(&mut self) {
        let State::Asking(kept) = std::mem::replace(&mut self.state, State::Over) else {
            return;
        };
        let (pieces, taken) = mpsc::channel::<Bytes>(4);
        let first = futures_util::stream::iter([Ok::<_, io::Error>(Bytes::from(kept))]);
        let rest = futures_util::stream::unfold(taken, |mut taken| async move {
            taken.recv().await.map(|piece| (Ok(piece), taken))
        });
        let request = self
            .post()
            .body(reqwest::Body::wrap_stream(first.chain(rest)));
        let (done, outcome) = oneshot::channel();
        let op = Arc::clone(&self.op);
        self.op.handle.spawn(async move {
            // No limit on the whole: sending may rightly take an hour. A
            // connection that stands still is ended by `write`.
            let sent = op.send(request, Duration::from_secs(24 * 60 * 60)).await;
            let _ = done.send(sent);
        });
        self.state = State::Streaming(pieces, outcome);
    }
}

async fn finished(outcome: Outcome) -> Result<reqwest::Response, Error> {
    match tokio::time::timeout(THINKING, outcome).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(_)) => Err(Error::internal("the request was dropped")),
        Err(_) => Err(quiet()),
    }
}

impl Read for Exchange {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if !matches!(self.state, State::Answering(_)) {
            match self.answered() {
                Ok(answer) => self.state = State::Answering(answer),
                Err(error) => return Err(self.failed(error)),
            }
        }
        let op = Arc::clone(&self.op);
        let State::Answering(answer) = &mut self.state else {
            return Ok(0);
        };
        while answer.piece.is_empty() {
            let next = op.handle.block_on(async {
                tokio::select! {
                    biased;
                    () = op.cancel.cancelled() => Err(Error::cancelled()),
                    piece = tokio::time::timeout(THINKING, answer.rest.next()) => match piece {
                        Ok(Some(Ok(piece))) => Ok(Some(piece)),
                        Ok(Some(Err(error))) => {
                            Err(ferry_store::backend::net::client_error(&error).into())
                        }
                        Ok(None) => Ok(None),
                        Err(_) => Err(quiet()),
                    },
                }
            });
            match next {
                Ok(Some(piece)) => answer.piece = piece,
                Ok(None) => return Ok(0),
                Err(error) => return Err(self.failed(error)),
            }
        }
        let n = into.len().min(answer.piece.len());
        into[..n].copy_from_slice(&answer.piece.split_to(n));
        Ok(n)
    }
}

impl Write for Exchange {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        if let State::Asking(kept) = &mut self.state {
            if kept.len() + from.len() <= WHOLE {
                kept.extend_from_slice(from);
                return Ok(from.len());
            }
            self.stream();
        }
        let from = &from[..from.len().min(PIECE)];
        let op = Arc::clone(&self.op);
        let State::Streaming(pieces, outcome) = &mut self.state else {
            return Err(io::Error::other("the exchange is over"));
        };
        let sent = op.handle.block_on(async {
            tokio::select! {
                biased;
                () = op.cancel.cancelled() => Err(Error::cancelled()),
                sent = tokio::time::timeout(
                    THINKING,
                    pieces.send(Bytes::copy_from_slice(from)),
                ) => match sent {
                    Ok(Ok(())) => Ok(true),
                    // The server answered before it had read everything.
                    Ok(Err(_)) => Ok(false),
                    Err(_) => Err(quiet()),
                },
            }
        });
        match sent {
            Ok(true) => Ok(from.len()),
            Ok(false) => {
                let early = op.handle.block_on(async {
                    match finished(std::mem::replace(outcome, oneshot::channel().1)).await {
                        Ok(answer) => match op.checked(answer, self.service).await {
                            Ok(_) => Error::new(Kind::Unsupported, "git.remote.odd-answer"),
                            Err(error) => error,
                        },
                        Err(error) => error,
                    }
                });
                Err(self.failed(early))
            }
            Err(error) => Err(self.failed(error)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

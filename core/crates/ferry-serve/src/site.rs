//! The router seam: what a listener does with a request before any route
//! sees it, and how routes are mounted.
//!
//! A [`Site`] is the set of addresses one listener answers. The loopback
//! player's site has one route. The site for the web shares of phase 6 is
//! built the same way from the routes of SPEC §12.2 (`/<name>/`, `/s/`,
//! `/dav/`, `/_ferry/`), each a [`Route`] mounted at its prefix.
//!
//! The checks that hold for every route live here, in one place, and run
//! in this order:
//!
//! 1. the peer's address is one the listener serves;
//! 2. the `Host` header names the listener itself (DNS rebinding);
//! 3. the method is on the site's allow-list;
//! 4. the path is an absolute path with no query;
//! 5. a route is mounted at the path's prefix.
//!
//! Only then does a route run, and it authorises the request itself.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ferry_store::async_trait;
use http::header::HOST;
use http::{HeaderMap, Method, Request, Response, StatusCode, Uri};

use crate::body::Body;
use crate::observe::{RequestObserver, RequestRecord};
use crate::respond::{method_not_allowed, plain};

/// The part of a request a route may look at. There is no body: nothing
/// in this phase reads one.
pub(crate) struct RequestHead {
    /// The method, already checked against the site's allow-list.
    pub(crate) method: Method,
    /// The headers.
    pub(crate) headers: HeaderMap,
}

/// One group of addresses under a prefix.
#[async_trait]
pub(crate) trait Route: Send + Sync + 'static {
    /// Answers a request. `rest` is the path after the mount's prefix,
    /// exactly as the client sent it: still percent-encoded, and hostile.
    async fn respond(&self, head: &RequestHead, rest: &str) -> Response<Body>;

    /// The path to report for a request to this route (see
    /// [`RequestRecord`]). The default reports the prefix alone, which is
    /// right for any route whose addresses carry a secret.
    fn reported_path(&self, prefix: &str, rest: &str) -> String {
        let _ = rest;
        prefix.trim_end_matches('/').to_owned()
    }
}

/// Which `Host` values a listener accepts.
///
/// A web page can make a browser on this device send requests to any name
/// its author controls, and can point that name at 127.0.0.1 (DNS
/// rebinding). The browser then believes the page and the server share an
/// origin. Such a request arrives with the attacker's name in `Host`, so
/// a server that insists on its own name is not fooled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostPolicy {
    /// The loopback listener on this port: `127.0.0.1:<port>` or
    /// `localhost:<port>`, nothing else.
    Loopback {
        /// The port being listened on.
        port: u16,
    },
}

impl HostPolicy {
    fn allows(&self, authority: &str) -> bool {
        match self {
            Self::Loopback { port } => {
                let Some((host, given)) = authority.rsplit_once(':') else {
                    return false;
                };
                // Exactly the decimal port: no sign, no leading zero.
                given == port.to_string()
                    && (host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"))
            }
        }
    }

    fn allows_peer(&self, peer: SocketAddr) -> bool {
        match self {
            Self::Loopback { .. } => peer.ip().is_loopback(),
        }
    }
}

struct Mount {
    prefix: &'static str,
    route: Arc<dyn Route>,
}

/// The addresses one listener answers, and the checks in front of them.
pub(crate) struct Site {
    hosts: HostPolicy,
    methods: &'static [Method],
    allow_header: &'static str,
    mounts: Vec<Mount>,
    observer: Option<Arc<dyn RequestObserver>>,
}

impl Site {
    /// A site with no routes that accepts `GET` and `HEAD`.
    pub(crate) fn read_only(hosts: HostPolicy) -> Self {
        const READ: &[Method] = &[Method::GET, Method::HEAD];
        Self {
            hosts,
            methods: READ,
            allow_header: "GET, HEAD",
            mounts: Vec::new(),
            observer: None,
        }
    }

    /// Mounts a route at a prefix, which begins and ends with `/`.
    pub(crate) fn mount(mut self, prefix: &'static str, route: Arc<dyn Route>) -> Self {
        debug_assert!(prefix.starts_with('/') && prefix.ends_with('/'));
        self.mounts.push(Mount { prefix, route });
        self
    }

    /// Reports every request to `observer`.
    pub(crate) fn observed(mut self, observer: Arc<dyn RequestObserver>) -> Self {
        self.observer = Some(observer);
        self
    }

    /// Answers one request from `peer`.
    pub(crate) async fn handle<B>(&self, request: Request<B>, peer: SocketAddr) -> Response<Body> {
        let at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        let (parts, _body) = request.into_parts();
        let method_text: String = parts.method.as_str().chars().take(16).collect();
        let (response, path) = self
            .route(parts.method, &parts.uri, parts.headers, peer)
            .await;
        let Some(observer) = &self.observer else {
            return response;
        };
        let record = RequestRecord {
            at_ms,
            remote: peer,
            method: method_text,
            path,
            status: response.status().as_u16(),
            bytes: 0,
        };
        let observer = Arc::clone(observer);
        response.map(|body| body.observed(observer, record))
    }

    /// The checks, then the route. Returns the path to report.
    async fn route(
        &self,
        method: Method,
        uri: &Uri,
        headers: HeaderMap,
        peer: SocketAddr,
    ) -> (Response<Body>, String) {
        const UNROUTED: &str = "*";
        let refuse = |status| (plain(status), UNROUTED.to_owned());

        if !self.hosts.allows_peer(peer) {
            return refuse(StatusCode::FORBIDDEN);
        }
        if !self.host_is_ours(uri, &headers) {
            return refuse(StatusCode::MISDIRECTED_REQUEST);
        }
        if !self.methods.contains(&method) {
            return (method_not_allowed(self.allow_header), UNROUTED.to_owned());
        }
        if uri.query().is_some() || !uri.path().starts_with('/') {
            return refuse(StatusCode::NOT_FOUND);
        }
        let path = uri.path();
        for mount in &self.mounts {
            if let Some(rest) = path.strip_prefix(mount.prefix) {
                let head = RequestHead { method, headers };
                let response = mount.route.respond(&head, rest).await;
                return (response, mount.route.reported_path(mount.prefix, rest));
            }
        }
        refuse(StatusCode::NOT_FOUND)
    }

    /// Exactly one `Host` header, naming this listener; and if the request
    /// line carried an authority of its own, that one too.
    fn host_is_ours(&self, uri: &Uri, headers: &HeaderMap) -> bool {
        let mut hosts = headers.get_all(HOST).iter();
        let (Some(host), None) = (hosts.next(), hosts.next()) else {
            return false;
        };
        let Ok(host) = host.to_str() else {
            return false;
        };
        if !self.hosts.allows(host) {
            return false;
        }
        match uri.authority() {
            Some(authority) => {
                uri.scheme_str() == Some("http") && self.hosts.allows(authority.as_str())
            }
            None => uri.scheme().is_none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listeners_own_names_are_hosts() {
        let policy = HostPolicy::Loopback { port: 49152 };
        for good in ["127.0.0.1:49152", "localhost:49152", "LOCALHOST:49152"] {
            assert!(policy.allows(good), "{good}");
        }
        for bad in [
            "",
            "127.0.0.1",
            "localhost",
            "127.0.0.1:80",
            "127.0.0.1:049152",
            "127.0.0.1:+49152",
            "127.0.0.1:49152:49152",
            "evil.example:49152",
            "127.0.0.1.evil.example:49152",
            "localhost.evil.example:49152",
            "evil.example",
            "[::1]:49152",
            "0.0.0.0:49152",
            "127.0.0.2:49152",
            "127.1:49152",
            "2130706433:49152",
            "user@127.0.0.1:49152",
            "127.0.0.1:49152 ",
            "127.0.0.1:49152.",
        ] {
            assert!(!policy.allows(bad), "{bad}");
        }
    }

    #[test]
    fn only_loopback_peers_are_served() {
        let policy = HostPolicy::Loopback { port: 1 };
        assert!(policy.allows_peer(SocketAddr::from(([127, 0, 0, 1], 5))));
        assert!(!policy.allows_peer(SocketAddr::from(([192, 168, 1, 20], 5))));
        assert!(!policy.allows_peer(SocketAddr::from(([0, 0, 0, 0], 5))));
    }
}

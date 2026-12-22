//! One Google account: its HTTP client, its sign-in, and the plumbing
//! every Drive request goes through.

use std::fmt;
use std::sync::Arc;

use bytes::Bytes;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderName, RETRY_AFTER};
use reqwest::{Method, Response, Url};
use serde::de::DeserializeOwned;
use tokio::sync::OnceCell;

use super::api::{About, FILE_FIELDS, FileResource};
use super::fault::{self, Fault};
use super::oauth::{Authorizer, OAuthClient, OAuthConfig, Secret, TokenStore};
use crate::backend::net;
use crate::error::{Error, Result};
use crate::store::Usage;

/// Where Drive's API lives.
const API_BASE: &str = "https://www.googleapis.com/drive/v3";
/// Where uploads go.
const UPLOAD_BASE: &str = "https://www.googleapis.com/upload/drive/v3";

/// One request, in a form that can be sent twice: once more after a
/// refused token has been replaced.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    pub(crate) method: Method,
    pub(crate) url: Url,
    pub(crate) headers: Vec<(HeaderName, String)>,
    pub(crate) body: Option<(&'static str, Bytes)>,
}

impl Call {
    pub(crate) fn new(method: Method, url: Url) -> Self {
        Self {
            method,
            url,
            headers: Vec::new(),
            body: None,
        }
    }

    pub(crate) fn header(mut self, name: HeaderName, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub(crate) fn json(mut self, value: &serde_json::Value) -> Self {
        self.body = Some((
            "application/json; charset=UTF-8",
            Bytes::from(value.to_string()),
        ));
        self
    }
}

struct Inner {
    http: reqwest::Client,
    auth: Authorizer,
    api_base: String,
    upload_base: String,
    /// The ID of My Drive's root folder, which requests may call `root`
    /// but answers always name by its real ID.
    my_drive: OnceCell<String>,
}

/// A connection to one Google account (ARCHITECTURE §6: a *connection* is
/// a server or account).
///
/// Cheap to clone; every clone shares the sign-in and the HTTP client.
/// Each [`DriveStore`](super::DriveStore) is a location on a connection.
#[derive(Clone)]
pub struct DriveConnection {
    inner: Arc<Inner>,
}

impl fmt::Debug for DriveConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DriveConnection")
            .field("api_base", &self.inner.api_base)
            .finish_non_exhaustive()
    }
}

/// Builds a [`DriveConnection`].
#[derive(Debug)]
pub struct DriveConnectionBuilder {
    oauth: OAuthConfig,
    tokens: Arc<dyn TokenStore>,
    http: Option<reqwest::Client>,
    api_base: String,
    upload_base: String,
}

impl DriveConnectionBuilder {
    /// Uses an HTTP client the caller built, so that every backend in the
    /// app can share one connection pool and one TLS configuration.
    #[must_use]
    pub fn http_client(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    /// Points the connection at another server. For tests: the real
    /// addresses are the default.
    #[must_use]
    pub fn base_urls(mut self, api: impl Into<String>, upload: impl Into<String>) -> Self {
        self.api_base = api.into().trim_end_matches('/').to_owned();
        self.upload_base = upload.into().trim_end_matches('/').to_owned();
        self
    }

    /// Finishes the connection. Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// `Internal` when no HTTP client could be built (no TLS roots).
    pub fn build(self) -> Result<DriveConnection> {
        let http = match self.http {
            Some(http) => http,
            None => default_client()?,
        };
        let auth = Authorizer::new(OAuthClient::new(self.oauth, http.clone()), self.tokens);
        Ok(DriveConnection {
            inner: Arc::new(Inner {
                http,
                auth,
                api_base: self.api_base,
                upload_base: self.upload_base,
                my_drive: OnceCell::new(),
            }),
        })
    }
}

/// The HTTP client a connection uses when it is not handed one: the one
/// every HTTP backend shares ([`net`](crate::backend::net)), so Google is
/// checked against the root list compiled into the app (ARCHITECTURE §7.8).
/// It sets no timeout of its own, since the timeout layer measures progress
/// rather than total time (ARCHITECTURE §6.4).
///
/// # Errors
///
/// `Internal` when the client cannot be built.
pub fn default_client() -> Result<reqwest::Client> {
    net::http_client(&net::TlsOptions::new(), net::Redirects::Follow)
}

/// Who is signed in, and how much room the account has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct DriveAccount {
    /// The account's email address, to label the connection with.
    pub email: Option<String>,
    /// The account's display name.
    pub display_name: Option<String>,
    /// Space used and available, across every Google service that shares
    /// the allowance.
    pub usage: Usage,
}

impl DriveConnection {
    /// Starts a connection for the user's own client (D-10), with its
    /// refresh token kept in `tokens`.
    #[must_use]
    pub fn builder(oauth: OAuthConfig, tokens: Arc<dyn TokenStore>) -> DriveConnectionBuilder {
        DriveConnectionBuilder {
            oauth,
            tokens,
            http: None,
            api_base: API_BASE.to_owned(),
            upload_base: UPLOAD_BASE.to_owned(),
        }
    }

    /// The connection's sign-in: begin and finish a sign-in, sign out.
    #[must_use]
    pub fn authorizer(&self) -> &Authorizer {
        &self.inner.auth
    }

    /// Who is signed in and how much room there is (`about.get`). Also the
    /// cheapest request that proves the connection works.
    ///
    /// # Errors
    ///
    /// `Auth` when the connection needs signing in again; `Unreachable`
    /// when Google cannot be reached.
    pub async fn account(&self) -> Result<DriveAccount> {
        let url = self.api_url(
            "about",
            &[(
                "fields",
                "storageQuota(limit,usage),user(displayName,emailAddress)",
            )],
        )?;
        let about: About = self.fetch(&Call::new(Method::GET, url)).await?;
        let number = |text: &Option<String>| text.as_deref().and_then(|n| n.parse::<u64>().ok());
        let used = number(&about.storage_quota.usage);
        // No limit means an account without one: there is no "available".
        let total = number(&about.storage_quota.limit);
        let available = match (total, used) {
            (Some(total), Some(used)) => Some(total.saturating_sub(used)),
            _ => None,
        };
        let user = about.user.unwrap_or_default();
        Ok(DriveAccount {
            email: user.email_address,
            display_name: user.display_name,
            // An account over its allowance reports more used than there
            // is; the store's contract is used ≤ total.
            usage: Usage::new(
                match (used, total) {
                    (Some(used), Some(total)) => Some(used.min(total)),
                    (used, _) => used,
                },
                available,
                total,
            ),
        })
    }

    /// The real ID of My Drive's root folder.
    pub(crate) async fn my_drive_id(&self) -> Result<&str> {
        self.inner
            .my_drive
            .get_or_try_init(|| async {
                let url = self.api_url("files/root", &[("fields", "id")])?;
                let root: FileResource = self.fetch(&Call::new(Method::GET, url)).await?;
                Ok::<_, Error>(root.id)
            })
            .await
            .map(String::as_str)
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }

    /// An address under the API, with its query.
    pub(crate) fn api_url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url> {
        build_url(&self.inner.api_base, path, query)
    }

    /// An address under the upload API, with its query.
    pub(crate) fn upload_url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url> {
        build_url(&self.inner.upload_base, path, query)
    }

    /// `files.get` for one ID.
    pub(crate) async fn get_file(&self, id: &str) -> Result<FileResource> {
        let url = self.api_url(&format!("files/{id}"), &[("fields", FILE_FIELDS)])?;
        self.fetch(&Call::new(Method::GET, url)).await
    }

    /// Sends a request with the account's token and returns whatever came
    /// back, whatever its status.
    ///
    /// A 401 means the access token was refused. It is replaced once and
    /// the request sent again; a second 401 is the answer.
    pub(crate) async fn send(&self, call: &Call) -> Result<Response> {
        let token = self.inner.auth.access_token().await?;
        let response = self.send_with(call, &token).await?;
        if response.status().as_u16() != 401 {
            return Ok(response);
        }
        self.inner.auth.invalidate(&token).await;
        let token = self.inner.auth.access_token().await?;
        self.send_with(call, &token).await
    }

    async fn send_with(&self, call: &Call, token: &Secret) -> Result<Response> {
        let mut request = self
            .inner
            .http
            .request(call.method.clone(), call.url.clone())
            .header(AUTHORIZATION, format!("Bearer {}", token.expose()));
        for (name, value) in &call.headers {
            request = request.header(name, value);
        }
        if let Some((content_type, body)) = &call.body {
            request = request
                .header(CONTENT_TYPE, *content_type)
                .body(body.clone());
        }
        request.send().await.map_err(fault::transport)
    }

    /// An access token for a request this module does not send itself (a
    /// streamed upload).
    pub(crate) async fn token(&self) -> Result<Secret> {
        self.inner.auth.access_token().await
    }

    /// Forgets a token Drive refused.
    pub(crate) async fn refused(&self, token: &Secret) {
        self.inner.auth.invalidate(token).await;
    }

    /// Sends a request that must succeed, and returns the answer.
    pub(crate) async fn send_ok(&self, call: &Call) -> Result<Response> {
        let response = self.send(call).await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(failure(response).await)
        }
    }

    /// Sends a request and reads its JSON answer.
    pub(crate) async fn fetch<T: DeserializeOwned>(&self, call: &Call) -> Result<T> {
        let response = self.send_ok(call).await?;
        read_json(response).await
    }
}

/// Reads a JSON answer.
pub(crate) async fn read_json<T: DeserializeOwned>(response: Response) -> Result<T> {
    let body = response.bytes().await.map_err(fault::transport)?;
    serde_json::from_slice(&body)
        .map_err(|error| fault::unexpected(&format!("the JSON did not parse ({error})")))
}

/// Turns a failed answer into the error it is.
pub(crate) async fn failure(response: Response) -> Error {
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    // The body explains the failure, but a failure to read it must not
    // hide the status.
    let body = response.bytes().await.unwrap_or_default();
    Fault::parse(status, retry_after.as_deref(), &body).into_error()
}

fn build_url(base: &str, path: &str, query: &[(&str, &str)]) -> Result<Url> {
    let address = format!("{base}/{path}");
    let parsed = if query.is_empty() {
        Url::parse(&address)
    } else {
        Url::parse_with_params(&address, query)
    };
    parsed.map_err(|_| Error::internal("a Drive address could not be built"))
}

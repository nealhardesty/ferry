//! Signing in to Google as an installed app (SPEC §8.5, D-10).
//!
//! The authorization-code flow with PKCE (RFC 7636) and **no client
//! secret**, with a client ID the user supplies. Nothing here opens a
//! browser, listens on a port or stores a token: those belong to the
//! platform (ARCHITECTURE §9.3). The steps are split so that each side does
//! only its own part:
//!
//! 1. [`OAuthClient::begin`] builds the address to open and the values to
//!    keep while the browser is open ([`AuthorizationRequest`]).
//! 2. The app (or the command-line tool) opens that address in the system
//!    browser and receives the redirect.
//! 3. [`AuthorizationRequest::code_from_redirect`] checks the redirect and
//!    takes the code out of it; [`OAuthClient::exchange`] trades the code
//!    for tokens.
//! 4. The refresh token goes to the platform's secret store through
//!    [`TokenStore`]. An [`Authorizer`] then hands out access tokens,
//!    refreshing them as they expire.
//!
//! Two kinds of redirect are supported ([`Redirect`]): the custom scheme
//! made by reversing the client ID, which an iOS-type client uses, and a
//! loopback address, which a Desktop-type client uses. Google refuses the
//! loopback address for iOS-type clients, so the command-line tool needs a
//! Desktop-type client of its own; that client comes with a "secret" that
//! Google itself says cannot be kept confidential, and [`OAuthConfig`]
//! takes it as an option for that case alone.
//!
//! **Tokens never reach a log.** [`Secret`] prints as `[redacted]`, and no
//! error built here carries a token, a code or a verifier.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use data_encoding::BASE64URL_NOPAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::time::Instant;
use zeroize::Zeroize;

use super::fault;
use crate::error::{Error, ErrorKind, Result};

/// The one permission Ferry asks for: the whole of the user's Drive
/// (SPEC §8.5). Google classes it as restricted, which is why the client ID
/// is the user's own (D-10).
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive";

/// What every Google client ID ends with.
const CLIENT_ID_SUFFIX: &str = ".apps.googleusercontent.com";

/// An access token is replaced this long before Google says it expires, so
/// that one handed out now is still good when the request arrives.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

/// A token, or anything else that must not be printed.
///
/// `Debug` shows `[redacted]`, and the memory is wiped when the value is
/// dropped. The only way to the text is [`expose`](Self::expose), which
/// makes every use easy to find.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a secret.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret itself. Never log it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Where Google's sign-in lives. Only tests point these anywhere else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    /// The page the browser opens.
    pub authorization: String,
    /// Where a code or a refresh token is exchanged.
    pub token: String,
    /// Where a token is revoked.
    pub revocation: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            authorization: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            token: "https://oauth2.googleapis.com/token".to_owned(),
            revocation: "https://oauth2.googleapis.com/revoke".to_owned(),
        }
    }
}

impl Endpoints {
    /// The three endpoints under one base address, for a test server.
    #[must_use]
    pub fn under(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self {
            authorization: format!("{base}/o/oauth2/v2/auth"),
            token: format!("{base}/token"),
            revocation: format!("{base}/revoke"),
        }
    }
}

/// The client Ferry signs in as: the user's own (D-10).
#[derive(Clone, PartialEq, Eq)]
pub struct OAuthConfig {
    /// The client ID, ending `.apps.googleusercontent.com`. Not a
    /// password, but the user's own: it lives in the Keychain or Keystore
    /// and never in the repository (SPEC §25).
    pub client_id: String,
    /// Only for a Desktop-type client (SPEC §8.5, the fallback). iOS-type
    /// and Android-type clients have none.
    pub client_secret: Option<Secret>,
    /// Where Google's sign-in lives.
    pub endpoints: Endpoints,
}

impl OAuthConfig {
    /// A client with no secret, at Google's own addresses.
    #[must_use]
    pub fn new(client_id: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into().trim().to_owned(),
            client_secret: None,
            endpoints: Endpoints::default(),
        }
    }

    /// Adds the secret of a Desktop-type client. An empty one is none.
    #[must_use]
    pub fn with_client_secret(mut self, secret: impl Into<String>) -> Self {
        let secret = secret.into();
        self.client_secret = (!secret.trim().is_empty()).then(|| Secret::new(secret.trim()));
        self
    }

    /// Points sign-in somewhere else. For tests.
    #[must_use]
    pub fn with_endpoints(mut self, endpoints: Endpoints) -> Self {
        self.endpoints = endpoints;
        self
    }
}

impl fmt::Debug for OAuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The client ID is the user's own and is kept out of logs too.
        f.debug_struct("OAuthConfig")
            .field("client_id", &"[redacted]")
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[redacted]"),
            )
            .field("endpoints", &self.endpoints)
            .finish()
    }
}

/// How Google hands the code back to the app.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Redirect {
    /// The custom scheme made by reversing the client ID:
    /// `com.googleusercontent.apps.<id>:/oauth2redirect`. What an iOS-type
    /// client uses; the app registers the scheme and the browser sheet
    /// returns through it. ⚠ V-03: Google no longer documents this form
    /// outside its own SDK.
    ReversedClientId,
    /// `http://127.0.0.1:<port>`: a listener the tool itself opens on the
    /// loopback address. What a Desktop-type client uses; Google refuses
    /// it for iOS-type and Android-type clients.
    Loopback {
        /// The port the listener is bound to.
        port: u16,
    },
    /// Any other redirect address, written out in full.
    Custom(String),
}

/// The custom scheme of a client ID: its dot-separated parts reversed
/// (`123-abc.apps.googleusercontent.com` gives
/// `com.googleusercontent.apps.123-abc`). An iOS app registers exactly this
/// scheme to receive the redirect.
///
/// # Errors
///
/// `Auth` when `client_id` is not a Google client ID.
pub fn reversed_client_id(client_id: &str) -> Result<String> {
    let client_id = client_id.trim();
    let valid = client_id
        .strip_suffix(CLIENT_ID_SUFFIX)
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        });
    if !valid {
        return Err(Error::auth(
            "the Google client ID should end with .apps.googleusercontent.com",
        ));
    }
    let mut parts: Vec<&str> = client_id.split('.').collect();
    parts.reverse();
    Ok(parts.join("."))
}

/// What to keep while the browser is open, and the address to open.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthorizationRequest {
    /// The address to open in the system browser.
    pub url: String,
    /// The redirect address the request named. The exchange must repeat it.
    pub redirect_uri: String,
    /// The value Google must echo, which ties the redirect to this request.
    pub state: String,
    /// The PKCE verifier: proof, at the exchange, that the app that began
    /// the sign-in is the one finishing it.
    pub code_verifier: Secret,
}

impl fmt::Debug for AuthorizationRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizationRequest")
            .field("redirect_uri", &"[redacted]")
            .finish_non_exhaustive()
    }
}

impl AuthorizationRequest {
    /// Takes the authorization code out of the address Google redirected
    /// to, after checking that the redirect answers *this* request.
    ///
    /// `redirect` may be the whole address or only its query string.
    ///
    /// # Errors
    ///
    /// * `Cancelled` when the user declined (`error=access_denied`).
    /// * `Auth` when Google reported any other error, when the `state` is
    ///   not the one this request sent (a redirect forged or left over from
    ///   another attempt), or when there is no code.
    pub fn code_from_redirect(&self, redirect: &str) -> Result<Secret> {
        let query = match redirect.split_once('?') {
            Some((_, query)) => query,
            None => redirect,
        };
        let query = query.split('#').next().unwrap_or(query);
        let mut code = None;
        let mut state = None;
        let mut failure = None;
        for (name, value) in reqwest::Url::parse(&format!("http://x/?{query}"))
            .map_err(|_| Error::auth("the sign-in redirect could not be read"))?
            .query_pairs()
        {
            match &*name {
                "code" => code = Some(value.into_owned()),
                "state" => state = Some(value.into_owned()),
                "error" => failure = Some(value.into_owned()),
                _ => {}
            }
        }
        if state.as_deref() != Some(self.state.as_str()) {
            return Err(Error::auth(
                "the sign-in redirect does not belong to this sign-in",
            ));
        }
        if let Some(failure) = failure {
            return Err(if failure == "access_denied" {
                Error::cancelled()
            } else {
                Error::auth(format!(
                    "Google refused the sign-in: {}",
                    printable(&failure)
                ))
            });
        }
        match code {
            Some(code) if !code.is_empty() => Ok(Secret::new(code)),
            _ => Err(Error::auth("the sign-in redirect carried no code")),
        }
    }
}

/// What Google hands back from an exchange or a refresh.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TokenSet {
    /// The short-lived token that goes on each request.
    pub access_token: Secret,
    /// How long the access token is good for, from when it was issued.
    pub expires_in: Duration,
    /// The long-lived token. Present after an exchange; a refresh usually
    /// leaves it out, meaning the one in hand stays.
    pub refresh_token: Option<Secret>,
    /// The scopes actually granted, space-separated. The user can untick
    /// Drive on the consent page, so this is checked.
    pub scope: Option<String>,
}

impl TokenSet {
    /// Whether the Drive scope is among those granted. `true` when Google
    /// did not say.
    #[must_use]
    pub fn grants_drive(&self) -> bool {
        self.scope
            .as_deref()
            .is_none_or(|scope| scope.split_whitespace().any(|one| one == DRIVE_SCOPE))
    }
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Default, Deserialize)]
struct TokenFailure {
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

/// Google's sign-in, for one client ID.
#[derive(Clone, Debug)]
pub struct OAuthClient {
    config: OAuthConfig,
    http: reqwest::Client,
}

impl OAuthClient {
    /// A client for `config`, sending through `http`.
    #[must_use]
    pub fn new(config: OAuthConfig, http: reqwest::Client) -> Self {
        Self { config, http }
    }

    /// The client's settings.
    #[must_use]
    pub fn config(&self) -> &OAuthConfig {
        &self.config
    }

    /// The redirect address for a redirect style.
    ///
    /// # Errors
    ///
    /// `Auth` when the client ID is not a Google client ID (the reversed
    /// scheme is made from it).
    pub fn redirect_uri(&self, redirect: &Redirect) -> Result<String> {
        Ok(match redirect {
            Redirect::ReversedClientId => {
                format!(
                    "{}:/oauth2redirect",
                    reversed_client_id(&self.config.client_id)?
                )
            }
            Redirect::Loopback { port } => format!("http://127.0.0.1:{port}"),
            Redirect::Custom(uri) => uri.clone(),
        })
    }

    /// Begins a sign-in: makes a fresh PKCE verifier and `state`, and the
    /// address to open in the system browser.
    ///
    /// `login_hint` is an email address to prefill, when Ferry already
    /// knows which account the connection is for.
    ///
    /// # Errors
    ///
    /// `Auth` for a client ID that is not one; `Internal` if the system
    /// has no randomness to give.
    pub fn begin(
        &self,
        redirect: &Redirect,
        login_hint: Option<&str>,
    ) -> Result<AuthorizationRequest> {
        let redirect_uri = self.redirect_uri(redirect)?;
        // 32 random bytes each: a 43-character verifier, the shortest RFC
        // 7636 allows and 256 bits of it.
        let code_verifier = random_token()?;
        let state = random_token()?;
        let challenge = BASE64URL_NOPAD.encode(&Sha256::digest(code_verifier.as_bytes()));
        let mut parameters = vec![
            ("client_id", self.config.client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", DRIVE_SCOPE),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
        ];
        if let Some(hint) = login_hint.filter(|hint| !hint.is_empty()) {
            parameters.push(("login_hint", hint));
        }
        let url = reqwest::Url::parse_with_params(&self.config.endpoints.authorization, parameters)
            .map_err(|_| Error::internal("the sign-in address could not be built"))?;
        Ok(AuthorizationRequest {
            url: url.into(),
            redirect_uri,
            state,
            code_verifier: Secret::new(code_verifier),
        })
    }

    /// Trades the code from the redirect for tokens.
    ///
    /// # Errors
    ///
    /// `Auth` when Google refuses the code or the user left Drive unticked
    /// on the consent page; `Unreachable` when Google cannot be reached.
    pub async fn exchange(
        &self,
        request: &AuthorizationRequest,
        code: &Secret,
    ) -> Result<TokenSet> {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("client_id", self.config.client_id.as_str()),
            ("code", code.expose()),
            ("code_verifier", request.code_verifier.expose()),
            ("redirect_uri", request.redirect_uri.as_str()),
        ];
        if let Some(secret) = &self.config.client_secret {
            form.push(("client_secret", secret.expose()));
        }
        let tokens = self.token_request(&form).await?;
        if !tokens.grants_drive() {
            return Err(Error::auth(
                "access to Google Drive was not granted during sign-in",
            ));
        }
        if tokens.refresh_token.is_none() {
            return Err(Error::auth("Google returned no refresh token"));
        }
        Ok(tokens)
    }

    /// Gets a new access token from a refresh token.
    ///
    /// # Errors
    ///
    /// `Auth` when the refresh token is no longer good (revoked, expired
    /// after seven days on a consent screen left in Testing, unused for six
    /// months): the connection needs signing in again. `Unreachable` when
    /// Google cannot be reached, which says nothing about the token.
    pub async fn refresh(&self, refresh_token: &Secret) -> Result<TokenSet> {
        let mut form = vec![
            ("grant_type", "refresh_token"),
            ("client_id", self.config.client_id.as_str()),
            ("refresh_token", refresh_token.expose()),
        ];
        if let Some(secret) = &self.config.client_secret {
            form.push(("client_secret", secret.expose()));
        }
        self.token_request(&form).await
    }

    /// Revokes a token at Google. Revoking a refresh token ends the grant:
    /// its access tokens die with it.
    ///
    /// # Errors
    ///
    /// `Unreachable` when Google cannot be reached. A token Google no
    /// longer knows is not an error: it is as revoked as it can be.
    pub async fn revoke(&self, token: &Secret) -> Result<()> {
        let response = self
            .http
            .post(&self.config.endpoints.revocation)
            .form(&[("token", token.expose())])
            .send()
            .await
            .map_err(fault::transport)?;
        let status = response.status().as_u16();
        match status {
            200..=299 | 400 => Ok(()),
            _ => Err(token_endpoint_error(status, &[])),
        }
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<TokenSet> {
        let response = self
            .http
            .post(&self.config.endpoints.token)
            .form(form)
            .send()
            .await
            .map_err(fault::transport)?;
        let status = response.status().as_u16();
        let body = response.bytes().await.map_err(fault::transport)?;
        if !(200..300).contains(&status) {
            return Err(token_endpoint_error(status, &body));
        }
        let answer: TokenAnswer = serde_json::from_slice(&body)
            .map_err(|_| fault::unexpected("the token answer was not the documented JSON"))?;
        Ok(TokenSet {
            access_token: Secret::new(answer.access_token),
            expires_in: Duration::from_secs(answer.expires_in.unwrap_or(3_600)),
            refresh_token: answer.refresh_token.map(Secret::new),
            scope: answer.scope,
        })
    }
}

/// Maps a refusal from the token endpoint. The body is Google's
/// `{"error": "...", "error_description": "..."}`; only its short error
/// code and description are kept, neither of which holds a secret.
fn token_endpoint_error(status: u16, body: &[u8]) -> Error {
    let failure: TokenFailure = serde_json::from_slice(body).unwrap_or_default();
    let detail = match (failure.error.as_str(), failure.error_description.as_str()) {
        ("", _) => format!("status {status}"),
        (code, "") => printable(code),
        (code, description) => format!("{}: {}", printable(code), printable(description)),
    };
    match status {
        429 => Error::quota(format!("Google's sign-in is rate-limiting: {detail}")),
        408 | 500..=599 => {
            Error::unreachable(format!("Google's sign-in is not answering: {detail}"))
        }
        _ => Error::auth(format!("Google refused the sign-in: {detail}")),
    }
}

/// Text from outside, cut down to something safe to put in a message.
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// 32 random bytes as 43 URL-safe characters.
fn random_token() -> Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| Error::internal("the system gave no random bytes for the sign-in"))?;
    let token = BASE64URL_NOPAD.encode(&bytes);
    bytes.zeroize();
    Ok(token)
}

/// Where the refresh token lives: the Keychain or Keystore in the apps, a
/// keyring or the environment in the command-line tool
/// (ARCHITECTURE §9.3, SPEC §8.9).
///
/// The core never writes a token to its database or its logs. It asks this
/// store for the refresh token at the moment of use, and hands a new one
/// over when Google issues one.
#[async_trait]
pub trait TokenStore: fmt::Debug + Send + Sync + 'static {
    /// The refresh token of this connection, or `None` when it has never
    /// signed in or has been signed out.
    async fn load(&self) -> Result<Option<Secret>>;

    /// Keeps a refresh token, replacing any other.
    async fn save(&self, refresh_token: &Secret) -> Result<()>;

    /// Forgets the refresh token.
    async fn clear(&self) -> Result<()>;
}

/// A [`TokenStore`] that lives in memory, for tests and for a tool that was
/// handed its token in the environment.
#[derive(Debug, Default)]
pub struct MemoryTokenStore {
    token: Mutex<Option<Secret>>,
}

impl MemoryTokenStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A store holding `refresh_token`.
    #[must_use]
    pub fn with_token(refresh_token: impl Into<String>) -> Self {
        Self {
            token: Mutex::new(Some(Secret::new(refresh_token))),
        }
    }

    /// What is held now.
    #[must_use]
    pub fn peek(&self) -> Option<Secret> {
        self.token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl TokenStore for MemoryTokenStore {
    async fn load(&self) -> Result<Option<Secret>> {
        Ok(self.peek())
    }

    async fn save(&self, refresh_token: &Secret) -> Result<()> {
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = Some(refresh_token.clone());
        Ok(())
    }

    async fn clear(&self) -> Result<()> {
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}

struct Cached {
    token: Secret,
    good_until: Instant,
}

/// Hands out access tokens for one signed-in account, refreshing them as
/// they expire.
///
/// One per connection, shared by every location on it. Concurrent callers
/// that find the token expired wait for one refresh rather than each making
/// their own.
pub struct Authorizer {
    client: OAuthClient,
    store: Arc<dyn TokenStore>,
    cached: tokio::sync::Mutex<Option<Cached>>,
}

impl fmt::Debug for Authorizer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authorizer")
            .field("client", &self.client.config)
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

impl Authorizer {
    /// An authorizer that takes its refresh token from `store`.
    #[must_use]
    pub fn new(client: OAuthClient, store: Arc<dyn TokenStore>) -> Self {
        Self {
            client,
            store,
            cached: tokio::sync::Mutex::new(None),
        }
    }

    /// The sign-in client.
    #[must_use]
    pub fn client(&self) -> &OAuthClient {
        &self.client
    }

    /// Finishes a sign-in: exchanges the code, keeps the refresh token in
    /// the secret store, and is ready to hand out access tokens.
    ///
    /// # Errors
    ///
    /// As [`OAuthClient::exchange`], and whatever the secret store reports.
    pub async fn complete_sign_in(
        &self,
        request: &AuthorizationRequest,
        code: &Secret,
    ) -> Result<()> {
        let tokens = self.client.exchange(request, code).await?;
        if let Some(refresh) = &tokens.refresh_token {
            self.store.save(refresh).await?;
        }
        *self.cached.lock().await = Some(cache(&tokens));
        Ok(())
    }

    /// An access token that is good for at least the next minute.
    ///
    /// # Errors
    ///
    /// `Auth` when the connection is not signed in or its refresh token is
    /// no longer good; `Unreachable` when Google cannot be reached.
    pub async fn access_token(&self) -> Result<Secret> {
        let mut cached = self.cached.lock().await;
        if let Some(current) = cached.as_ref()
            && Instant::now() < current.good_until
        {
            return Ok(current.token.clone());
        }
        *cached = None;
        let refresh = self
            .store
            .load()
            .await?
            .ok_or_else(|| Error::auth("this Google Drive connection is not signed in"))?;
        let tokens = self.client.refresh(&refresh).await?;
        // Google may hand back a new refresh token; the old one then stops
        // working, so the new one is kept before anything else.
        if let Some(rotated) = &tokens.refresh_token
            && rotated != &refresh
        {
            self.store.save(rotated).await?;
        }
        let fresh = cache(&tokens);
        let token = fresh.token.clone();
        *cached = Some(fresh);
        Ok(token)
    }

    /// Forgets an access token Drive just refused, so that the next
    /// [`access_token`](Self::access_token) fetches a new one. A token that
    /// has already been replaced is left alone.
    pub async fn invalidate(&self, refused: &Secret) {
        let mut cached = self.cached.lock().await;
        if cached
            .as_ref()
            .is_some_and(|current| &current.token == refused)
        {
            *cached = None;
        }
    }

    /// Signs out: revokes the grant at Google and forgets the tokens.
    ///
    /// The local tokens are forgotten even when Google cannot be reached,
    /// since the user asked to be signed out of *this device*; the error is
    /// still returned so the app can say the grant may live on at Google.
    ///
    /// # Errors
    ///
    /// `Unreachable` when the revocation did not reach Google.
    pub async fn sign_out(&self) -> Result<()> {
        *self.cached.lock().await = None;
        let refresh = self.store.load().await?;
        self.store.clear().await?;
        match refresh {
            Some(refresh) => self.client.revoke(&refresh).await,
            None => Ok(()),
        }
    }
}

fn cache(tokens: &TokenSet) -> Cached {
    Cached {
        token: tokens.access_token.clone(),
        good_until: Instant::now() + tokens.expires_in.saturating_sub(EXPIRY_MARGIN),
    }
}

/// Whether an error from signing in or refreshing means the user must sign
/// in again, as opposed to "try later".
#[must_use]
pub fn needs_sign_in(error: &Error) -> bool {
    error.kind() == ErrorKind::Auth
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const CLIENT: &str = "123456789012-abcdefghijklmnopqrstuvwxyz012345.apps.googleusercontent.com";

    fn client() -> OAuthClient {
        OAuthClient::new(OAuthConfig::new(CLIENT), reqwest::Client::new())
    }

    #[test]
    fn the_reversed_client_id_is_the_ios_scheme() {
        assert_eq!(
            reversed_client_id(CLIENT).unwrap(),
            "com.googleusercontent.apps.123456789012-abcdefghijklmnopqrstuvwxyz012345"
        );
        assert_eq!(
            reversed_client_id(&format!("  {CLIENT}\n")).unwrap(),
            "com.googleusercontent.apps.123456789012-abcdefghijklmnopqrstuvwxyz012345"
        );
        for bad in [
            "",
            "not a client id",
            ".apps.googleusercontent.com",
            "a.b.apps.googleusercontent.com",
            "abc.apps.googleusercontent.com.evil.example",
            "a/b.apps.googleusercontent.com",
        ] {
            assert_eq!(
                reversed_client_id(bad).unwrap_err().kind(),
                ErrorKind::Auth,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn redirect_addresses() {
        let client = client();
        assert_eq!(
            client.redirect_uri(&Redirect::ReversedClientId).unwrap(),
            "com.googleusercontent.apps.123456789012-abcdefghijklmnopqrstuvwxyz012345:/oauth2redirect"
        );
        assert_eq!(
            client
                .redirect_uri(&Redirect::Loopback { port: 49_152 })
                .unwrap(),
            "http://127.0.0.1:49152"
        );
        assert_eq!(
            client
                .redirect_uri(&Redirect::Custom("x.y:/z".to_owned()))
                .unwrap(),
            "x.y:/z"
        );
    }

    #[test]
    fn the_authorization_address_carries_pkce_and_no_secret() {
        let config = OAuthConfig::new(CLIENT).with_client_secret("GOCSPX-not-a-real-secret");
        let client = OAuthClient::new(config, reqwest::Client::new());
        let request = client
            .begin(
                &Redirect::Loopback { port: 8_123 },
                Some("someone@example.com"),
            )
            .unwrap();
        let url = reqwest::Url::parse(&request.url).unwrap();
        assert_eq!(
            format!(
                "{}://{}{}",
                url.scheme(),
                url.host_str().unwrap(),
                url.path()
            ),
            "https://accounts.google.com/o/oauth2/v2/auth"
        );
        let get = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        assert_eq!(get("client_id").as_deref(), Some(CLIENT));
        assert_eq!(
            get("redirect_uri").as_deref(),
            Some("http://127.0.0.1:8123")
        );
        assert_eq!(get("response_type").as_deref(), Some("code"));
        assert_eq!(get("scope").as_deref(), Some(DRIVE_SCOPE));
        assert_eq!(get("code_challenge_method").as_deref(), Some("S256"));
        assert_eq!(get("state").as_deref(), Some(request.state.as_str()));
        assert_eq!(get("login_hint").as_deref(), Some("someone@example.com"));
        // The secret and the verifier never go through the browser.
        assert_eq!(get("client_secret"), None);
        assert!(!request.url.contains("GOCSPX"));
        assert!(!request.url.contains(request.code_verifier.expose()));

        // RFC 7636: 43 to 128 unreserved characters, and the challenge is
        // the unpadded URL-safe base64 of the verifier's SHA-256.
        let verifier = request.code_verifier.expose();
        assert_eq!(verifier.len(), 43);
        assert!(
            verifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        );
        assert_eq!(
            get("code_challenge").unwrap(),
            BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes()))
        );
    }

    #[test]
    fn the_rfc_7636_example_challenge() {
        // RFC 7636 appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes())),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn every_sign_in_is_fresh() {
        let client = client();
        let a = client.begin(&Redirect::ReversedClientId, None).unwrap();
        let b = client.begin(&Redirect::ReversedClientId, None).unwrap();
        assert_ne!(a.state, b.state);
        assert_ne!(a.code_verifier, b.code_verifier);
        assert!(!a.url.contains("login_hint"));
    }

    #[test]
    fn the_redirect_is_checked_before_its_code_is_used() {
        let request = client().begin(&Redirect::ReversedClientId, None).unwrap();
        let state = &request.state;
        let good = format!(
            "{}?state={state}&code=4%2F0AbCd-EfGh&scope=https://www.googleapis.com/auth/drive",
            request.redirect_uri
        );
        assert_eq!(
            request.code_from_redirect(&good).unwrap().expose(),
            "4/0AbCd-EfGh"
        );
        // Only the query string, as a loopback listener sees it.
        assert_eq!(
            request
                .code_from_redirect(&format!("code=abc&state={state}"))
                .unwrap()
                .expose(),
            "abc"
        );
        // Someone else's state, or none.
        for forged in ["code=abc&state=wrong", "code=abc", ""] {
            assert_eq!(
                request.code_from_redirect(forged).unwrap_err().kind(),
                ErrorKind::Auth,
                "{forged:?}"
            );
        }
        // The user pressed Cancel.
        assert_eq!(
            request
                .code_from_redirect(&format!("error=access_denied&state={state}"))
                .unwrap_err()
                .kind(),
            ErrorKind::Cancelled
        );
        assert_eq!(
            request
                .code_from_redirect(&format!("error=invalid_scope&state={state}"))
                .unwrap_err()
                .kind(),
            ErrorKind::Auth
        );
        assert_eq!(
            request
                .code_from_redirect(&format!("state={state}"))
                .unwrap_err()
                .kind(),
            ErrorKind::Auth
        );
    }

    #[test]
    fn nothing_secret_is_printed() {
        let config = OAuthConfig::new(CLIENT).with_client_secret("GOCSPX-hush");
        let request = OAuthClient::new(config.clone(), reqwest::Client::new())
            .begin(&Redirect::ReversedClientId, None)
            .unwrap();
        let tokens = TokenSet {
            access_token: Secret::new("ya29.access"),
            expires_in: Duration::from_secs(3_599),
            refresh_token: Some(Secret::new("1//refresh")),
            scope: Some(DRIVE_SCOPE.to_owned()),
        };
        let printed = format!(
            "{config:?} {request:?} {tokens:?} {:?}",
            MemoryTokenStore::with_token("1//refresh")
        );
        for secret in [
            "GOCSPX-hush",
            "ya29.access",
            "1//refresh",
            "123456789012",
            request.code_verifier.expose(),
        ] {
            assert!(!printed.contains(secret), "{secret} in {printed}");
        }
    }

    #[test]
    fn granted_scopes_are_read() {
        let mut tokens = TokenSet {
            access_token: Secret::new("a"),
            expires_in: Duration::from_secs(1),
            refresh_token: None,
            scope: Some(format!("openid {DRIVE_SCOPE}")),
        };
        assert!(tokens.grants_drive());
        tokens.scope = Some("https://www.googleapis.com/auth/drive.file".to_owned());
        assert!(!tokens.grants_drive());
        tokens.scope = None;
        assert!(tokens.grants_drive());
    }

    #[test]
    fn token_endpoint_refusals_map_to_kinds() {
        let revoked = token_endpoint_error(
            400,
            br#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#,
        );
        assert_eq!(revoked.kind(), ErrorKind::Auth);
        assert!(!revoked.is_retryable() && needs_sign_in(&revoked));
        assert!(revoked.message().contains("invalid_grant"));
        assert_eq!(
            token_endpoint_error(401, br#"{"error":"invalid_client"}"#).kind(),
            ErrorKind::Auth
        );
        let down = token_endpoint_error(503, b"");
        assert_eq!(down.kind(), ErrorKind::Unreachable);
        assert!(down.is_retryable() && !needs_sign_in(&down));
        assert_eq!(token_endpoint_error(429, b"").kind(), ErrorKind::Quota);
    }
}

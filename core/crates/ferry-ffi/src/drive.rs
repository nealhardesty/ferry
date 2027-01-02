//! Google Drive: signing in, and opening a Drive connection (SPEC §8.5,
//! ARCHITECTURE §7.5, §9.2).
//!
//! The user brings their own Google client (decision D-10). Its ID is
//! given at run time and kept in the app's secret store beside the
//! account's refresh token: `account.<id>.client` and
//! `account.<id>.token`. Neither is ever in the database, in a log, in
//! an event or in a record this crate returns.
//!
//! Signing in has two halves, because a browser sits between them:
//!
//! 1. [`Core::begin_drive_sign_in`] makes the address to open. The app
//!    opens it in the system's sign-in sheet, the command-line tool in
//!    the browser.
//! 2. [`Core::complete_drive_sign_in`] takes the address Google sent the
//!    browser back to, checks it answers *that* request, exchanges its
//!    code, keeps the refresh token and records the account.
//!
//! Android may end the app while the browser is in front. A sign-in begun
//! with [`DriveSignInDraft::keep`] is therefore also in the secret store,
//! one at a time and for ten minutes at most, and
//! [`Core::resume_drive_sign_in`] picks it up in the next process.
//!
//! The backend sits behind the `drive` feature. Without it every call
//! here answers `Unsupported`, code `store.backend.not-built`.

use std::fmt;
use std::sync::Arc;

use serde::Serialize;

use crate::accounts::AccountRecord;
use crate::core::Core;
use crate::error::FerryError;
use crate::runtime;

/// How Google hands the browser back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum DriveRedirect {
    /// The custom scheme made by reversing the client ID. What an
    /// iOS-type client uses: the app passes
    /// [`DriveSignIn::callback_scheme`] to its sign-in sheet.
    ReversedClientId,
    /// `http://127.0.0.1:<port>`, where the caller is listening. What a
    /// Desktop-type client uses; Google refuses it for iOS-type clients.
    Loopback {
        /// The port the caller is listening on.
        port: u16,
    },
    /// Any other redirect address, in full.
    Custom {
        /// The address.
        uri: String,
    },
}

/// A sign-in to begin.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct DriveSignInDraft {
    /// The user's own Google client ID, ending
    /// `.apps.googleusercontent.com`. Empty to sign in again with the
    /// client `account_id` already has.
    pub client_id: String,
    /// Only for a Desktop-type client. iOS-type clients have none.
    #[uniffi(default = None)]
    pub client_secret: Option<String>,
    /// How Google hands the browser back.
    pub redirect: DriveRedirect,
    /// The account to sign in again. `None` makes a new account.
    #[uniffi(default = None)]
    pub account_id: Option<i64>,
    /// An address to fill in on Google's page.
    #[uniffi(default = None)]
    pub login_hint: Option<String>,
    /// Keeps the sign-in in the secret store until it ends, so that it can
    /// be finished after the app was ended behind the browser
    /// ([`Core::resume_drive_sign_in`]). One is kept at a time, for ten
    /// minutes at most; beginning another forgets the one before.
    #[uniffi(default = false)]
    pub keep: bool,
}

impl fmt::Debug for DriveSignInDraft {
    /// Never prints the client.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DriveSignInDraft")
            .field("redirect", &self.redirect)
            .field("account_id", &self.account_id)
            .finish_non_exhaustive()
    }
}

/// A sign-in that has begun: what to open, and what to wait for.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct DriveSignIn {
    /// Names this sign-in to [`Core::complete_drive_sign_in`].
    pub id: u64,
    /// The address to open in the browser.
    pub url: String,
    /// The address Google will send the browser back to.
    pub redirect_uri: String,
    /// The scheme of `redirect_uri` when it is the app's own: what
    /// `ASWebAuthenticationSession` is told to wait for.
    pub callback_scheme: Option<String>,
}

impl fmt::Debug for DriveSignIn {
    /// The address names the client, so it is not printed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DriveSignIn")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Who a Drive account is, and how much room it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DriveAccountInfo {
    /// The account's address.
    pub email: Option<String>,
    /// The account's name.
    pub display_name: Option<String>,
    /// Bytes in use, across everything that shares the allowance.
    pub used: Option<u64>,
    /// The allowance in bytes. `None` when it has no limit.
    pub total: Option<u64>,
}

/// The secret-store name of an account's Google client.
pub(crate) fn client_secret_name(account_id: i64) -> String {
    format!("account.{account_id}.client")
}

/// The custom scheme an iOS app registers for a client ID: its parts
/// reversed (`123-abc.apps.googleusercontent.com` gives
/// `com.googleusercontent.apps.123-abc`).
///
/// # Errors
///
/// `Auth` when `client_id` is not a Google client ID; `Unsupported`, code
/// `store.backend.not-built`, without the Drive backend.
#[uniffi::export]
pub fn drive_callback_scheme(client_id: String) -> Result<String, FerryError> {
    imp::callback_scheme(&client_id)
}

#[uniffi::export]
impl Core {
    /// Begins a sign-in to Google Drive and returns the address to open.
    /// Nothing is recorded until [`Core::complete_drive_sign_in`].
    ///
    /// # Errors
    ///
    /// `Auth`, code `drive.client.missing`, when no client ID was given
    /// and the account has none; `Auth` for a client ID that is not one;
    /// `NotFound` for an account that does not exist.
    pub async fn begin_drive_sign_in(
        &self,
        draft: DriveSignInDraft,
    ) -> Result<DriveSignIn, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            imp::begin(&shared, draft).await
        })
        .await
    }

    /// Finishes a sign-in with the address Google sent the browser back
    /// to (the whole address, or only its query). The refresh token and
    /// the client go to the secret store; the account is recorded, named
    /// for its address, and returned.
    ///
    /// # Errors
    ///
    /// `Cancelled` when the user declined; `Auth` when Google refused,
    /// when the redirect does not answer this sign-in, or when Google
    /// gave no refresh token; `Auth`, code `drive.sign-in.expired`, for a
    /// kept sign-in answered after its ten minutes; `NotFound`, code
    /// `drive.sign-in.unknown`, for a sign-in that was never begun or is
    /// already finished.
    pub async fn complete_drive_sign_in(
        &self,
        sign_in_id: u64,
        redirect_url: String,
    ) -> Result<AccountRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            imp::complete(&shared, sign_in_id, &redirect_url).await
        })
        .await
    }

    /// The sign-in that was begun with [`DriveSignInDraft::keep`] and is
    /// still waiting for its answer, also when the process that began it is
    /// gone. `None` when there is none, or its ten minutes are over: it is
    /// then forgotten.
    ///
    /// # Errors
    ///
    /// Whatever the secret store returns.
    pub async fn resume_drive_sign_in(&self) -> Result<Option<DriveSignIn>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            imp::resume(&shared).await
        })
        .await
    }

    /// Forgets a sign-in that will not be finished: the sheet was closed.
    pub fn cancel_drive_sign_in(&self, sign_in_id: u64) {
        imp::cancel(&self.shared, sign_in_id);
    }

    /// Signs an account out of this device: the grant is revoked at
    /// Google and the refresh token forgotten. The account, its client
    /// and its connections stay, marked as needing sign-in.
    ///
    /// The token is forgotten even when Google cannot be reached; the
    /// error then says the grant may live on at Google.
    ///
    /// # Errors
    ///
    /// `Unreachable` when the revocation did not reach Google.
    pub async fn drive_sign_out(&self, account_id: i64) -> Result<AccountRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            imp::sign_out(&shared, account_id).await
        })
        .await
    }

    /// Whether an account must sign in again: it has no token, or Google
    /// refuses the one it has. Asks Google, and records the answer on the
    /// account.
    ///
    /// # Errors
    ///
    /// `Unreachable` when Google cannot be asked: that is not "sign in
    /// again".
    pub async fn drive_needs_sign_in(&self, account_id: i64) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            imp::needs_sign_in(&shared, account_id).await
        })
        .await
    }

    /// Who the account is at Google and how much room it has. The
    /// cheapest request that proves the sign-in works.
    ///
    /// # Errors
    ///
    /// `Auth` when it must sign in again; `Unreachable`.
    pub async fn drive_account_info(
        &self,
        account_id: i64,
    ) -> Result<DriveAccountInfo, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            imp::info(&shared, account_id).await
        })
        .await
    }
}

pub(crate) use imp::Drive;
#[cfg(feature = "drive")]
pub(crate) use imp::settle_cut_short;

#[cfg(feature = "drive")]
mod imp {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};

    use ferry_db::{AccountId, AccountSpec, AccountState};
    use ferry_store::backend::drive::oauth::{
        AuthorizationRequest, DRIVE_SCOPE, Endpoints, OAuthConfig, Redirect, Secret, TokenStore,
        reversed_client_id,
    };
    use ferry_store::backend::drive::{DriveConfig, DriveConnection, DriveStore};
    use ferry_store::{Abilities, RelPath, Store};
    use serde::{Deserialize, Serialize};

    use super::{
        DriveAccountInfo, DriveRedirect, DriveSignIn, DriveSignInDraft, client_secret_name,
    };
    use crate::accounts::AccountRecord;
    use crate::connections::DriveSettings;
    use crate::convert::now_ms;
    use crate::core::Shared;
    use crate::error::{ErrorKind, FerryError};
    use crate::events::{Definition, Event};
    use crate::registry::account_secret;
    use crate::services::SecretStore;

    /// The secret-store name of the one sign-in that is kept.
    const KEPT: &str = "drive.sign-in";
    /// How long a kept sign-in can be answered.
    const KEPT_FOR_MS: i64 = 10 * 60 * 1000;

    /// A sign-in between its two halves.
    struct Pending {
        config: OAuthConfig,
        request: AuthorizationRequest,
        account: Option<i64>,
        /// When a kept sign-in ends. `None`: it is only in memory.
        kept_until: Option<i64>,
    }

    impl Pending {
        fn started(&self, id: u64) -> Result<DriveSignIn, FerryError> {
            let reversed = reversed_client_id(&self.config.client_id)?;
            let own = self
                .request
                .redirect_uri
                .split_once(':')
                .is_some_and(|(scheme, _)| scheme == reversed);
            Ok(DriveSignIn {
                id,
                url: self.request.url.clone(),
                redirect_uri: self.request.redirect_uri.clone(),
                callback_scheme: own.then_some(reversed),
            })
        }
    }

    /// A kept sign-in as the secret store holds it. No `Debug`: all of it
    /// is secret.
    #[derive(Serialize, Deserialize)]
    struct Kept {
        client: StoredClient,
        url: String,
        redirect_uri: String,
        state: String,
        code_verifier: String,
        account: Option<i64>,
        until_ms: i64,
    }

    /// The Drive side of the core: sign-ins in progress, and one
    /// connection for each signed-in account, shared by its locations so
    /// that they share one access token.
    #[derive(Default)]
    pub(crate) struct Drive {
        next: AtomicU64,
        pending: Mutex<HashMap<u64, Pending>>,
        /// Held while the kept sign-in is written or removed, so that
        /// forgetting one never removes the next.
        keeping: tokio::sync::Mutex<()>,
        connections: Mutex<HashMap<i64, DriveConnection>>,
        /// Where Google is. `None`: at Google. Tests point it at a fake.
        base: Mutex<Option<String>>,
    }

    impl std::fmt::Debug for Drive {
        /// Holds clients and requests in flight: nothing of it is printed.
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Drive").finish_non_exhaustive()
        }
    }

    fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl Drive {
        /// Forgets an account's connection: it signed out or was removed.
        pub(crate) fn forget(&self, account_id: i64) {
            locked(&self.connections).remove(&account_id);
        }

        #[cfg(test)]
        pub(crate) fn point_at(&self, base: &str) {
            *locked(&self.base) = Some(base.trim_end_matches('/').to_owned());
        }
    }

    /// The client as the secret store keeps it.
    #[derive(Serialize, Deserialize)]
    struct StoredClient {
        client_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_secret: Option<String>,
    }

    impl StoredClient {
        fn of(config: &OAuthConfig) -> Self {
            Self {
                client_id: config.client_id.clone(),
                client_secret: config
                    .client_secret
                    .as_ref()
                    .map(|secret| secret.expose().to_owned()),
            }
        }
    }

    /// An account's refresh token, in the app's secret store.
    struct SecretTokens {
        secrets: Arc<dyn SecretStore>,
        name: String,
    }

    impl std::fmt::Debug for SecretTokens {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SecretTokens").finish_non_exhaustive()
        }
    }

    #[async_trait::async_trait]
    impl TokenStore for SecretTokens {
        async fn load(&self) -> ferry_store::Result<Option<Secret>> {
            let found = self
                .secrets
                .get(self.name.clone())
                .await
                .map_err(|error| crate::ops::store_error(&error))?;
            Ok(found.filter(|token| !token.is_empty()).map(Secret::new))
        }

        async fn save(&self, refresh_token: &Secret) -> ferry_store::Result<()> {
            self.secrets
                .set(self.name.clone(), refresh_token.expose().to_owned())
                .await
                .map_err(|error| crate::ops::store_error(&error))
        }

        async fn clear(&self) -> ferry_store::Result<()> {
            self.secrets
                .delete(self.name.clone())
                .await
                .map_err(|error| crate::ops::store_error(&error))
        }
    }

    pub(super) fn callback_scheme(client_id: &str) -> Result<String, FerryError> {
        Ok(reversed_client_id(client_id)?)
    }

    fn missing_client() -> FerryError {
        FerryError::new(ErrorKind::Auth, "drive.client.missing")
            .with_message("this account has no Google client ID; sign in with one")
    }

    /// A stand-in for Google that a debug build is told of by a file in the
    /// app's own folder, for trying the whole app without Google. Only on
    /// this device. A release build has none of this, not even the name:
    /// `make android-verify` looks for it.
    #[cfg(debug_assertions)]
    fn stand_in(support_dir: &str) -> Option<String> {
        let file = std::path::Path::new(support_dir).join("drive-stand-in");
        let text = std::fs::read_to_string(file).ok()?;
        let port: u16 = text
            .trim()
            .strip_prefix("http://127.0.0.1:")?
            .parse()
            .ok()?;
        Some(format!("http://127.0.0.1:{port}"))
    }

    #[cfg(not(debug_assertions))]
    fn stand_in(_: &str) -> Option<String> {
        None
    }

    impl Shared {
        /// Where Google is, when it is not at Google.
        fn drive_base(&self) -> Option<String> {
            locked(&self.drive.base)
                .clone()
                .or_else(|| stand_in(&self.config.support_dir))
        }

        /// Forgets the kept sign-in, if it is the one with this state.
        async fn forget_kept(&self, state: &str) -> Result<(), FerryError> {
            let _one = self.drive.keeping.lock().await;
            let secrets = &self.services.secrets;
            let Some(text) = secrets.get(KEPT.to_owned()).await? else {
                return Ok(());
            };
            if serde_json::from_str::<Kept>(&text).is_ok_and(|kept| kept.state != state) {
                return Ok(());
            }
            secrets.delete(KEPT.to_owned()).await
        }

        fn oauth_config(&self, client_id: &str, client_secret: Option<&str>) -> OAuthConfig {
            let mut config = OAuthConfig::new(client_id);
            if let Some(secret) = client_secret {
                config = config.with_client_secret(secret);
            }
            if let Some(base) = self.drive_base().as_deref() {
                config = config.with_endpoints(Endpoints::under(base));
            }
            config
        }

        /// The client an account signs in as, from the secret store.
        async fn stored_client(&self, account_id: i64) -> Result<OAuthConfig, FerryError> {
            let text = self
                .services
                .secrets
                .get(client_secret_name(account_id))
                .await?
                .ok_or_else(missing_client)?;
            let stored: StoredClient = serde_json::from_str(&text).map_err(|_| missing_client())?;
            Ok(self.oauth_config(&stored.client_id, stored.client_secret.as_deref()))
        }

        fn connect(
            &self,
            account_id: i64,
            config: OAuthConfig,
        ) -> Result<DriveConnection, FerryError> {
            let tokens = Arc::new(SecretTokens {
                secrets: Arc::clone(&self.services.secrets),
                name: account_secret(account_id),
            });
            let mut builder = DriveConnection::builder(config, tokens);
            if let Some(base) = self.drive_base().as_deref() {
                builder = builder.base_urls(
                    format!("{base}/drive/v3"),
                    format!("{base}/upload/drive/v3"),
                );
            }
            Ok(builder.build()?)
        }

        /// The one connection of an account, made on first use.
        async fn drive_connection(&self, account_id: i64) -> Result<DriveConnection, FerryError> {
            if let Some(connection) = locked(&self.drive.connections).get(&account_id) {
                return Ok(connection.clone());
            }
            self.db.account(AccountId(account_id))?;
            let config = self.stored_client(account_id).await?;
            let connection = self.connect(account_id, config)?;
            Ok(locked(&self.drive.connections)
                .entry(account_id)
                .or_insert(connection)
                .clone())
        }

        /// The store of a Drive connection, rooted at `root` below the
        /// connection's own folder.
        pub(crate) async fn open_drive(
            &self,
            account_id: Option<i64>,
            drive: &DriveSettings,
            root: &RelPath,
            _probed: Option<Abilities>,
        ) -> Result<Arc<dyn Store>, FerryError> {
            let account_id = account_id.ok_or_else(|| {
                FerryError::new(ErrorKind::Auth, "connection.drive.account.missing")
                    .with_message("this Google Drive connection has no account; sign in first")
            })?;
            let connection = self.drive_connection(account_id).await?;
            let mut config = DriveConfig::default();
            if let Some(folder) = drive
                .root_folder_id
                .as_deref()
                .map(str::trim)
                .filter(|folder| !folder.is_empty())
            {
                config = config.at_folder(folder);
            }
            let store = DriveStore::new(connection, config);
            if root.is_root() {
                return Ok(Arc::new(store));
            }
            // A location below the top is a folder found by its path once,
            // here, and held by its ID from then on.
            Ok(Arc::new(store.subfolder(root).await?))
        }

        fn account_changed(&self) {
            self.bus.emit(Event::DefinitionsChanged {
                what: Definition::Accounts,
            });
        }
    }

    pub(super) async fn begin(
        shared: &Arc<Shared>,
        draft: DriveSignInDraft,
    ) -> Result<DriveSignIn, FerryError> {
        let config = if draft.client_id.trim().is_empty() {
            let account = draft.account_id.ok_or_else(missing_client)?;
            shared.db.account(AccountId(account))?;
            shared.stored_client(account).await?
        } else {
            if let Some(account) = draft.account_id {
                shared.db.account(AccountId(account))?;
            }
            shared.oauth_config(&draft.client_id, draft.client_secret.as_deref())
        };
        let redirect = match &draft.redirect {
            DriveRedirect::ReversedClientId => Redirect::ReversedClientId,
            DriveRedirect::Loopback { port } => Redirect::Loopback { port: *port },
            DriveRedirect::Custom { uri } => Redirect::Custom(uri.clone()),
        };
        let connection = shared.connect(0, config.clone())?;
        let request = connection
            .authorizer()
            .client()
            .begin(&redirect, draft.login_hint.as_deref())?;
        let id = shared.drive.next.fetch_add(1, Ordering::Relaxed) + 1;
        let pending = Pending {
            config,
            request,
            account: draft.account_id,
            kept_until: draft.keep.then(|| now_ms() + KEPT_FOR_MS),
        };
        let started = pending.started(id)?;
        if let Some(until_ms) = pending.kept_until {
            keep(shared, &pending, until_ms).await?;
        }
        locked(&shared.drive.pending).insert(id, pending);
        Ok(started)
    }

    /// Puts a sign-in in the secret store in place of the one before,
    /// which can then no longer be finished.
    async fn keep(shared: &Shared, pending: &Pending, until_ms: i64) -> Result<(), FerryError> {
        let kept = Kept {
            client: StoredClient::of(&pending.config),
            url: pending.request.url.clone(),
            redirect_uri: pending.request.redirect_uri.clone(),
            state: pending.request.state.clone(),
            code_verifier: pending.request.code_verifier.expose().to_owned(),
            account: pending.account,
            until_ms,
        };
        let text = serde_json::to_string(&kept)
            .map_err(|error| FerryError::internal("drive.sign-in.unwritable", error))?;
        let _one = shared.drive.keeping.lock().await;
        locked(&shared.drive.pending).retain(|_, pending| pending.kept_until.is_none());
        shared.services.secrets.set(KEPT.to_owned(), text).await
    }

    pub(super) async fn resume(shared: &Arc<Shared>) -> Result<Option<DriveSignIn>, FerryError> {
        let _one = shared.drive.keeping.lock().await;
        let secrets = &shared.services.secrets;
        let Some(text) = secrets.get(KEPT.to_owned()).await? else {
            return Ok(None);
        };
        let now = now_ms();
        // A clock that was set back must not lengthen its life either.
        let Some(kept) = serde_json::from_str::<Kept>(&text)
            .ok()
            .filter(|kept| kept.until_ms > now && kept.until_ms <= now + KEPT_FOR_MS)
        else {
            locked(&shared.drive.pending).retain(|_, pending| pending.kept_until.is_none());
            secrets.delete(KEPT.to_owned()).await?;
            return Ok(None);
        };
        // Still in this process: the same one, under the same number.
        if let Some((id, pending)) = locked(&shared.drive.pending)
            .iter()
            .find(|(_, pending)| pending.request.state == kept.state)
        {
            return pending.started(*id).map(Some);
        }
        let pending = Pending {
            config: shared
                .oauth_config(&kept.client.client_id, kept.client.client_secret.as_deref()),
            request: AuthorizationRequest {
                url: kept.url,
                redirect_uri: kept.redirect_uri,
                state: kept.state,
                code_verifier: Secret::new(kept.code_verifier),
            },
            account: kept.account,
            kept_until: Some(kept.until_ms),
        };
        let id = shared.drive.next.fetch_add(1, Ordering::Relaxed) + 1;
        let started = pending.started(id)?;
        locked(&shared.drive.pending).insert(id, pending);
        Ok(Some(started))
    }

    pub(super) fn cancel(shared: &Arc<Shared>, sign_in_id: u64) {
        let cancelled = locked(&shared.drive.pending).remove(&sign_in_id);
        let Some(pending) = cancelled.filter(|pending| pending.kept_until.is_some()) else {
            return;
        };
        let shared = Arc::clone(shared);
        if let Ok(runtime) = crate::runtime::handle() {
            // What cannot be removed ends by itself in ten minutes.
            runtime.spawn(async move { shared.forget_kept(&pending.request.state).await });
        }
    }

    /// Where it is written down that an account is being signed in to.
    fn signing_in(account_id: i64) -> String {
        format!("drive.signing-in.{account_id}")
    }

    /// Before anything runs: an account whose sign-in was cut short after
    /// Google answered may be another person's by now (SPEC §6.19). Who it
    /// is was not written down, so it is not known until the next sign-in.
    pub(crate) fn settle_cut_short(db: &ferry_db::Db) -> Result<(), FerryError> {
        for account in db.accounts()? {
            let mark = signing_in(account.id.0);
            if db.meta(&mark)?.is_some_and(|mark| !mark.is_empty()) {
                let spec = AccountSpec {
                    login: None,
                    ..account.spec.clone()
                };
                db.redirect_account(account.id, &spec, now_ms())?;
                db.set_meta(&mark, "")?;
            }
        }
        Ok(())
    }

    pub(super) async fn complete(
        shared: &Arc<Shared>,
        sign_in_id: u64,
        redirect_url: &str,
    ) -> Result<AccountRecord, FerryError> {
        let unknown = || {
            FerryError::new(ErrorKind::NotFound, "drive.sign-in.unknown")
                .with_message("that sign-in was never begun, or is already finished")
        };
        // Checked against the request before anything is recorded. A
        // redirect that answers some other request is refused and leaves
        // this sign-in waiting for its own; a refusal at Google ends it.
        let request = locked(&shared.drive.pending)
            .get(&sign_in_id)
            .map(|pending| pending.request.clone())
            .ok_or_else(unknown)?;
        // The state is random and safe in an address, so it is never
        // written another way there.
        let answers = redirect_url
            .split(['?', '&', '#'])
            .any(|part| part.strip_prefix("state=") == Some(request.state.as_str()));
        let code = request.code_from_redirect(redirect_url);
        if !answers {
            return Err(code.err().map_or_else(unknown, Into::into));
        }
        // Answered, whatever the answer: it cannot be answered again.
        let pending = locked(&shared.drive.pending)
            .remove(&sign_in_id)
            .ok_or_else(unknown)?;
        if let Some(until_ms) = pending.kept_until {
            shared.forget_kept(&pending.request.state).await?;
            if until_ms <= now_ms() {
                return Err(FerryError::new(ErrorKind::Auth, "drive.sign-in.expired")
                    .with_message("the sign-in was answered too late; sign in again"));
            }
        }
        let code = code?;
        let spec = |name: &str, login: Option<String>, secret_ref: Option<String>| AccountSpec {
            kind: ferry_db::AccountKind::Google,
            display_name: name.to_owned(),
            login,
            secret_ref,
            scopes: vec![DRIVE_SCOPE.to_owned()],
        };
        let (account, created) = match pending.account {
            Some(id) => (shared.db.account(AccountId(id))?, false),
            None => (
                shared
                    .db
                    .create_account(&spec("Google Drive", None, None), now_ms())?,
                true,
            ),
        };
        let id = account.id.0;
        let secrets = &shared.services.secrets;
        // What a failure below must not leave behind for a new account.
        let undo = || async {
            if created {
                let _ = secrets.delete(account_secret(id)).await;
                let _ = secrets.delete(client_secret_name(id)).await;
                let _ = shared.db.delete_account(account.id);
            }
        };
        // Who signs in is known only afterwards, and may be another person
        // with another Drive (SPEC §6.19): no run begins or goes on until
        // it is. A sign-in that fails lets them start again.
        let through = ferry_db::Through::Account(account.id);
        let still = shared.still_through(through).await?;
        let connection = match shared.connect(id, pending.config.clone()) {
            Ok(connection) => connection,
            Err(error) => {
                undo().await;
                return Err(error);
            }
        };
        // From here the token may be another person's, and what was learned
        // and queued is still the one before's: written down, in case the
        // app ends before the two are put right together.
        if !created {
            shared.db.set_meta(&signing_in(id), "1")?;
        }
        if let Err(error) = connection
            .authorizer()
            .complete_sign_in(&pending.request, &code)
            .await
        {
            let _ = shared.db.set_meta(&signing_in(id), "");
            undo().await;
            return Err(error.into());
        }
        // Who it is, to name the account by. Not knowing is not a failure.
        // Before anything below can fail: the new sign-in is already the one
        // in use.
        let who = connection.account().await.ok();
        let email = who.as_ref().and_then(|who| who.email.clone());
        let name = match (&email, created) {
            (Some(email), _) => email.clone(),
            (None, true) => "Google Drive".to_owned(),
            (None, false) => account.display_name.clone(),
        };
        let same = match (&email, &account.login) {
            (Some(now), Some(before)) => now.eq_ignore_ascii_case(before),
            // Not known: taken for another person's.
            _ => false,
        };
        // One that is not known is not written down as the one before.
        let login = email;
        let spec = spec(&name, login, Some(account_secret(id)));
        if same {
            shared.db.update_account(account.id, &spec, now_ms())?;
            drop(still);
        } else {
            shared
                .lead_elsewhere(still, through, || {
                    locked(&shared.drive.connections).insert(id, connection.clone());
                    Ok(shared.db.redirect_account(account.id, &spec, now_ms())?)
                })
                .await?;
        }
        if !created {
            shared.db.set_meta(&signing_in(id), "")?;
        }
        // Google gives a refresh token on the first consent. Without one
        // the sign-in would last an hour and then fail in a sync.
        let kept = secrets
            .get(account_secret(id))
            .await?
            .is_some_and(|t| !t.is_empty());
        if !kept {
            undo().await;
            return Err(
                FerryError::new(ErrorKind::Auth, "drive.sign-in.no-refresh-token").with_message(
                    "Google gave no refresh token. Remove Ferry's access in the Google account's \
                     security settings and sign in again",
                ),
            );
        }
        let stored = StoredClient::of(&pending.config);
        let text = serde_json::to_string(&stored)
            .map_err(|error| FerryError::internal("drive.client.unwritable", error))?;
        if let Err(error) = secrets.set(client_secret_name(id), text).await {
            undo().await;
            return Err(error);
        }
        shared
            .db
            .set_account_state(account.id, AccountState::Ok, now_ms())?;
        locked(&shared.drive.connections).insert(id, connection);
        shared.account_changed();
        Ok(AccountRecord::from(&shared.db.account(account.id)?))
    }

    pub(super) async fn sign_out(
        shared: &Arc<Shared>,
        account_id: i64,
    ) -> Result<AccountRecord, FerryError> {
        let account = shared.db.account(AccountId(account_id))?;
        let revoked = match shared.drive_connection(account_id).await {
            Ok(connection) => connection.authorizer().sign_out().await.map_err(Into::into),
            // No client to revoke with: forget the token all the same.
            Err(error) => shared
                .services
                .secrets
                .delete(account_secret(account_id))
                .await
                .and(Err(error))
                .or_else(|error: FerryError| {
                    if error.detail().code == "drive.client.missing" {
                        Ok(())
                    } else {
                        Err(error)
                    }
                }),
        };
        shared.drive.forget(account_id);
        shared
            .db
            .set_account_state(account.id, AccountState::NeedsSignIn, now_ms())?;
        shared.account_changed();
        revoked?;
        Ok(AccountRecord::from(&shared.db.account(account.id)?))
    }

    pub(super) async fn needs_sign_in(
        shared: &Arc<Shared>,
        account_id: i64,
    ) -> Result<bool, FerryError> {
        let account = shared.db.account(AccountId(account_id))?;
        let answer = match shared.drive_connection(account_id).await {
            Ok(connection) => connection.authorizer().access_token().await.map(|_| ()),
            Err(error) if error.kind() == ErrorKind::Auth => {
                Err(ferry_store::Error::auth("no client"))
            }
            Err(error) => return Err(error),
        };
        let needs = match answer {
            Ok(()) => false,
            Err(error) if ferry_store::backend::drive::oauth::needs_sign_in(&error) => true,
            Err(error) => return Err(error.into()),
        };
        let state = if needs {
            AccountState::NeedsSignIn
        } else {
            AccountState::Ok
        };
        if account.state != state {
            shared.db.set_account_state(account.id, state, now_ms())?;
            shared.account_changed();
        }
        Ok(needs)
    }

    pub(super) async fn info(
        shared: &Arc<Shared>,
        account_id: i64,
    ) -> Result<DriveAccountInfo, FerryError> {
        let who = shared.drive_connection(account_id).await?.account().await?;
        Ok(DriveAccountInfo {
            email: who.email,
            display_name: who.display_name,
            used: who.usage.used,
            total: who.usage.total,
        })
    }
}

#[cfg(not(feature = "drive"))]
mod imp {
    use std::sync::Arc;

    use ferry_store::{Abilities, RelPath, Store};

    use super::{DriveAccountInfo, DriveSignIn, DriveSignInDraft};
    use crate::accounts::AccountRecord;
    use crate::backends::not_built;
    use crate::connections::DriveSettings;
    use crate::core::Shared;
    use crate::error::FerryError;

    const WHAT: &str = "Google Drive";

    /// Nothing: this build has no Drive backend.
    #[derive(Debug, Default)]
    pub(crate) struct Drive {
        _nothing: (),
    }

    impl Drive {
        pub(crate) fn forget(&self, _: i64) {}
    }

    impl Shared {
        #[allow(clippy::unused_async)]
        pub(crate) async fn open_drive(
            &self,
            _: Option<i64>,
            _: &DriveSettings,
            _: &RelPath,
            _: Option<Abilities>,
        ) -> Result<Arc<dyn Store>, FerryError> {
            Err(not_built(WHAT))
        }
    }

    pub(super) fn callback_scheme(_: &str) -> Result<String, FerryError> {
        Err(not_built(WHAT))
    }

    #[allow(clippy::unused_async)]
    pub(super) async fn begin(
        _: &Arc<Shared>,
        _: DriveSignInDraft,
    ) -> Result<DriveSignIn, FerryError> {
        Err(not_built(WHAT))
    }

    #[allow(clippy::unused_async)]
    pub(super) async fn resume(_: &Arc<Shared>) -> Result<Option<DriveSignIn>, FerryError> {
        Err(not_built(WHAT))
    }

    pub(super) fn cancel(_: &Arc<Shared>, _: u64) {}

    #[allow(clippy::unused_async)]
    pub(super) async fn complete(
        _: &Arc<Shared>,
        _: u64,
        _: &str,
    ) -> Result<AccountRecord, FerryError> {
        Err(not_built(WHAT))
    }

    #[allow(clippy::unused_async)]
    pub(super) async fn sign_out(_: &Arc<Shared>, _: i64) -> Result<AccountRecord, FerryError> {
        Err(not_built(WHAT))
    }

    #[allow(clippy::unused_async)]
    pub(super) async fn needs_sign_in(_: &Arc<Shared>, _: i64) -> Result<bool, FerryError> {
        Err(not_built(WHAT))
    }

    #[allow(clippy::unused_async)]
    pub(super) async fn info(_: &Arc<Shared>, _: i64) -> Result<DriveAccountInfo, FerryError> {
        Err(not_built(WHAT))
    }
}

#[cfg(all(test, feature = "drive"))]
mod tests;

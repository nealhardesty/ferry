//! Accounts: a sign-in with Google or GitHub (ARCHITECTURE §9.2; SPEC §8.5,
//! SPEC §11.4).
//!
//! An account is who the user is at a service; connections sign in through
//! it. Its tokens live in the app's secret store under `account.<id>.token`
//! and are never returned.
//!
//! Signing in to Google is in `drive.rs`: it makes the account, and keeps
//! its refresh token and its client where this module says. Here an
//! account is recorded by hand (a GitHub token), listed and removed.

use std::fmt;
use std::sync::Arc;

use ferry_db::{AccountId, AccountSpec};
use serde::Serialize;

use crate::convert::now_ms;
use crate::core::Core;
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::registry::account_secret;
use crate::runtime;

/// Who an account is with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    /// Google, for Drive (SPEC §8.5).
    Google,
    /// GitHub (SPEC §11.4).
    GitHub,
}

/// Whether an account's sign-in still works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    /// Signed in.
    Ok,
    /// The service refused the saved sign-in; the user must sign in again.
    NeedsSignIn,
}

/// An account to record.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountDraft {
    /// Who it is with.
    pub kind: AccountKind,
    /// The name shown in the interface.
    pub display_name: String,
    /// The account's own name for itself: an address or a user name.
    #[uniffi(default = None)]
    pub login: Option<String>,
    /// The scopes that were granted.
    #[uniffi(default = [])]
    pub scopes: Vec<String>,
    /// The token to keep for it. It goes to the app's secret store and
    /// nowhere else.
    #[uniffi(default = None)]
    pub token: Option<String>,
}

impl fmt::Debug for AccountDraft {
    /// Never prints the token.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountDraft")
            .field("kind", &self.kind)
            .field("display_name", &self.display_name)
            .field("login", &self.login)
            .field("scopes", &self.scopes)
            .field("token", &self.token.as_ref().map(|_| "***"))
            .finish()
    }
}

/// A signed-in account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AccountRecord {
    /// Its ID.
    pub id: i64,
    /// Who it is with.
    pub kind: AccountKind,
    /// The name shown in the interface.
    pub display_name: String,
    /// The account's own name for itself.
    pub login: Option<String>,
    /// The scopes that were granted.
    pub scopes: Vec<String>,
    /// Whether the sign-in still works.
    pub state: AccountState,
    /// Whether a token is stored for it. The token is never returned.
    pub has_token: bool,
    /// When it was added, in Unix milliseconds.
    pub created_ms: i64,
    /// When it last changed, in Unix milliseconds.
    pub updated_ms: i64,
    /// GitHub: the no-reply address commits are made with unless Settings
    /// or the repository says otherwise (SPEC §11.1).
    #[uniffi(default = None)]
    pub commit_email: Option<String>,
}

impl From<&ferry_db::Account> for AccountRecord {
    fn from(account: &ferry_db::Account) -> Self {
        Self {
            id: account.id.0,
            kind: match account.kind {
                ferry_db::AccountKind::Google => AccountKind::Google,
                ferry_db::AccountKind::GitHub => AccountKind::GitHub,
            },
            display_name: account.display_name.clone(),
            login: account.login.clone(),
            scopes: account.scopes.clone(),
            state: match account.state {
                ferry_db::AccountState::Ok => AccountState::Ok,
                ferry_db::AccountState::NeedsSignIn => AccountState::NeedsSignIn,
            },
            has_token: account.secret_ref.is_some(),
            created_ms: account.created_at,
            updated_ms: account.updated_at,
            commit_email: account.commit_email.clone(),
        }
    }
}

fn spec_from(draft: &AccountDraft, secret_ref: Option<String>) -> AccountSpec {
    AccountSpec {
        kind: match draft.kind {
            AccountKind::Google => ferry_db::AccountKind::Google,
            AccountKind::GitHub => ferry_db::AccountKind::GitHub,
        },
        display_name: draft.display_name.trim().to_owned(),
        login: draft.login.clone(),
        secret_ref,
        scopes: draft.scopes.clone(),
    }
}

#[uniffi::export]
impl Core {
    /// Every account, by name. A short list: not paged.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn accounts(&self) -> Result<Vec<AccountRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            Ok(shared
                .db
                .accounts()?
                .iter()
                .map(AccountRecord::from)
                .collect())
        })
        .await
    }

    /// Records an account. Its token goes to the app's secret store.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `account.name.empty`; whatever the secret store
    /// returns when it cannot keep the token, in which case nothing is
    /// recorded.
    pub async fn add_account(&self, draft: AccountDraft) -> Result<AccountRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            if draft.display_name.trim().is_empty() {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "account.name.empty")
                        .with_message("an account needs a name"),
                );
            }
            let mut account = shared
                .db
                .create_account(&spec_from(&draft, None), now_ms())?;
            if let Some(token) = draft.token.clone().filter(|token| !token.is_empty()) {
                let name = account_secret(account.id.0);
                if let Err(error) = shared.services.secrets.set(name.clone(), token).await {
                    let _ = shared.db.delete_account(account.id);
                    return Err(error);
                }
                account = shared.db.update_account(
                    account.id,
                    &spec_from(&draft, Some(name)),
                    now_ms(),
                )?;
            }
            shared.bus.emit(Event::DefinitionsChanged {
                what: Definition::Accounts,
            });
            Ok(AccountRecord::from(&account))
        })
        .await
    }

    /// Removes an account and its token.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict`, code `account.in-use`, while a connection
    /// signs in through it.
    pub async fn remove_account(&self, id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let account = shared.db.account(AccountId(id))?;
            shared.db.delete_account(account.id).map_err(|error| {
                let error = FerryError::from(error);
                if error.kind() == ErrorKind::Conflict {
                    FerryError::new(ErrorKind::Conflict, "account.in-use")
                        .with_retryable(false)
                        .with_message("a connection still signs in through this account")
                } else {
                    error
                }
            })?;
            if let Some(name) = account.secret_ref.clone() {
                shared.services.secrets.delete(name).await?;
            }
            // A Google account's client and its live connection go too.
            shared.drive.forget(id);
            shared
                .services
                .secrets
                .delete(crate::drive::client_secret_name(id))
                .await?;
            shared.bus.emit(Event::DefinitionsChanged {
                what: Definition::Accounts,
            });
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::testing::started;

    fn draft() -> AccountDraft {
        AccountDraft {
            kind: AccountKind::GitHub,
            display_name: "Work".into(),
            login: Some("octocat".into()),
            scopes: vec!["repo".into()],
            token: Some("gho_not-a-real-token".into()),
        }
    }

    #[test]
    fn an_account_keeps_its_token_in_the_secret_store_only() {
        let (core, _dir) = started();
        let result = runtime::block_on(async {
            let added = core.add_account(draft()).await?;
            let kept = core
                .shared
                .services
                .secrets
                .get(account_secret(added.id))
                .await?;
            let listed = core.accounts().await?;
            core.remove_account(added.id).await?;
            let after = core
                .shared
                .services
                .secrets
                .get(account_secret(added.id))
                .await?;
            Ok((added, kept, listed, after, core.accounts().await?))
        });
        let (added, kept, listed, after, remaining) = result.unwrap();
        assert!(added.has_token);
        assert_eq!(added.state, AccountState::Ok);
        assert_eq!(kept.as_deref(), Some("gho_not-a-real-token"));
        assert_eq!(listed, vec![added.clone()]);
        assert!(!format!("{added:?} {:?}", draft()).contains("gho_"));
        assert_eq!(after, None);
        assert!(remaining.is_empty());
    }

    #[test]
    fn an_account_needs_a_name() {
        let (core, _dir) = started();
        let mut nameless = draft();
        nameless.display_name.clear();
        let error = runtime::block_on(async { Ok(core.add_account(nameless).await.unwrap_err()) });
        assert_eq!(error.unwrap().detail().code, "account.name.empty");
    }
}

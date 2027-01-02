//! Secrets in the keyring of a Linux desktop, by the Secret Service
//! interface that GNOME's and KDE's keyrings share (SPEC §28.5).
//!
//! Nobody is ever asked to unlock it: a daemon has nobody to ask. A locked
//! keyring is a failure that waits, like a server that does not answer.

use std::collections::HashMap;
use std::time::Duration;

use ferry_ffi::{ErrorKind, FerryError, SecretStore};
use secret_service::{EncryptionType, Error, Item, SecretService};
use zeroize::Zeroizing;

/// How long the keyring may take. The system starts it when it is asked.
const PATIENCE: Duration = Duration::from_secs(10);

/// The items of one data folder.
pub(crate) struct Keyring {
    /// Keeps two data folders apart.
    folder: String,
}

fn failed(error: &Error) -> FerryError {
    let (code, message) = match error {
        Error::Locked | Error::Prompt => (
            "cli.secrets.keyring.locked",
            "the keyring is locked: it opens when somebody logs in at the desktop".to_owned(),
        ),
        other => (
            "cli.secrets.keyring.failed",
            format!("the keyring does not answer: {other}"),
        ),
    };
    // Waited for, either of them.
    FerryError::new(ErrorKind::Locked, code).with_message(message)
}

async fn soon<T>(work: impl Future<Output = Result<T, Error>>) -> Result<T, FerryError> {
    match tokio::time::timeout(PATIENCE, work).await {
        Ok(done) => done.map_err(|error| failed(&error)),
        Err(_) => Err(failed(&Error::Unavailable)),
    }
}

/// The keyring of this desktop, and not that of whoever runs a test.
async fn connect() -> Result<SecretService<'static>, Error> {
    if !ferry_daemon::tools::are_real() {
        return Err(Error::Unavailable);
    }
    SecretService::connect(EncryptionType::Dh).await
}

/// Why the keyring cannot be read with nobody there, if it cannot.
pub(crate) async fn fails() -> Option<String> {
    let open = async {
        let service = connect().await?;
        let locked = service.get_default_collection().await?.is_locked().await?;
        if locked { Err(Error::Locked) } else { Ok(()) }
    };
    if let Err(error) = soon(open).await {
        let said = error.detail().message.clone();
        return Some(said.unwrap_or_else(|| "it does not answer".to_owned()));
    }
    // A daemon that starts with the computer finds it locked.
    ferry_daemon::service::starts_with_the_computer().then(|| {
        "what you start runs without you being logged in (lingering), and the keyring is locked \
         then"
            .to_owned()
    })
}

impl Keyring {
    pub(crate) const fn new(folder: String) -> Self {
        Self { folder }
    }

    fn attributes<'a>(&'a self, name: &'a str) -> HashMap<&'a str, &'a str> {
        HashMap::from([
            ("application", "ferry"),
            ("folder", self.folder.as_str()),
            ("name", name),
        ])
    }

    /// The item with this name, unlocked.
    async fn find<'a>(
        &self,
        service: &'a SecretService<'a>,
        name: &str,
    ) -> Result<Option<Item<'a>>, Error> {
        let mut found = service.search_items(self.attributes(name)).await?;
        if let Some(item) = found.unlocked.pop() {
            return Ok(Some(item));
        }
        // "Not there" would read as a password nobody has stored.
        if !found.locked.is_empty() || service.get_default_collection().await?.is_locked().await? {
            return Err(Error::Locked);
        }
        Ok(None)
    }
}

#[async_trait::async_trait]
impl SecretStore for Keyring {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        let found = soon(async {
            let service = connect().await?;
            match self.find(&service, &name).await? {
                Some(item) => item.get_secret().await.map(Zeroizing::new).map(Some),
                None => Ok(None),
            }
        });
        let Some(bytes) = found.await? else {
            return Ok(None);
        };
        match std::str::from_utf8(&bytes) {
            Ok(text) => Ok(Some(text.to_owned())),
            Err(_) => Err(
                FerryError::new(ErrorKind::Corrupt, "cli.secrets.keyring.damaged")
                    .with_message("an entry of the keyring is not what ferry stored"),
            ),
        }
    }

    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        let value = Zeroizing::new(value);
        soon(async {
            let service = connect().await?;
            let keyring = service.get_default_collection().await?;
            // It would open a window and wait for an answer.
            if keyring.is_locked().await? {
                return Err(Error::Locked);
            }
            let label = format!("Ferry: {name}");
            let attributes = self.attributes(&name);
            keyring
                .create_item(&label, attributes, value.as_bytes(), true, "text/plain")
                .await
                .map(|_| ())
        })
        .await
    }

    async fn delete(&self, name: String) -> Result<(), FerryError> {
        soon(async {
            let service = connect().await?;
            match self.find(&service, &name).await? {
                Some(item) => item.delete().await,
                None => Ok(()),
            }
        })
        .await
    }
}

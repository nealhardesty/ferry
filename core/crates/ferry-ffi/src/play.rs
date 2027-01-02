//! The loopback player: an address on 127.0.0.1 that a system media
//! player can seek within, for a file on any location (SPEC §9.5,
//! ARCHITECTURE §9.2, "Server").
//!
//! The server is `ferry-serve`'s; this is its four calls and the moments
//! the core itself must take addresses away: when a vault locks, when a
//! location is removed, when the app locks, when the core stops. Revoking
//! also drops the blocks of the file the server had cached in memory,
//! which for a vault are decrypted content.
//!
//! **The address is a secret.** It is the only thing between any program
//! on the device and the file. It goes to the player and nowhere else:
//! never a log, never the pasteboard. `Debug` on [`PlayableFile`] hides it.

use std::sync::Arc;

use ferry_serve::{Recovery, RegisterOptions, RegistrationId, ServeError};
use serde::Serialize;

use crate::convert::rel_path;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

/// What the app is given to play one file.
#[derive(Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PlayableFile {
    /// Names this address to [`Core::play_renew`] and
    /// [`Core::play_release`]. Not a secret: use it in logs.
    pub registration: u64,
    /// The address. **A secret**: hand it to the player only.
    pub url: String,
    /// The content type, from the file's name.
    pub content_type: String,
    /// The file's size, when the store says.
    pub size: Option<u64>,
    /// The address stops working after this long without a request or a
    /// renewal. Renew at least three times as often while a player is on
    /// screen: a paused player makes no requests.
    pub idle_seconds: u64,
    /// The address stops working after this long whatever happens.
    pub max_seconds: u64,
}

impl std::fmt::Debug for PlayableFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayableFile")
            .field("registration", &self.registration)
            .field("url", &"http://127.0.0.1:…")
            .field("content_type", &self.content_type)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl From<ServeError> for FerryError {
    fn from(error: ServeError) -> Self {
        match error {
            ServeError::Store(error) => error.into(),
            ServeError::NotAFile => FerryError::new(ErrorKind::Unsupported, "play.not-a-file")
                .with_message("only a file can be played"),
            ServeError::UnknownRegistration => FerryError::new(ErrorKind::NotFound, "play.expired")
                .with_message("the address has expired or was taken away; ask for a new one"),
            other => FerryError::internal("play.server", other),
        }
    }
}

/// The player's group for a location: every address of a location can be
/// taken away at once.
fn group(location_id: i64) -> u64 {
    u64::from_ne_bytes(location_id.to_ne_bytes())
}

impl Shared {
    /// Takes away every address into `location_id`.
    pub(crate) fn stop_playing(&self, location_id: i64) {
        self.player.revoke_group(group(location_id));
    }

    /// What must happen when one vault locks: nothing decrypted is kept,
    /// and no address still reaches inside it.
    pub(crate) fn after_vault_locked(&self, vault_id: i64) {
        self.listings.clear();
        self.vault_reading.clear();
        match self.insides_of(vault_id) {
            Ok(insides) => {
                // The inside, and any folder of it that is a sync's side.
                for inside in insides {
                    self.stop_playing(inside);
                    // Thumbnails of a vault's files are kept in memory
                    // only; they go with the keys (SPEC §10.5).
                    self.ops
                        .forget_memory_thumbnails(ferry_db::LocationId(inside));
                    self.forget_transfers_of(inside);
                    self.wipe_working_files_of(inside);
                }
            }
            // The database cannot say which location it was: take every
            // address away sooner than leave one.
            Err(_) => {
                self.player.revoke_all();
            }
        }
    }
}

#[uniffi::export]
impl Core {
    /// An address on 127.0.0.1 from which a media player can play, and
    /// seek within, one file of any location. Nothing is downloaded first
    /// and nothing is written to disk; inside a vault only the parts the
    /// player asks for are decrypted.
    ///
    /// Register when the player opens and release when it closes: an
    /// address kept for later will have expired.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unsupported`, code `play.not-a-file`, for a folder;
    /// `Locked`, code `vault.locked` or `core.app-locked`.
    pub async fn play_address(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<PlayableFile, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if shared.app_locked.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(FerryError::new(ErrorKind::Locked, "core.app-locked")
                    .with_message("the app is locked"));
            }
            let store = shared.store(location_id).await?;
            let options = RegisterOptions::new().group(group(location_id));
            let playing = shared
                .player
                .register_with(store, &rel_path(&path)?, options)
                .await?;
            Ok(PlayableFile {
                registration: playing.id.get(),
                url: playing.url.clone(),
                content_type: playing.content_type.clone(),
                size: playing.size,
                idle_seconds: playing.idle_lifetime.as_secs(),
                max_seconds: playing.max_lifetime.as_secs(),
            })
        })
        .await
    }

    /// Keeps an address alive while its player is on screen. Playback
    /// renews by itself; a paused player does not.
    ///
    /// # Errors
    ///
    /// `NotFound`, code `play.expired`: ask for a new address and give it
    /// to the player.
    pub fn play_renew(&self, registration: u64) -> Result<(), FerryError> {
        Ok(self
            .shared
            .player
            .renew(RegistrationId::from_raw(registration))?)
    }

    /// Takes an address away, stopping any response in progress. Call it
    /// when the player closes. Returns whether the address was still live.
    pub fn play_release(&self, registration: u64) -> bool {
        self.shared
            .player
            .revoke(RegistrationId::from_raw(registration))
    }

    /// Checks the listener after the app returns to the screen: iOS
    /// suspends listening sockets in the background (SPEC §12.7). `true`:
    /// every address still works. `false`: the port could not be had
    /// again and every address is gone; ask for new ones.
    ///
    /// # Errors
    ///
    /// `Internal`, code `play.server`, when no listener can be opened.
    pub async fn play_recover(&self) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { Ok(!matches!(shared.player.recover().await?, Recovery::Lost)) })
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ferry_store::RelPath;
    use ferry_store::backend::sim::SimStore;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::core::testing::{device_draft, started};
    use crate::vaults::{VaultCipher, VaultCreateRequest};

    /// One request over a real connection: the status line and the body.
    async fn fetch(url: &str, range: Option<&str>) -> (String, Vec<u8>) {
        try_fetch(url, range).await.unwrap()
    }

    /// The status line and the body, or why there is no answer.
    async fn try_fetch(url: &str, range: Option<&str>) -> std::io::Result<(String, Vec<u8>)> {
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut stream = tokio::net::TcpStream::connect(host).await?;
        let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
        let request =
            format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n{range}Connection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).await?;
        let split = answer
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or(std::io::ErrorKind::InvalidData)?;
        let head = String::from_utf8_lossy(&answer[..split]).into_owned();
        let status = head.lines().next().unwrap_or_default().to_owned();
        Ok((status, answer[split + 4..].to_vec()))
    }

    #[test]
    fn a_file_plays_from_an_address_until_it_is_released() {
        let (core, dir) = started();
        let film: Vec<u8> = (0..50_000_u32).map(|n| (n % 251) as u8).collect();
        runtime::block_on(async {
            let mut draft = device_draft("Sim", &dir.path().join("unused"), true);
            draft.probe = false;
            let location = core.add_location(draft).await?.id;
            let sim = Arc::new(SimStore::new());
            sim.put(&RelPath::new("films/holiday.mp4").unwrap(), film.clone())
                .unwrap();
            core.shared.registry.attach(location, sim);

            let playing = core
                .play_address(location, "films/holiday.mp4".into())
                .await?;
            assert!(playing.url.starts_with("http://127.0.0.1:"));
            assert_eq!(playing.content_type, "video/mp4");
            assert_eq!(playing.size, Some(50_000));
            assert!(playing.idle_seconds > 0 && playing.max_seconds >= playing.idle_seconds);
            assert!(
                !format!("{playing:?}").contains(&playing.url),
                "Debug hides the address"
            );

            let (status, body) = fetch(&playing.url, None).await;
            assert!(status.contains("200"), "{status}");
            assert_eq!(body, film);
            let (status, body) = fetch(&playing.url, Some("bytes=100-199")).await;
            assert!(status.contains("206"), "{status}");
            assert_eq!(body, &film[100..200]);

            core.play_renew(playing.registration)?;
            assert!(core.play_recover().await?);
            assert!(core.play_release(playing.registration));
            assert!(!core.play_release(playing.registration));
            assert!(fetch(&playing.url, None).await.0.contains("404"));
            let expired = core.play_renew(playing.registration).unwrap_err();
            assert_eq!(expired.detail().code, "play.expired");

            let folder = core
                .play_address(location, "films".into())
                .await
                .unwrap_err();
            assert_eq!(folder.detail().code, "play.not-a-file");
            let missing = core
                .play_address(location, "nope.mp4".into())
                .await
                .unwrap_err();
            assert_eq!(missing.kind(), ErrorKind::NotFound);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn locking_a_vault_the_app_or_the_core_takes_the_addresses_away() {
        let (core, dir) = started();
        runtime::block_on(async {
            let storage = core
                .add_location(device_draft("Enc", &dir.path().join("enc"), true))
                .await?
                .id;
            let plain = core
                .add_location(device_draft("Plain", &dir.path().join("plain"), true))
                .await?
                .id;
            let request = VaultCreateRequest {
                location_id: storage,
                name: "V".into(),
                password: "pw".into(),
                cipher: VaultCipher::AesGcm,
                keep_password: false,
                unattended: false,
                lock_after_secs: None,
            };
            let vault = core.create_vault_with_cost(request, 16).await?;
            let inside = vault.vault.location_id.unwrap();
            core.write_small(inside, "song.mp3".into(), b"la la la".to_vec(), false)
                .await?;
            core.write_small(plain, "song.mp3".into(), b"plain la".to_vec(), false)
                .await?;

            // Out of a vault, what is served is the decrypted file.
            let secret = core.play_address(inside, "song.mp3".into()).await?;
            let open = core.play_address(plain, "song.mp3".into()).await?;
            assert_eq!(fetch(&secret.url, None).await.1, b"la la la");

            // Locking the vault ends its address and leaves the other.
            core.lock_vault(vault.vault.id)?;
            assert!(fetch(&secret.url, None).await.0.contains("404"));
            assert_eq!(fetch(&open.url, None).await.1, b"plain la");
            let locked = core
                .play_address(inside, "song.mp3".into())
                .await
                .unwrap_err();
            assert_eq!(locked.detail().code, "vault.locked");

            // Locking the app ends every address and refuses new ones.
            core.report_app_lock(true);
            assert!(fetch(&open.url, None).await.0.contains("404"));
            let refused = core
                .play_address(plain, "song.mp3".into())
                .await
                .unwrap_err();
            assert_eq!(refused.detail().code, "core.app-locked");
            core.report_app_lock(false);

            // Removing a location ends its addresses; stopping ends all.
            let again = core.play_address(plain, "song.mp3".into()).await?;
            let other = core
                .add_location(device_draft("Other", &dir.path().join("other"), true))
                .await?
                .id;
            core.write_small(other, "a.mp3".into(), b"a".to_vec(), false)
                .await?;
            let third = core.play_address(other, "a.mp3".into()).await?;
            core.remove_location(other).await?;
            assert!(fetch(&third.url, None).await.0.contains("404"));
            assert_eq!(fetch(&again.url, None).await.1, b"plain la");
            core.stop().await;
            // Nobody answers there, or somebody else the system gave the
            // port to: a freed port belongs to the whole computer.
            let after = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                try_fetch(&again.url, None),
            );
            if let Ok(Ok((status, body))) = after.await {
                assert!(!status.contains(" 200"), "{status}");
                assert_ne!(body, b"plain la");
            }
            Ok(())
        })
        .unwrap();
    }
}

//! One small web server, used three ways: web shares over HTTPS, WebDAV
//! mounts, and the loopback player that lets the system media players seek
//! inside a file on any store (SPEC §12, SPEC §9.5).
//!
//! **What exists today is the loopback player** ([`LoopbackPlayer`]), which
//! phase 2 needs. Web shares, WebDAV and certificates arrive in phase 6;
//! [`share`] holds the part of their model that could be written and
//! tested without a network listener, and nothing in it is reachable from
//! a socket.
//!
//! # The loopback player
//!
//! The system players (AVPlayer, Media3) play a file from an address they
//! can make ranged requests to. A film on an SMB share, in a bucket or
//! inside a vault has no such address, so the core gives it one:
//!
//! ```text
//! http://127.0.0.1:<port>/_ferry/play/<token>/<name>
//! ```
//!
//! The server behind it reads the file from the store as the player asks
//! for it, one range at a time. Nothing is downloaded first and nothing is
//! written to disk.
//!
//! ```
//! # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! use std::sync::Arc;
//! use ferry_serve::{LoopbackPlayer, PlayerConfig};
//! use ferry_store::backend::sim::SimStore;
//! use ferry_store::{RelPath, Store};
//!
//! let store = SimStore::new();
//! let film = RelPath::new("films/holiday.mp4")?;
//! store.put(&film, vec![0_u8; 4096])?;
//! let store: Arc<dyn Store> = Arc::new(store);
//!
//! let player = LoopbackPlayer::new(PlayerConfig::default());
//! let playing = player.register(store, &film).await?;
//! assert!(playing.url.starts_with("http://127.0.0.1:"));
//! assert!(playing.url.ends_with("/holiday.mp4"));
//! assert_eq!(playing.content_type, "video/mp4");
//! // ... hand `playing.url` to the system player ...
//! player.revoke(playing.id);
//! # Ok(()) }
//! # tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(demo()).unwrap();
//! ```
//!
//! ## What the server answers
//!
//! `GET` and `HEAD`, HTTP/1.1, with `Content-Length`, `Content-Type` from
//! the name, `Accept-Ranges: bytes`, a strong `ETag` and `Last-Modified`
//! derived from what the store reports (SPEC §12.3).
//!
//! | Request | Answer |
//! |---|---|
//! | No `Range` | 200, the whole file |
//! | `bytes=a-b`, `bytes=a-`, `bytes=-n` | 206 with `Content-Range`, cut short at the end of the file |
//! | A range with no byte of the file in it | 416 with `Content-Range: bytes */<size>` |
//! | Several ranges, another unit, malformed | 200, the whole file (RFC 9110 lets a server ignore `Range`) |
//! | `If-None-Match` / `If-Modified-Since` that hold | 304 |
//! | `If-Match` / `If-Unmodified-Since` that fail | 412 |
//! | `Range` with an `If-Range` that no longer matches | 200, the whole new file |
//! | A store that does not report the file's size | 200 without a length, `Accept-Ranges: none` |
//!
//! A response is streamed: the store is asked for the next chunk only when
//! the connection has taken the last one. When the player disconnects or
//! seeks away the store's stream is dropped, which cancels the read. When
//! the store fails with a retryable error part-way, the read is resumed
//! from the byte it reached; if that fails too the connection is closed
//! short, so the player sees an incomplete response and never a wrong one.
//! A small in-memory cache of blocks answers the many small requests a
//! player makes while opening a file and seeking. `tests/bench.rs` measures
//! what all this costs and saves.
//!
//! ## What is protected, and how
//!
//! Any program on the device can connect to the loopback interface, and a
//! web page in a browser on the device can make that browser send requests
//! to it. So:
//!
//! * **Only 127.0.0.1.** The one function that opens a socket cannot name
//!   another address. Each accepted peer is checked to be loopback too.
//! * **The address is the key.** A token is 256 bits from the system's
//!   random source, compared in constant time against every registration
//!   without stopping at a match.
//! * **One token, one file.** The token selects a registration, which
//!   holds the store and the path. Nothing in the request is used to build
//!   a path. The name at the end of the address is compared with the
//!   registered one and otherwise ignored. There are no listings.
//! * **Short-lived.** A registration ends when revoked, after
//!   [`PlayerConfig::idle_lifetime`] without a request or a renewal, or
//!   after [`PlayerConfig::max_lifetime`]. Ending it stops responses in
//!   progress and drops its cached blocks.
//! * **One answer for every miss.** A forged token, an expired one, a
//!   revoked one and a wrong name get byte-identical 404s.
//! * **`Host` must be the listener itself** (`127.0.0.1:<port>` or
//!   `localhost:<port>`), which defeats DNS rebinding; anything else is 421.
//! * **`GET` and `HEAD` only**; anything else is 405.
//! * **`Cache-Control: no-store`**, no CORS headers, and sandboxing
//!   headers on every response, so players do not keep a copy on disk and
//!   no web page can read or embed a response.
//! * **Nothing secret is reported.** Request records and `Debug` output
//!   never hold a token or a file name. Error bodies are a status phrase.
//!
//! What it does not protect against: a program on the device that is
//! handed the address, or that can read the player's memory.
//!
//! # How `ferry-ffi` exposes it
//!
//! ARCHITECTURE §9.2 lists "loopback address for a file" in the Server
//! group. `ferry-ffi` holds one [`LoopbackPlayer`] for the life of the
//! core and exposes four calls. In Rust, inside `ferry-ffi`:
//!
//! ```text
//! /// What the app is given to play one file.
//! #[derive(uniffi::Record)]
//! pub struct PlayableFile {
//!     pub registration: u64,    // for release and renew; not a secret
//!     pub url: String,          // the secret; goes to the player only
//!     pub content_type: String,
//!     pub size: Option<u64>,
//!     pub idle_seconds: u64,    // renew more often than this
//! }
//!
//! #[uniffi::export(async_runtime = "tokio")]
//! impl Core {
//!     /// Server: loopback address for a file.
//!     pub async fn play_address(&self, location: i64, path: String) -> Result<PlayableFile, FerryError> {
//!         let store = self.stores.open(location).await?;        // Arc<dyn Store>; a vault must be unlocked
//!         let options = RegisterOptions::new().group(location as u64);
//!         let playing = self.player.register_with(store, &RelPath::new(path)?, options).await?;
//!         Ok(playing.into())
//!     }
//!     pub fn play_renew(&self, registration: u64) -> Result<(), FerryError>;   // LoopbackPlayer::renew
//!     pub fn play_release(&self, registration: u64);                           // LoopbackPlayer::revoke
//!     pub async fn play_recover(&self) -> Result<bool, FerryError>;            // false: Recovery::Lost
//! }
//! ```
//!
//! and `ferry-ffi` itself calls [`LoopbackPlayer::revoke_group`] when a
//! vault locks or a location is removed, [`LoopbackPlayer::revoke_all`]
//! when the app lock engages (SPEC §14.3), and [`LoopbackPlayer::stop`]
//! when the core stops.
//!
//! In Swift, the video and audio viewer (SPEC §22.1) does this:
//!
//! ```swift
//! let playing = try await core.playAddress(location: id, path: path)
//! let asset = AVURLAsset(url: URL(string: playing.url)!)
//! player.replaceCurrentItem(with: AVPlayerItem(asset: asset))
//! // while the player is on screen, at least every idle_seconds / 3:
//! try core.playRenew(registration: playing.registration)
//! // when the player screen closes:
//! core.playRelease(registration: playing.registration)
//! // when the scene becomes active again with a player still open:
//! if try await !core.playRecover() { /* register again, replace the item */ }
//! ```
//!
//! Kotlin is the same with `MediaItem.fromUri(playing.url)`. On Android
//! the app's network security configuration must permit cleartext to
//! `127.0.0.1`; on iOS App Transport Security already exempts loopback
//! addresses given as an IP.
//!
//! ## Lifetime rules for the apps
//!
//! 1. **Register when the player opens, release when it closes.** Never
//!    keep an address for later: it will have expired.
//! 2. **Renew while paused.** Playback renews by itself, since every
//!    request and every chunk counts as use. A paused player is silent, so
//!    the app renews on a timer while the player is on screen. If `renew`
//!    fails, register again and replace the player's item.
//! 3. **The address is a secret.** Never log it, never put it on the
//!    pasteboard, never show it. Use the registration number in logs.
//! 4. **One file per address.** A playlist file (HLS, DASH) whose parts
//!    are separate files cannot be played this way: the address reaches
//!    the playlist and nothing beside it.
//! 5. **After the app returns to the screen on iOS, call recover.** iOS
//!    suspends listening sockets in the background (SPEC §12.7).
//!
//! # Rules this crate keeps
//!
//! * Nothing reachable from the network can change what is shared. Shares
//!   are managed in the app and nowhere else (SPEC §12.5).
//! * Paths are resolved by the storage interface inside the share's root.
//!   Parent-folder steps are refused and links are not followed.
//! * Shared files are untrusted: HTML and SVG are served with a
//!   sandboxing header.
//! * An upload never replaces a file. (No uploads exist yet.)
//! * No socket listens on anything but the loopback address until phase 6
//!   and its review.

mod address;
mod body;
mod cache;
mod config;
mod error;
mod file;
mod lease;
mod listener;
mod mime;
mod observe;
mod player;
mod range;
mod reader;
mod respond;
mod site;
mod token;
mod validator;

pub mod share;

#[cfg(test)]
mod tests;

pub use body::Body;
pub use cache::CacheStats;
pub use config::PlayerConfig;
pub use error::ServeError;
pub use mime::content_type_for;
pub use observe::{DbRequestLog, RequestObserver, RequestRecord};
pub use player::{
    LoopbackPlayer, PlayerStatus, Recovery, RegisterOptions, Registration, RegistrationId,
};

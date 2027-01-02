//! The backends: one module per store (ARCHITECTURE §7).
//!
//! | Module | Store | Phase |
//! |---|---|---|
//! | [`sim`] | The simulated store the tests are built on (ARCHITECTURE §7.7) | 1 |
//! | `smb` | SMB shares, behind the `smb` feature (ARCHITECTURE §7.3) | 1 |
//! | [`device`] | Device folders (ARCHITECTURE §7.1) | 1 |
//! | `s3` | S3 and compatibles, on OpenDAL; behind the `s3` feature (ARCHITECTURE §7.4) | 1 |
//! | `net` | Not a store: the HTTP client and TLS setup the HTTP backends share (ARCHITECTURE §7.8) | 1 |
//! | `drive` | Google Drive, behind the `drive` feature (ARCHITECTURE §7.5) | 1 |
//! | `webdav` | WebDAV, on a client of its own; behind the `webdav` feature (ARCHITECTURE §7.6) | 3 |
//! | `ssh` | A computer over SSH, behind the `ssh` feature (ARCHITECTURE §7.10) | 3 |
//!
//! # Adding a backend
//!
//! 1. One file or folder here, `backend/<name>.rs` or `backend/<name>/`,
//!    and one `pub mod` line below. Put it behind a cargo feature of the
//!    same name when its dependency is heavy (OpenDAL, an SMB client), so
//!    that a build that does not need it does not pay for it.
//! 2. Implement [`Store`](crate::Store). Declare abilities honestly, map
//!    every failure to an [`ErrorKind`](crate::ErrorKind), keep streams
//!    lazy. Do not retry, limit, time out or check names: wrap the backend
//!    with [`layer::stack`](crate::layer::stack) instead.
//! 3. Implement `probe` with [`probe::run`](crate::probe::run) unless the
//!    store has a better way to learn what it can do.
//! 4. Pass the conformance suite in the backend's own tests:
//!
//!    ```ignore
//!    ferry_store::testing::conformance::run(&store).await.assert_passed();
//!    ```
//!
//!    A backend that needs a server skips loudly when it is absent
//!    (ARCHITECTURE §13.4).

pub mod device;
#[cfg(feature = "drive")]
pub mod drive;
#[cfg(feature = "net")]
pub mod net;
#[cfg(feature = "s3")]
pub mod s3;
pub mod sim;
#[cfg(feature = "smb")]
pub mod smb;
#[cfg(feature = "ssh")]
pub mod ssh;
#[cfg(feature = "webdav")]
pub mod webdav;

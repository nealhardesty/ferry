//! The backends: one module per store (ARCHITECTURE §7).
//!
//! | Module | Store | Phase |
//! |---|---|---|
//! | [`sim`] | The simulated store the tests are built on (ARCHITECTURE §7.7) | 1 |
//! | `smb` | SMB shares, behind the `smb` feature (ARCHITECTURE §7.3) | 1 |
//! | [`device`] | Device folders (ARCHITECTURE §7.1) | 1 |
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
pub mod sim;
#[cfg(feature = "smb")]
pub mod smb;

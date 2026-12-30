//! The storage interface and every backend behind it.
//!
//! Everything else in Ferry (the sync engine, the browser, the server, the
//! vault layer) reaches files through the one interface defined here and
//! through nothing else. A *connection* is a server or account; a *location*
//! is a connection plus a root path (ARCHITECTURE §6).
//!
//! # A map of the crate
//!
//! | Module | Holds |
//! |---|---|
//! | (root) | [`Store`], [`Entry`], [`RelPath`], [`Abilities`], [`Error`]: the interface (ARCHITECTURE §6.1 to §6.3, §5.1) |
//! | [`layer`] | The four layers that wrap every backend: name rules, concurrency limit, retry, timeout (ARCHITECTURE §6.4) |
//! | [`backend`] | One module per backend. Today: [`backend::sim`], the simulated store (ARCHITECTURE §7.7), and [`backend::device`], device folders (ARCHITECTURE §7.1) |
//! | [`probe`] | A probe that works on any store, by using it (ARCHITECTURE §6.3) |
//! | [`remove`] | Removing a file by its name on every volume |
//! | [`cancel`] | Cancellation (ARCHITECTURE §4.1) |
//! | [`testing`] | The conformance suite every backend is judged by |
//!
//! # Using a store
//!
//! ```
//! # async fn demo() -> ferry_store::Result<()> {
//! use ferry_store::backend::sim::SimStore;
//! use ferry_store::{RelPath, Store, StoreExt, layer};
//! use std::sync::Arc;
//!
//! let backend: Arc<dyn Store> = Arc::new(SimStore::new());
//! // Every backend is wrapped in the same four layers.
//! let store = layer::stack(backend, &layer::LayerConfig::default());
//!
//! let path = RelPath::new("notes/today.txt")?;
//! let entry = store.write_bytes(&path, "hello".into()).await?;
//! assert_eq!(entry.size, Some(5));
//! assert_eq!(store.read_all(&path).await?, "hello");
//! # Ok(())
//! # }
//! # tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(demo()).unwrap();
//! ```
//!
//! # Design decisions
//!
//! **Async methods are boxed futures, through `async-trait`.** The interface
//! must be usable as `Arc<dyn Store>`: the engine holds two stores of
//! unknown type, a vault wraps any store, and each layer wraps any store.
//! Rust's built-in `async fn` in traits is not object-safe, so every method
//! returns `Pin<Box<dyn Future + Send>>`, written with [`macro@async_trait`]
//! (re-exported here so that implementors need no dependency of their own).
//! The cost is one allocation per call, which is nothing beside a network
//! round trip or a system call. The same shape is what UniFFI generates for
//! a foreign async trait, which is how the iCloud backend written in Swift
//! (ARCHITECTURE §7.2) will arrive: `ferry-ffi` declares a callback
//! interface with paged listings and chunked reads, and adapts it to
//! [`Store`] with a small Rust wrapper. Streams do not cross the binding;
//! pages do.
//!
//! **Listings and file content are streams that own their state.**
//! [`EntryStream`] and [`ByteStream`] are `'static`, so they can be moved
//! into tasks and across layers without borrowing the store. Backends fetch
//! lazily, page by page; a caller stops early by dropping the stream.
//!
//! **A write takes a [`Body`]**, which knows whether it can be produced
//! again. That is the fact the retry layer needs to decide whether a failed
//! write may be repeated (ARCHITECTURE §6.4).
//!
//! **Cancellation is dropping.** See [`cancel`].
//!
//! **Abilities are flags the engine reads** ([`Ability`], [`Abilities`]).
//! A backend declares what it believes; [`Store::probe`] reports what was
//! observed. The engine never asks what kind of store it has.
//!
//! **The runtime is Tokio** (ARCHITECTURE §4.1). This crate never creates a
//! runtime; `ferry-ffi` owns the only one.
//!
//! # What does not belong here
//!
//! * Sync decisions. Those are `ferry-engine`.
//! * Safe replacement of a file through a temporary name. That is the
//!   engine's procedure (SPEC §6.6); a store only says honestly whether its
//!   writes are atomic.
//! * Recursive deletion. [`Store::delete`] is deliberately small so that
//!   the journal above it can record every step (ARCHITECTURE §6.1).
//! * iCloud Drive. It is written in Swift inside the app and presented to
//!   the core through this interface (ARCHITECTURE §7.2).
//! * Secrets. A backend is handed a credential at the moment of use and
//!   never stores or logs it (SPEC §14).

mod ability;
mod body;
mod entry;
mod error;
mod path;
mod store;
mod walk;

pub mod backend;
pub mod cancel;
pub mod layer;
pub mod own;
pub mod probe;
pub mod remove;
pub mod testing;

pub use async_trait::async_trait;
pub use bytes::Bytes;

pub use ability::{Abilities, Ability, NameRules};
pub use body::{
    Body, ByteRange, ByteStream, EntryStream, bytes_stream, collect_bytes, collect_entries,
    entries_stream,
};
pub use cancel::CancelToken;
pub use entry::{ContentHash, Entry, EntryKind, HashAlgorithm, StoreId, Timestamp, Version};
pub use error::{Error, ErrorKind, NameViolation, Reason, Result};
pub use path::{RelPath, fold_name};
pub use store::{
    Change, ChangeCursor, ChangePage, Direct, DirectRequest, Precondition, ProbeCheck,
    ProbeOutcome, ProbeReport, Store, StoreExt, Thumbnail, Usage, WriteOptions,
};
pub use walk::{remove_tree, walk_by_listing};

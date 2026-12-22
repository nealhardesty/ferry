//! What the connection-level tests share: the watching store and a small
//! HTTP client that sends exactly the bytes a test gives it.

#![allow(dead_code, unreachable_pub)]

pub mod client;
pub mod store;

//! The sync engine: planning, snapshots, conflicts, trash, the run journal
//! and triggers.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod filter;
pub mod names;
pub mod plan;
pub mod trigger;

use async_trait as _;
use bytes as _;
use ferry_db as _;
use futures_util as _;
use getrandom as _;
use md5 as _;
use serde_json as _;
use sha1 as _;
use sha2 as _;
use thiserror as _;
use tokio as _;

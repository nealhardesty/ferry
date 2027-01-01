//! The tool's own tests a second time, with a daemon that carries every
//! command out (ARCHITECTURE §15.7): the same commands must do the same and
//! say the same. `common::Bench` starts the daemon.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::duplicate_mod)]

#[path = "cli.rs"]
mod cli;
#[path = "repo.rs"]
mod repo;

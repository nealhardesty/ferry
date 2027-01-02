//! The one door to the system's own tools: `launchctl`, `systemctl`,
//! `loginctl`, `systemd-creds` and `security`.
//!
//! A test that reaches the real ones changes the account of whoever runs it
//! (it has happened: SPEC §27). So in a debug build [`STAND_INS`] names a
//! folder, and then a tool is that folder's or there is none, whatever
//! `PATH` holds and also where Ferry names a tool by its whole path. A
//! release build does not look at the variable.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The variable with the folder of a test's stand-ins.
pub const STAND_INS: &str = "FERRY_TEST_TOOLS";

fn stand_ins() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os(STAND_INS).map(PathBuf::from)
}

/// Whether the system's own are used: its tools, and the keyring, which is
/// asked without any tool.
#[must_use]
pub fn are_real() -> bool {
    stand_ins().is_none()
}

/// A tool of the system, by its name or its whole path.
#[must_use]
pub fn tool(name: &str) -> Command {
    Command::new(match stand_ins() {
        Some(folder) => folder.join(Path::new(name).file_name().unwrap_or_default()),
        None => PathBuf::from(name),
    })
}

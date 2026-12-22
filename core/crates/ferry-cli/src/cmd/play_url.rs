//! `ferry play-url`: an address a media player can seek within.
//!
//! **Not built yet.** `ferry-serve` has the loopback player; `ferry-ffi`
//! does not export it yet. The command fails and says so.

use std::sync::Arc;

use ferry_ffi::ErrorKind;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action};

pub(crate) const COMMAND: Command = Command {
    name: "play-url",
    summary: "serve one file on 127.0.0.1 for a media player (not built yet)",
    about: "Not built yet: the loopback player is not reachable through the API in this\n\
            build (SPEC §9.5).",
    actions: &[action!(
        "",
        "<location>:<path>",
        "print an address and serve the file until interrupted",
        &[],
        not_built
    )],
};

async fn not_built(_: Arc<App>, _: Args) -> Result<(), Failure> {
    Err(Failure::new(
        ErrorKind::Unsupported,
        "cli.play-url.not-built",
        "'ferry play-url' is not built yet: the loopback player is not reachable through the \
         API in this build (SPEC §9.5). Nothing was done",
    ))
}

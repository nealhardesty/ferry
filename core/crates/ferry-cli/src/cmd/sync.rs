//! `ferry sync`: plan, run, approve and inspect syncs.
//!
//! **Not built yet.** The engine (`ferry-engine`) has its planner and its
//! run lifecycle, but its API was still moving when the command-line tool
//! was written, and `ferry-ffi` does not export syncs. The command is in
//! the table so help, completions and scripts see the name it will have;
//! running it fails, says so, and exits with the status for "this build
//! cannot do that". It never pretends to have synced.

use std::sync::Arc;

use ferry_ffi::ErrorKind;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action};

pub(crate) const COMMAND: Command = Command {
    name: "sync",
    summary: "plan, run, approve and inspect syncs (not built yet)",
    about: "Not built yet: the sync engine is not reachable through the API in this build.\n\
            The actions below are the ones it will have (ROADMAP §2, phase 1). A vault is\n\
            already a location, so it will be a sync's hub or target like any other.",
    actions: &[
        action!("add", "…", "create a sync", &[], not_built),
        action!("list", "", "list the syncs", &[], not_built),
        action!(
            "plan",
            "<sync>",
            "show what a run would do, and do nothing",
            &[],
            not_built
        ),
        action!("run", "<sync>", "run a sync", &[], not_built),
        action!(
            "status",
            "[<sync>]",
            "show the last run of each sync",
            &[],
            not_built
        ),
        action!(
            "conflicts",
            "[<sync>]",
            "list conflicts waiting for an answer",
            &[],
            not_built
        ),
        action!(
            "trash",
            "<sync>",
            "list what a sync has kept",
            &[],
            not_built
        ),
        action!(
            "reset",
            "<sync>",
            "forget a sync's snapshot",
            &[],
            not_built
        ),
    ],
};

async fn not_built(_: Arc<App>, _: Args) -> Result<(), Failure> {
    Err(Failure::new(
        ErrorKind::Unsupported,
        "cli.sync.not-built",
        "'ferry sync' is not built yet: the sync engine is not reachable through the API in \
         this build (ROADMAP §2, phase 1). Nothing was done",
    ))
}

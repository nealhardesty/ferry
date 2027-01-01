//! `ferry resume`: ends a pause (SPEC §28.6).

use std::sync::Arc;

use serde::Serialize;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action};

pub(crate) const COMMAND: Command = Command {
    name: "resume",
    summary: "let all syncs, or one, go on after 'ferry pause'",
    about: "What was missed meanwhile is one run.",
    actions: &[action!("", "[<sync>]", "let it go on", &[], run)],
};

#[derive(Serialize)]
struct Resumed {
    /// The sync. `None`: all of them.
    sync: Option<String>,
    /// It was paused.
    was_paused: bool,
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.maybe();
    args.done()?;
    let sync = match &name {
        Some(name) => Some(app.sync(name).await?.sync),
        None => None,
    };
    let core = app.core().await?;
    let pauses = core.pauses();
    if let (Some(sync), Some(_)) = (&sync, pauses.all) {
        return Err(Failure::usage(format!(
            "all syncs are paused, and go on together: 'ferry resume'. To keep the others \
             paused, pause them one by one; \"{}\" can be run now with 'ferry sync run'",
            sync.settings.name
        )));
    }
    core.resume(sync.as_ref().map(|sync| sync.id))?;
    let resumed = Resumed {
        was_paused: match &sync {
            Some(sync) => pauses.syncs.contains_key(&sync.id),
            None => pauses.all.is_some() || !pauses.syncs.is_empty(),
        },
        sync: sync.map(|sync| sync.settings.name),
    };
    app.out.result(&resumed, |resumed| {
        let what = match (&resumed.sync, resumed.was_paused) {
            (Some(name), true) => format!("\"{name}\" goes on"),
            (Some(name), false) => format!("\"{name}\" was not paused"),
            (None, true) => "All syncs go on".to_owned(),
            (None, false) => "Nothing was paused".to_owned(),
        };
        format!("{what}.")
    });
    Ok(())
}

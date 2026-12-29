//! `ferry mkdir`: create a folder.

use std::sync::Arc;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action};

pub(crate) const COMMAND: Command = Command {
    name: "mkdir",
    summary: "create a folder, and its parents",
    about: "Succeeds when the folder is already there. On a server that has no empty folders\n\
            (S3) the folder appears when something is put in it.",
    actions: &[action!(
        "",
        "<location>:<path>",
        "create a folder",
        &[],
        run
    )],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let target = app.target(&args.next("<location>:<path>")?).await?;
    args.done()?;
    if target.path.is_empty() {
        return Err(Failure::usage("which folder? <location>:<path>"));
    }
    let core = app.core().await?;
    let made = core
        .create_folder(target.location.id, target.path.clone())
        .await?;
    app.out.result(&made, |_| String::new());
    Ok(())
}

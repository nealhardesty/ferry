//! `ferry mkdir`: create a folder.

use std::sync::Arc;

use crate::app::{App, Folder};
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
    let folder = app.folder(&args.next("<location>:<path>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let whole = match &folder {
        Folder::In(target) => target.path.is_empty(),
        Folder::Outside(connection, path) => connection.is_some() && path.is_empty(),
    };
    if whole {
        return Err(Failure::usage("which folder? <location>:<path>"));
    }
    match folder {
        Folder::In(target) => {
            let made = core.create_folder(target.location.id, target.path).await?;
            app.out.result(&made, |_| String::new());
        }
        Folder::Outside(connection, path) => {
            core.create_outside(connection, path.clone()).await?;
            app.out
                .result(&serde_json::json!({ "path": path }), |_| String::new());
        }
    }
    Ok(())
}

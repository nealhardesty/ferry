//! `ferry mv`: rename or move inside one location.

use std::sync::Arc;

use ferry_ffi::{EntryKind, ErrorKind};

use crate::app::{App, base_name, join};
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action};

pub(crate) const COMMAND: Command = Command {
    name: "mv",
    summary: "rename or move a file or folder inside one location",
    about: "A folder moves with everything in it. Nothing is overwritten: when the new name is\n\
            taken the command fails with status 7. When the destination is a folder that is\n\
            there, the entry is moved into it. To move between two locations, 'ferry cp' and\n\
            then 'ferry rm': a move across locations is a copy and a delete, and ferry will not\n\
            pretend otherwise.",
    actions: &[action!(
        "",
        "<location>:<from> <location>:<to>",
        "rename or move",
        &[],
        run
    )],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let from = app.target(&args.next("<location>:<from>")?).await?;
    let to = app.address(&args.next("<location>:<to>")?).await?;
    args.done()?;
    if from.location.id != to.location.id {
        return Err(Failure::new(
            ErrorKind::Unsupported,
            "cli.mv.across-locations",
            "the two are in different locations: use 'ferry cp' and then 'ferry rm'",
        ));
    }
    if from.path.is_empty() {
        return Err(Failure::usage("a location's root cannot be moved"));
    }
    let core = app.core().await?;
    let mut destination = to.path.clone();
    let into_folder = match core.stat(to.location.id, to.path.clone()).await {
        Ok(entry) => entry.kind == EntryKind::Folder,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if into_folder {
        destination = join(&to.path, base_name(&from.path));
    }
    let moved = core
        .rename(from.location.id, from.path.clone(), destination)
        .await?;
    app.out.result(&moved, |_| String::new());
    Ok(())
}

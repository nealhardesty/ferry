//! `ferry cp`: copy between locations, or within one.

use std::sync::Arc;

use ferry_ffi::EntryKind;

use crate::app::{App, base_name};
use crate::args::{Args, Flag};
use crate::cmd::put::{is_folder, summary};
use crate::fail::Failure;
use crate::{Command, action};

const FLAGS: &[Flag] = &[
    Flag::switch("recursive", "copy a folder and everything in it").short('r'),
    Flag::switch("force", "replace what is already there").short('f'),
];

pub(crate) const COMMAND: Command = Command {
    name: "cp",
    summary: "copy files and folders between locations, or within one",
    about: "Content goes from location to location without touching this machine's disk. Into or\n\
            out of a vault it is encrypted or decrypted on the way: 'ferry cp -r Photos:\n\
            Backup:photos' with Backup a vault is an encrypted backup. When the destination\n\
            is a folder that is there, the copy goes into it under its own name. In a folder,\n\
            a file already there is left alone and listed unless --force is given.",
    actions: &[action!(
        "",
        "<location>:<from> <location>[:<to>]",
        "copy",
        FLAGS,
        run
    )],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let from = app.target(&args.next("<location>:<from>")?).await?;
    let to_text = args.next("<location>[:<to>]")?;
    let to = app.target(&to_text).await?;
    args.done()?;
    let core = app.core().await?;
    let source = core.stat(from.location.id, from.path.clone()).await?;
    if source.kind == EntryKind::Folder && !args.has("recursive") {
        return Err(Failure::usage(format!(
            "{} is a folder: copy it with --recursive",
            from.shown()
        )));
    }
    let into = to_text.ends_with('/') || is_folder(&app, &to).await?;
    let destination = if into && !from.path.is_empty() {
        to.child(base_name(&from.path))
    } else {
        to.path.clone()
    };
    let job = core.copy(
        from.location.id,
        from.path.clone(),
        to.location.id,
        destination,
        args.has("force"),
    )?;
    let report = app.wait(job).await?;
    app.out.result(&report, |report| summary("copied", report));
    Ok(())
}

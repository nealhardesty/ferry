//! `ferry get`: bring files from a location down to this machine.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_ffi::{EntryKind, FileReport, ListRequest, SkippedEntry};

use crate::app::{App, base_name};
use crate::args::{Args, Flag};
use crate::cmd::ls::all_entries;
use crate::cmd::put::{add, summary};
use crate::fail::Failure;
use crate::{Command, action};

const FLAGS: &[Flag] = &[
    Flag::switch("recursive", "bring a folder and everything in it").short('r'),
    Flag::switch("force", "replace what is already there").short('f'),
    crate::app::SKIP_UNREADABLE,
];

pub(crate) const COMMAND: Command = Command {
    name: "get",
    summary: "bring files from a location down to this machine",
    about: "Without a destination the file lands in the current folder under its own name;\n\
            a destination that is a folder takes it the same way. A file appears only when\n\
            it is whole. Out of a vault, content is decrypted on the way. Nothing is\n\
            replaced without --force. Modified times are kept.\n\n\
            Out of a damaged vault, --skip-unreadable brings what can still be decrypted and\n\
            leaves out the entries that cannot, where the command would otherwise fail.",
    actions: &[action!(
        "",
        "<location>:<path> [<file-or-folder>]",
        "download",
        FLAGS,
        run
    )],
};

async fn fetch_file(
    app: &App,
    location_id: i64,
    path: &str,
    to: &Path,
    force: bool,
    in_tree: bool,
    total: &mut FileReport,
) -> Result<(), Failure> {
    let core = app.core().await?;
    let job = core.download(
        location_id,
        path.to_owned(),
        to.to_string_lossy().into_owned(),
        force,
    )?;
    match app.wait(job).await {
        Ok(report) => add(total, report),
        Err(failure) if in_tree && failure.code() == "files.exists" => {
            total.skipped.push(SkippedEntry {
                path: path.to_owned(),
                reason: "exists".to_owned(),
            });
        }
        Err(failure) => return Err(failure),
    }
    Ok(())
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    app.skip_unreadable(&args);
    let target = app.target(&args.next("<location>:<path>")?).await?;
    let local = PathBuf::from(args.maybe().unwrap_or_else(|| ".".to_owned()));
    args.done()?;
    let (recursive, force) = (args.has("recursive"), args.has("force"));
    let core = app.core().await?;
    let entry = core.stat(target.location.id, target.path.clone()).await?;
    let name = if target.path.is_empty() {
        target.location.name.clone()
    } else {
        base_name(&target.path).to_owned()
    };
    let to = if local.is_dir() {
        local.join(&name)
    } else {
        local
    };
    let mut total = FileReport::default();
    if entry.kind != EntryKind::Folder {
        fetch_file(
            &app,
            target.location.id,
            &target.path,
            &to,
            force,
            false,
            &mut total,
        )
        .await?;
    } else {
        if !recursive {
            return Err(Failure::usage(format!(
                "{} is a folder: bring it with --recursive",
                target.shown()
            )));
        }
        let everything = ListRequest {
            show_hidden: true,
            ..ListRequest::default()
        };
        let mut folders: Vec<(String, PathBuf)> = vec![(target.path.clone(), to)];
        while let Some((remote, folder)) = folders.pop() {
            std::fs::create_dir_all(&folder)
                .map_err(|error| Failure::io("cli.get.folder", &folder, &error))?;
            total.folders += 1;
            let entries =
                all_entries(&app, target.location.id, &remote, everything.clone()).await?;
            for entry in entries {
                let here = folder.join(&entry.name);
                match entry.kind {
                    EntryKind::Folder => folders.push((entry.path, here)),
                    EntryKind::File => {
                        fetch_file(
                            &app,
                            target.location.id,
                            &entry.path,
                            &here,
                            force,
                            true,
                            &mut total,
                        )
                        .await?;
                    }
                    EntryKind::Link | EntryKind::Other => total.skipped.push(SkippedEntry {
                        path: entry.path,
                        reason: if entry.kind == EntryKind::Link {
                            "link"
                        } else {
                            "special"
                        }
                        .to_owned(),
                    }),
                }
            }
        }
    }
    app.out.result(&total, |total| summary("fetched", total));
    Ok(())
}

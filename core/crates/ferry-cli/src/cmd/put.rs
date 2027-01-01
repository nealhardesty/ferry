//! `ferry put`: send files from this machine into a location.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_ffi::{EntryKind, ErrorKind, FileReport, SkippedEntry};

use crate::app::{App, Target, join};
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const FLAGS: &[Flag] = &[
    Flag::switch("recursive", "send a folder and everything in it").short('r'),
    Flag::switch("force", "replace what is already there").short('f'),
];

pub(crate) const COMMAND: Command = Command {
    name: "put",
    summary: "send files from this machine into a location",
    about: "With one source, the destination is the new file's path; when it is a folder that\n\
            is there, or ends in '/', the file goes into it under its own name. With several\n\
            sources the destination is always a folder. Into a vault, content is encrypted on\n\
            the way and nothing is written anywhere else. Nothing is replaced without --force:\n\
            a file that is already there fails the command with status 7, or in a folder sent\n\
            with --recursive is left alone and listed. Symbolic links are listed and not\n\
            followed. Modified times are kept where the location can set one.",
    actions: &[action!(
        "",
        "<file>... <location>[:<path>]",
        "upload",
        FLAGS,
        run
    )],
};

/// What a transfer did, in one line.
pub(crate) fn summary(verb: &str, report: &FileReport) -> String {
    let mut text = format!(
        "{verb} {} file{}, {}",
        report.files,
        if report.files == 1 { "" } else { "s" },
        out::size(report.bytes)
    );
    if report.folders > 0 {
        text.push_str(&format!(
            ", {} folder{}",
            report.folders,
            if report.folders == 1 { "" } else { "s" }
        ));
    }
    for skipped in &report.skipped {
        text.push_str(&format!(
            "\nleft alone ({}): {}",
            skipped.reason, skipped.path
        ));
    }
    text
}

/// Adds what one job did to a running total.
pub(crate) fn add(total: &mut FileReport, report: FileReport) {
    total.files += report.files;
    total.folders += report.folders;
    total.bytes += report.bytes;
    total.millis += report.millis;
    total.skipped.extend(report.skipped);
}

/// Whether a path in a location is a folder that is there.
pub(crate) async fn is_folder(app: &App, target: &Target) -> Result<bool, Failure> {
    if target.path.is_empty() {
        return Ok(true);
    }
    let core = app.core().await?;
    match core.stat(target.location.id, target.path.clone()).await {
        Ok(entry) => Ok(entry.kind == EntryKind::Folder),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn file_name(app: &App, path: &Path) -> Result<String, Failure> {
    let absolute = std::fs::canonicalize(app.at(path)?)
        .map_err(|error| Failure::io("cli.put.source", path, &error))?;
    absolute
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| Failure::usage(format!("{} has no name to send it under", path.display())))
}

async fn send_file(
    app: &App,
    source: &Path,
    location_id: i64,
    path: String,
    force: bool,
    in_tree: bool,
    total: &mut FileReport,
) -> Result<(), Failure> {
    let core = app.core().await?;
    let job = core.upload(
        app.at(source)?.to_string_lossy().into_owned(),
        location_id,
        path.clone(),
        force,
    )?;
    match app.wait(job).await {
        Ok(report) => add(total, report),
        Err(failure) if in_tree && failure.code() == "files.exists" => {
            total.skipped.push(SkippedEntry {
                path,
                reason: "exists".to_owned(),
            });
        }
        Err(failure) => return Err(failure),
    }
    Ok(())
}

async fn send_tree(
    app: &App,
    source: &Path,
    location_id: i64,
    path: String,
    force: bool,
    total: &mut FileReport,
) -> Result<(), Failure> {
    let core = app.core().await?;
    // Folders still to send: (on this machine, in the location).
    let mut folders: Vec<(PathBuf, String)> = vec![(source.to_owned(), path)];
    while let Some((folder, remote)) = folders.pop() {
        core.create_folder(location_id, remote.clone()).await?;
        total.folders += 1;
        let mut entries: Vec<PathBuf> = std::fs::read_dir(app.at(&folder)?)
            .map_err(|error| Failure::io("cli.put.source", &folder, &error))?
            .filter_map(Result::ok)
            // The name as it was typed, for what is said about it.
            .map(|entry| folder.join(entry.file_name()))
            .collect();
        entries.sort();
        for entry in entries {
            let name = entry
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let kind = std::fs::symlink_metadata(app.at(&entry)?)
                .map_err(|error| Failure::io("cli.put.source", &entry, &error))?
                .file_type();
            let to = join(&remote, &name);
            if kind.is_dir() {
                folders.push((entry, to));
            } else if kind.is_file() {
                send_file(app, &entry, location_id, to, force, true, total).await?;
            } else {
                total.skipped.push(SkippedEntry {
                    path: entry.to_string_lossy().into_owned(),
                    reason: if kind.is_symlink() { "link" } else { "special" }.to_owned(),
                });
            }
        }
    }
    Ok(())
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let mut words = args.rest();
    let Some(destination) = words.pop() else {
        return Err(Failure::usage("missing <file> and <location>[:<path>]"));
    };
    if words.is_empty() {
        return Err(Failure::usage(
            "missing <file>: ferry put <file>... <location>[:<path>]",
        ));
    }
    let target = app.target(&destination).await?;
    let into = words.len() > 1 || destination.ends_with('/') || is_folder(&app, &target).await?;
    let (recursive, force) = (args.has("recursive"), args.has("force"));
    let mut total = FileReport::default();
    for word in &words {
        let source = Path::new(word);
        let found = std::fs::metadata(app.at(source)?)
            .map_err(|error| Failure::io("cli.put.source", source, &error))?;
        let to = if into {
            target.child(&file_name(&app, source)?)
        } else {
            target.path.clone()
        };
        if found.is_dir() {
            if !recursive {
                return Err(Failure::usage(format!(
                    "{word} is a folder: send it with --recursive"
                )));
            }
            send_tree(&app, source, target.location.id, to, force, &mut total).await?;
        } else {
            send_file(
                &app,
                source,
                target.location.id,
                to,
                force,
                false,
                &mut total,
            )
            .await?;
        }
    }
    app.out.result(&total, |total| summary("sent", total));
    Ok(())
}

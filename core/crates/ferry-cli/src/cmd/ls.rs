//! `ferry ls`: list a folder in any location.

use std::sync::Arc;

use ferry_ffi::{EntryKind, FileEntry, ListRequest, SortKey};
use serde::Serialize;

use crate::app::{App, Folder};
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const FLAGS: &[Flag] = &[
    Flag::switch("long", "show kind, size and modified time").short('l'),
    Flag::switch("all", "show hidden entries too").short('a'),
    Flag::value("sort", "KEY", "name (the default), modified or size"),
    Flag::switch("reverse", "last first").short('r'),
    Flag::switch("mixed", "do not put folders first"),
    crate::app::SKIP_UNREADABLE,
];

pub(crate) const COMMAND: Command = Command {
    name: "ls",
    summary: "list a folder, here or anywhere",
    about: "Lists the root of a location, or a folder in it. Inside a vault the names are the\n\
            real ones: the vault is unlocked for this command.\n\n\
            A folder of this computer is written ~/folder or /folder, and one of a\n\
            connection CONNECTION:folder; neither has to be a location.\n\n\
            At the top of an SMB connection to all of a server's shares, the list is the\n\
            shares you can open (marked 's' with --long); a path begins with one.\n\n\
            A folder of a vault with a damaged file is not listed: the command fails,\n\
            because a list with a name missing looks like a list of everything.\n\
            --skip-unreadable lists it anyway, without the damaged files, to get at what is\n\
            left of a damaged vault. 'cat' and 'get' take the same flag.",
    actions: &[action!(
        "",
        "<location>[:<path>]",
        "list a folder",
        FLAGS,
        run
    )],
};

/// What `ferry ls --json` prints.
#[derive(Serialize)]
struct Listing {
    /// Nothing for a folder of this computer or of a connection that is no
    /// location.
    location: Option<String>,
    location_id: Option<i64>,
    path: String,
    entries: Vec<FileEntry>,
}

/// One letter for what an entry is, as `ls -l` has.
pub(crate) const fn kind_letter(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "-",
        EntryKind::Folder => "d",
        EntryKind::Link => "l",
        EntryKind::Other => "?",
    }
}

/// Every entry of a folder, page by page.
pub(crate) async fn all_entries(
    app: &App,
    location_id: i64,
    path: &str,
    request: ListRequest,
) -> Result<Vec<FileEntry>, Failure> {
    let core = app.core().await?;
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = core
            .list(
                location_id,
                path.to_owned(),
                ListRequest {
                    cursor,
                    limit: 1000,
                    ..request.clone()
                },
            )
            .await?;
        entries.extend(page.entries);
        match page.next {
            Some(next) => cursor = Some(next),
            None => return Ok(entries),
        }
    }
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    app.skip_unreadable(&args);
    let folder = app.folder(&args.next("<location>[:<path>]")?).await?;
    args.done()?;
    let sort = match args.value("sort") {
        None | Some("name") => SortKey::Name,
        Some("modified") => SortKey::Modified,
        Some("size") => SortKey::Size,
        Some(other) => {
            return Err(Failure::usage(format!(
                "--sort {other}: name, modified or size"
            )));
        }
    };
    let request = ListRequest {
        sort,
        descending: args.has("reverse"),
        folders_first: !args.has("mixed"),
        show_hidden: args.has("all"),
        ..ListRequest::default()
    };
    let listing = match folder {
        Folder::In(target) => Listing {
            entries: all_entries(&app, target.location.id, &target.path, request).await?,
            location: Some(target.location.name),
            location_id: Some(target.location.id),
            path: target.path,
        },
        Folder::Outside(connection, path) => {
            let core = app.core().await?;
            Listing {
                entries: core.list_outside(connection, path.clone(), request).await?,
                location: None,
                location_id: None,
                path,
            }
        }
    };
    let long = args.has("long");
    app.out.result(&listing, |listing| {
        if !long {
            return listing
                .entries
                .iter()
                .map(|entry| match entry.kind {
                    EntryKind::Folder => format!("{}/\n", entry.name),
                    _ => format!("{}\n", entry.name),
                })
                .collect();
        }
        let rows: Vec<Vec<String>> = listing
            .entries
            .iter()
            .map(|entry| {
                vec![
                    // A share of a server is a folder that is not one to
                    // rename or delete (SPEC §8.11).
                    if entry.share {
                        "s"
                    } else {
                        kind_letter(entry.kind)
                    }
                    .to_owned(),
                    entry.size.map(out::size).unwrap_or_default(),
                    entry.modified_ms.map(out::time).unwrap_or_default(),
                    entry.name.clone(),
                ]
            })
            .collect();
        if rows.is_empty() {
            String::new()
        } else {
            out::table(&["", "SIZE>", "MODIFIED (UTC)", "NAME"], &rows)
        }
    });
    Ok(())
}

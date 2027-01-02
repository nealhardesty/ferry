//! `ferry location`: the folders ferry works in.

use std::sync::Arc;

use ferry_config::Kind;
use ferry_ffi::{LocationAbilities, LocationDraft, LocationKind, LocationRecord, ProbeFinding};

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const ADD: &[Flag] = &[
    Flag::value(
        "connection",
        "CONNECTION",
        "a folder on a server, not on this machine",
    ),
    Flag::value(
        "path",
        "PATH",
        "with --connection: the folder on the server",
    ),
    Flag::switch("create", "create the folder if it is not there"),
    Flag::switch("no-probe", "do not try the location now; add it for later"),
];

pub(crate) const COMMAND: Command = Command {
    name: "location",
    summary: "add, list, probe and remove locations",
    about: "A location is a folder ferry works in: one on this machine, or one on a\n\
            connection (a share, a bucket, a drive). Files are addressed through it:\n  \
            ferry location add Papers ~/Documents/papers\n  \
            ferry location add NAS --connection nas --path backups\n  \
            ferry ls Papers:\n\n\
            Adding a location probes it: ferry writes, renames and deletes a few small files\n\
            in a folder of its own to learn what the location can really do, and removes them.",
    actions: &[
        action!(
            "add",
            "<name> [<folder>]",
            "add a folder on this machine, or with --connection one on a server",
            ADD,
            add
        ),
        action!("list", "", "list the locations", LIST, list),
        action!(
            "show",
            "<location>",
            "show one location and what it can do",
            &[],
            show
        ),
        action!(
            "rename",
            "<location> <new-name>",
            "rename a location",
            &[],
            rename
        ),
        action!(
            "pick",
            "<location> <folder>",
            "pick the folder on this machine for a location that came from a backup",
            PICK,
            pick
        ),
        action!(
            "probe",
            "<location>",
            "find out again what the location can do",
            &[],
            probe
        ),
        action!(
            "usage",
            "<location>",
            "show the space used and free",
            &[],
            usage
        ),
        action!(
            "remove",
            "<location>",
            "remove a location from ferry; no file is touched",
            &[],
            remove
        ),
    ],
};

const PICK: &[Flag] = &[Flag::switch(
    "create",
    "create the folder if it is not there",
)];

const LIST: &[Flag] =
    &[Flag::switch("all", "also the folders inside locations that syncs join").short('a')];

fn kind(location: &LocationRecord) -> &'static str {
    match location.kind {
        LocationKind::Device => "device",
        LocationKind::ICloud => "icloud",
        LocationKind::Remote => "connection",
        LocationKind::Vault => "vault",
    }
}

fn abilities_line(abilities: &LocationAbilities) -> String {
    let mut names: Vec<String> = abilities
        .abilities
        .iter()
        .map(|ability| {
            serde_json::to_value(ability)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("{ability:?}"))
        })
        .collect();
    names.sort();
    names.join(", ")
}

fn describe(location: &LocationRecord) -> String {
    let mut text = format!(
        "location  {} (#{})\nkind      {}\n",
        location.name,
        location.id,
        kind(location)
    );
    if let Some(connection) = location.connection_id {
        text.push_str(&format!("on        connection #{connection}\n"));
    }
    if !location.path.is_empty() {
        text.push_str(&format!("path      {}\n", location.path));
    }
    if location.waits_to_be_picked {
        let was = location.was.as_deref().unwrap_or("not known");
        text.push_str(&format!(
            "waits     its folder was not picked on this machine: 'ferry location pick'\n\
             was       {was}\n"
        ));
    }
    if let Some(vault) = location.vault_id {
        text.push_str(&format!("vault     #{vault}\n"));
    }
    if let (Some(parent), Some(path)) = (location.parent_location_id, &location.parent_path) {
        text.push_str(&format!(
            "folder of location #{parent}, at {path}: one of a sync's folders, not a location of its \
             own\n"
        ));
    }
    match &location.abilities {
        Some(abilities) => {
            text.push_str(&format!("can       {}\n", abilities_line(abilities)));
            text.push_str(&format!(
                "times to  {} ms\n",
                abilities.modified_precision_ms
            ));
        }
        None => text.push_str("can       not probed yet: 'ferry location probe'\n"),
    }
    if let Some(probed) = location.probed_ms {
        text.push_str(&format!("probed    {} UTC\n", out::time(probed)));
    }
    text
}

async fn add(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<name>")?;
    let folder = args.maybe();
    args.done()?;
    let core = app.core().await?;
    app.is_free(Kind::Location, &name).await?;
    let draft = match (args.value("connection"), folder) {
        (Some(_), Some(_)) => {
            return Err(Failure::usage(
                "give a folder on this machine, or --connection with --path, not both",
            ));
        }
        (Some(connection), None) => LocationDraft {
            name,
            connection_id: Some(app.connection(connection).await?.id),
            path: args.value("path").unwrap_or("").to_owned(),
            bookmark: None,
            create_folder: args.has("create"),
            probe: !args.has("no-probe"),
        },
        (None, Some(folder)) => {
            if args.has("path") {
                return Err(Failure::usage("--path goes with --connection"));
            }
            // Kept absolute, so the location means the same folder
            // whatever directory a later command is run from.
            let absolute = std::path::absolute(app.folder_path(&folder)?).map_err(|error| {
                Failure::io("cli.location.folder", std::path::Path::new(&folder), &error)
            })?;
            LocationDraft {
                name,
                connection_id: None,
                path: absolute.to_string_lossy().into_owned(),
                bookmark: None,
                create_folder: args.has("create"),
                probe: !args.has("no-probe"),
            }
        }
        (None, None) => {
            return Err(Failure::usage(
                "missing <folder>, or --connection for a folder on a server",
            ));
        }
    };
    let change = app.changes_setup().await?;
    let added = core.add_location(draft).await?;
    app.record(change).await?;
    app.out
        .result(&added, |added| format!("added\n{}", describe(added)));
    Ok(())
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let mut locations = core.locations().await?;
    // A folder that is a sync's side is not a place the user added
    // (SPEC §6.21): it is listed only when asked for.
    if !args.has("all") {
        locations.retain(|location| !location.hidden);
    }
    app.out.result(&locations, |locations| {
        if locations.is_empty() {
            return "no locations yet: 'ferry location add NAME FOLDER'".to_owned();
        }
        let rows: Vec<Vec<String>> = locations
            .iter()
            .map(|location| {
                vec![
                    location.id.to_string(),
                    location.name.clone(),
                    kind(location).to_owned(),
                    match (location.connection_id, location.vault_id) {
                        (Some(connection), _) => format!("connection #{connection}"),
                        (None, Some(vault)) => format!("vault #{vault}"),
                        (None, None) => String::new(),
                    },
                    if location.waits_to_be_picked {
                        "(to be picked)".to_owned()
                    } else {
                        location.path.clone()
                    },
                ]
            })
            .collect();
        out::table(&["ID>", "NAME", "KIND", "ON", "PATH"], &rows)
    });
    Ok(())
}

async fn show(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let location = app.location(&args.next("<location>")?).await?;
    args.done()?;
    app.out.result(&location, describe);
    Ok(())
}

async fn rename(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let location = app.location(&args.next("<location>")?).await?;
    let name = args.next("<new-name>")?;
    args.done()?;
    let core = app.core().await?;
    if name != location.name {
        app.is_free(Kind::Location, &name).await?;
    }
    let change = app.changes_setup().await?;
    let renamed = core.rename_location(location.id, name).await?;
    app.record(change).await?;
    app.out.result(&renamed, |_| String::new());
    Ok(())
}

async fn pick(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let location = app.location(&args.next("<location>")?).await?;
    let folder = args.next("<folder>")?;
    args.done()?;
    let path = app.folder_path(&folder)?;
    let mut change = app.changes_setup().await?;
    let core = app.core().await?;
    core.pick_location_folder(location.id, path, None, args.has("create"))
        .await?;
    change.name_what_came(&core).await?;
    let picked = core.location(location.id).await?;
    app.record(change).await?;
    app.out.result(&picked, describe);
    Ok(())
}

async fn probe(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let target = app.target(&args.next("<location>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let summary = app.ended(core.probe_location(target.location.id)?).await?;
    app.out.result(&summary, |summary| {
        let rows: Vec<Vec<String>> = summary
            .lines
            .iter()
            .map(|line| {
                vec![
                    serde_json::to_value(line.ability)
                        .ok()
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                    match line.finding {
                        ProbeFinding::Present => "yes",
                        ProbeFinding::Absent => "no",
                        ProbeFinding::Untested => "not tried",
                    }
                    .to_owned(),
                    if line.declared { "yes" } else { "no" }.to_owned(),
                    if line.surprised {
                        format!("SURPRISE: {}", line.note)
                    } else {
                        line.note.clone()
                    },
                ]
            })
            .collect();
        let mut text = out::table(&["ABILITY", "FOUND", "DECLARED", "NOTE"], &rows);
        for note in &summary.notes {
            text.push_str(&format!("{note}\n"));
        }
        text
    });
    Ok(())
}

async fn usage(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let target = app.target(&args.next("<location>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let usage = core.location_usage(target.location.id).await?;
    app.out.result(&usage, |usage| {
        let show = |value: Option<u64>| value.map_or_else(|| "unknown".to_owned(), out::size);
        format!(
            "used       {}\navailable  {}\ntotal      {}",
            show(usage.used),
            show(usage.available),
            show(usage.total)
        )
    });
    Ok(())
}

async fn remove(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let location = app.location(&args.next("<location>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let change = app.changes_setup().await?;
    change.may_remove(Kind::Location, &location.name)?;
    core.remove_location(location.id).await?;
    app.record(change).await?;
    app.out.result(&location, |location| {
        format!(
            "removed \"{}\" from ferry; its files were not touched",
            location.name
        )
    });
    Ok(())
}

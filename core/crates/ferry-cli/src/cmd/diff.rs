//! `ferry diff`: two text files, or a conflict's two versions, line by
//! line (SPEC §6.22).

use std::sync::Arc;

use ferry_ffi::{CompareStatus, DiffLineKind, TextComparison};

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::{EXIT_DIFFERENT, Failure};
use crate::{Command, action};

const FLAGS: &[Flag] = &[
    Flag::value(
        "conflict",
        "<number>",
        "compare a conflict's two versions, by its number in 'ferry sync conflicts'",
    ),
    Flag::value(
        "context",
        "<lines>",
        "unchanged lines to show around each change (3)",
    ),
    crate::app::SKIP_UNREADABLE,
];

pub(crate) const COMMAND: Command = Command {
    name: "diff",
    summary: "compare two text files, or a conflict's two versions, line by line",
    about: "The first file is the 'before' and the second the 'after': lines only in the first\n\
            are marked '-', lines only in the second '+'. The files may be in different\n\
            locations, and inside vaults: both are read into memory and nothing is written to\n\
            this machine. With --conflict the first folder's version is the first and the\n\
            other folder's the second.\n\n\
            Files over 1 MB and files that are not UTF-8 text are not compared, and the\n\
            command says which. Status 0 means the same; 24 means different, or not compared.",
    actions: &[action!(
        "",
        "[<location>:<path> <location>:<path>]",
        "print what changed between two files",
        FLAGS,
        run
    )],
};

fn describe(found: &TextComparison) -> String {
    match found.status {
        CompareStatus::Same => return "The same.".to_owned(),
        CompareStatus::TooLarge => {
            return "Not compared: a file is larger than 1 MB.".to_owned();
        }
        CompareStatus::NotText => return "Not compared: a file is not text.".to_owned(),
        CompareStatus::Different => {}
    }
    let mut text = String::new();
    for hunk in &found.hunks {
        text.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            hunk.left_start, hunk.left_count, hunk.right_start, hunk.right_count
        ));
        for line in &hunk.lines {
            text.push(match line.kind {
                DiffLineKind::Unchanged => ' ',
                DiffLineKind::Removed => '-',
                DiffLineKind::Added => '+',
            });
            text.push_str(&line.text);
            text.push('\n');
        }
    }
    text.push_str(&format!("{} added, {} removed", found.added, found.removed));
    if found.only_line_endings {
        text.push_str("; only the line endings differ");
    }
    if found.coarse {
        text.push_str("; too different to list the smallest changes");
    }
    text
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let context = args.number::<u32>("context")?.unwrap_or(3);
    app.skip_unreadable(&args);
    let found = if let Some(number) = args.value("conflict") {
        let id: i64 = number.trim_start_matches('#').parse().map_err(|_| {
            Failure::usage(format!(
                "--conflict {number}: a conflict's number, as 'ferry sync conflicts' lists it"
            ))
        })?;
        args.done()?;
        let core = app.core().await?;
        let conflict = core.conflict(id).await?;
        // Each side may be a vault's inside.
        for location in [conflict.hub_location_id, conflict.target_location_id] {
            if let Some(vault) = core.location(location).await?.vault_id {
                app.unlock(vault).await?;
            }
        }
        core.compare_conflict(id, context).await?
    } else {
        let left = args.next("<location>:<path>")?;
        let right = args.next("<location>:<path>")?;
        args.done()?;
        let left = app.target(&left).await?;
        let right = app.target(&right).await?;
        app.core()
            .await?
            .compare_files(
                left.location.id,
                left.path,
                right.location.id,
                right.path,
                context,
            )
            .await?
    };
    app.out.result(&found, describe);
    if found.status == CompareStatus::Same {
        Ok(())
    } else {
        Err(Failure::Quiet(EXIT_DIFFERENT))
    }
}

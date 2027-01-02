//! `ferry save`: save standard input as a file, checked against the
//! version that was read (SPEC §9.3).
//!
//! It is the editor's save, from a pipe: the content goes into the store
//! a piece at a time and is never written to this machine's disk, a
//! vault's included. `ferry put` sends a file that is on disk already.

use std::io::Read;
use std::sync::Arc;

use ferry_ffi::{ErrorKind, FileVersion, SaveMode, SaveResult};

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const FLAGS: &[Flag] = &[
    Flag::value(
        "since",
        "MILLISECONDS",
        "the file's modified time when it was read ('ferry stat --json'): refuse if it has changed",
    ),
    Flag::value(
        "size",
        "BYTES",
        "the file's size when it was read: refuse if it has changed",
    ),
    Flag::value(
        "tag",
        "VERSION",
        "the file's version tag when it was read: refuse if it has changed",
    ),
    Flag::switch(
        "keep-both",
        "if it has changed, save beside it as a conflict copy instead of refusing",
    ),
];

pub(crate) const COMMAND: Command = Command {
    name: "save",
    summary: "save standard input as a file, without replacing someone else's change",
    about: "Reads standard input to its end and saves it as the file, however large: it goes\n\
            into the location a piece at a time, and nothing is written to this machine's disk,\n\
            which is what a file inside a vault needs. The file there is the old one, whole,\n\
            until the new one is complete.\n\n\
            With none of --since, --size and --tag the file is written whether or not one is\n\
            there. With any of them, the file is first compared with what you read: if it has\n\
            changed since, nothing is written and the status is 7, or with --keep-both your\n\
            version is saved beside it under a conflict name and the other is left alone.",
    actions: &[action!(
        "",
        "<location>:<path>",
        "save standard input",
        FLAGS,
        run
    )],
};

fn changed(path: &str) -> Failure {
    Failure::new(
        ErrorKind::Conflict,
        "files.changed",
        format!(
            "{path} has changed since it was read; nothing was written (--keep-both saves a copy beside it)"
        ),
    )
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let target = app.target(&args.next("<location>:<path>")?).await?;
    args.done()?;
    if target.path.is_empty() {
        return Err(Failure::usage(
            "a file needs a path: ferry save <location>:<path>",
        ));
    }
    let opened = FileVersion {
        place: None,
        size: args.number::<u64>("size")?,
        modified_ms: args.number::<i64>("since")?,
        version: args.value("tag").map(str::to_owned),
    };
    let checked = opened.size.is_some() || opened.modified_ms.is_some() || opened.version.is_some();
    let mode = match (checked, args.has("keep-both")) {
        (false, true) => {
            return Err(Failure::usage(
                "--keep-both needs what the file was when it was read: --since, --size or --tag",
            ));
        }
        (false, false) => SaveMode::Overwrite,
        (true, false) => SaveMode::IfUnchanged,
        (true, true) => SaveMode::ConflictCopy,
    };
    let core = app.core().await?;
    let stream = core
        .begin_save(
            target.location.id,
            target.path.clone(),
            checked.then_some(opened),
            mode,
            None,
        )
        .await?;
    // Known before a byte is read: do not swallow a long input for nothing.
    if stream.changed() && mode == SaveMode::IfUnchanged {
        stream.abort();
        return Err(changed(&target.shown()));
    }
    let piece = usize::try_from(stream.piece_limit())
        .unwrap_or(1 << 20)
        .min(1 << 20);
    let mut input = std::io::stdin().lock();
    loop {
        let mut bytes = vec![0_u8; piece];
        let mut filled = 0;
        // A pipe gives what it has: fill the piece before sending it.
        while filled < piece {
            match input.read(&mut bytes[filled..]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => {
                    stream.abort();
                    return Err(Failure::io(
                        "cli.save.input",
                        std::path::Path::new("standard input"),
                        &error,
                    ));
                }
            }
        }
        if filled == 0 {
            break;
        }
        bytes.truncate(filled);
        Arc::clone(&stream).write(bytes).await?;
        app.out.progress(&out::size(stream.written()));
        if filled < piece {
            break;
        }
    }
    app.out.progress_done();
    let result = stream.commit().await?;
    if !result.saved {
        return Err(changed(&target.shown()));
    }
    app.out.result(&result, |result: &SaveResult| {
        let name = result
            .item
            .as_ref()
            .map_or_else(|| target.path.clone(), |item| item.path.clone());
        let size = result
            .item
            .as_ref()
            .and_then(|item| item.size)
            .map(out::size)
            .unwrap_or_default();
        if result.as_copy {
            format!("it had changed: saved beside it as {name} ({size})")
        } else {
            format!("saved {name} ({size})")
        }
    });
    Ok(())
}

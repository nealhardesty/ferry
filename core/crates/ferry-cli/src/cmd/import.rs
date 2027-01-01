//! `ferry import`: bring files from this machine into a location through
//! the transfer queue (SPEC §9.1).
//!
//! `ferry put` sends one file at a time and waits; this is the job the
//! apps start when files are dropped on them: one entry in the queue for
//! the whole selection, with the name-clash rule the queue has.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ferry_ffi::{ClashPolicy, Core, ErrorKind, TransferRecord, TransferReport, TransferState};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const FLAGS: &[Flag] = &[Flag::value(
    "clash",
    "RULE",
    "when a name is already taken: skip (the default), replace or keep-both",
)];

pub(crate) const COMMAND: Command = Command {
    name: "import",
    summary: "bring files and folders from this machine in as one transfer",
    about: "Each source goes into the destination folder under its own name; a folder comes\n\
            with everything in it. It is one transfer, as when files are dropped on the\n\
            app: sources are never changed, a file is in place only when it is whole,\n\
            and into a vault the content is encrypted on the way. A file that cannot be\n\
            brought in is listed and the rest still come; the status is then 1.",
    actions: &[action!(
        "",
        "<file-or-folder>... <location>[:<folder>]",
        "import",
        FLAGS,
        run
    )],
};

/// What `ferry import --json` prints.
#[derive(Serialize)]
struct Imported {
    transfer: TransferRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<TransferReport>,
}

fn describe(imported: &Imported) -> String {
    let transfer = &imported.transfer;
    let mut text = format!(
        "imported {} item{}, {}",
        transfer.files_done,
        if transfer.files_done == 1 { "" } else { "s" },
        out::size(transfer.bytes_done)
    );
    if let Some(report) = &imported.report {
        if report.skipped > 0 {
            text.push_str(&format!(
                "\nleft alone (the name was already taken): {}",
                report.skipped
            ));
        }
        for failure in &report.failures {
            let detail = failure.error.detail();
            text.push_str(&format!(
                "\nfailed: {}: {}",
                failure.path,
                ferry_ffi::error_words(detail.code.clone())
                    .or(detail.message)
                    .unwrap_or(detail.code)
            ));
        }
    }
    text
}

/// Cancels the import when the command stops before its end.
struct Stops {
    core: Arc<Core>,
    transfer: i64,
}

impl Drop for Stops {
    fn drop(&mut self) {
        // An error means that it has ended.
        let _ = self.core.cancel_transfer(self.transfer);
    }
}

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let mut words = args.rest();
    let Some(destination) = words.pop() else {
        return Err(Failure::usage(
            "missing <file-or-folder> and <location>[:<folder>]",
        ));
    };
    if words.is_empty() {
        return Err(Failure::usage(
            "missing <file-or-folder>: ferry import <file-or-folder>... <location>[:<folder>]",
        ));
    }
    let clash = match args.value("clash") {
        None | Some("skip") => ClashPolicy::Skip,
        Some("replace") => ClashPolicy::Replace,
        Some("keep-both") => ClashPolicy::KeepBoth,
        Some(other) => {
            return Err(Failure::usage(format!(
                "--clash {other}: skip, replace or keep-both"
            )));
        }
    };
    // The queue wants whole paths, and says nothing useful about a source
    // that was never there: say it here.
    let mut sources = Vec::new();
    for word in &words {
        let path = Path::new(word);
        let whole = std::fs::canonicalize(app.at(path)?)
            .map_err(|error| Failure::io("cli.import.source", path, &error))?;
        sources.push(whole.to_string_lossy().into_owned());
    }
    let target = app.target(&destination).await?;
    let core = app.core().await?;
    let queued = core.queue_import(sources, target.location.id, target.path.clone(), clash)?;
    // The queue is the core's: without this it would go on in a daemon.
    let _stops = Stops {
        core: Arc::clone(&core),
        transfer: queued.id,
    };
    let transfer = loop {
        let now = core.transfer(queued.id).await?;
        match now.state {
            TransferState::Done | TransferState::Failed | TransferState::Cancelled => break now,
            _ => {}
        }
        if let Some(total) = now.bytes_total.filter(|total| *total > 0) {
            app.out.progress(&format!(
                "{:>3}%  {} of {}  {}",
                now.bytes_done.saturating_mul(100) / total,
                out::size(now.bytes_done),
                out::size(total),
                now.current.clone().unwrap_or_default()
            ));
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    };
    app.out.progress_done();
    let imported = Imported {
        report: core.transfer_report(transfer.id),
        transfer,
    };
    let failed = imported
        .report
        .as_ref()
        .map_or(0, |report| report.failure_count);
    if imported.transfer.state != TransferState::Done {
        let code = imported
            .transfer
            .error_code
            .clone()
            .unwrap_or_else(|| "transfer.failed".to_owned());
        let words = ferry_ffi::error_words(code.clone()).unwrap_or_else(|| code.clone());
        return Err(Failure::new(
            ErrorKind::Internal,
            &code,
            match &imported.transfer.error_path {
                Some(path) => format!("the import stopped at {path}: {words}"),
                None => format!("the import stopped: {words}"),
            },
        ));
    }
    app.out.result(&imported, describe);
    if failed > 0 {
        return Err(Failure::Quiet(1));
    }
    Ok(())
}

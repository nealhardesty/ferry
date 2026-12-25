//! `ferry rm`: delete files and folders.

use std::sync::Arc;

use ferry_ffi::FileReport;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action};

const FLAGS: &[Flag] = &[
    Flag::switch("recursive", "delete a folder and everything in it").short('r'),
    Flag::switch("force", "say nothing about what is not there").short('f'),
];

pub(crate) const COMMAND: Command = Command {
    name: "rm",
    summary: "delete files and folders",
    about: "There is no trash here and no undo: this is you deleting by hand. (A sync keeps\n\
            what it removes, SPEC §6.8; that is another thing.) A folder that is not empty\n\
            needs --recursive.",
    actions: &[action!("", "<location>:<path>...", "delete", FLAGS, run)],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let mut names = vec![args.next("<location>:<path>")?];
    names.extend(args.rest());
    let core = app.core().await?;
    let mut total = FileReport::default();
    for name in names {
        let target = app.target(&name).await?;
        if target.path.is_empty() {
            return Err(Failure::usage(format!(
                "{name} is a whole location: remove it with 'ferry location remove', which \
                 deletes no file"
            )));
        }
        let job = core.delete(
            target.location.id,
            target.path.clone(),
            args.has("recursive"),
        )?;
        match app.wait(job).await {
            Ok(report) => {
                total.files += report.files;
                total.folders += report.folders;
                total.bytes += report.bytes;
                total.millis += report.millis;
            }
            Err(failure) if args.has("force") && failure.exit() == 5 => {}
            Err(failure) => return Err(failure),
        }
    }
    app.out.result(&total, |_| String::new());
    Ok(())
}

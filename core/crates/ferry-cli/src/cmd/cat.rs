//! `ferry cat`: write a file's content to standard output.

use std::sync::Arc;

use ferry_ffi::SMALL_LIMIT;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action};

pub(crate) const COMMAND: Command = Command {
    name: "cat",
    summary: "write a file's content to standard output",
    about: "The file is read a megabyte at a time, so one of any size can be piped onward.\n\
            Inside a vault only the parts being read are decrypted. With --json nothing\n\
            changes: the content is the result. --skip-unreadable reads a file out of a vault\n\
            whose folder has an entry that cannot be decrypted.",
    actions: &[action!(
        "",
        "<location>:<path>...",
        "print one file or several, one after another",
        &[crate::app::SKIP_UNREADABLE],
        run
    )],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let first = args.next("<location>:<path>")?;
    let mut names = vec![first];
    names.extend(args.rest());
    app.skip_unreadable(&args);
    let core = app.core().await?;
    for name in names {
        let target = app.target(&name).await?;
        let mut offset = 0_u64;
        loop {
            let bytes = core
                .read_range(target.location.id, target.path.clone(), offset, SMALL_LIMIT)
                .await?;
            if bytes.is_empty() {
                break;
            }
            offset += bytes.len() as u64;
            app.out.bytes(&bytes);
            if (bytes.len() as u64) < SMALL_LIMIT {
                break;
            }
        }
    }
    Ok(())
}

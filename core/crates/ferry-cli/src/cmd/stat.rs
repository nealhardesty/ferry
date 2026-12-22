//! `ferry stat`: what one file or folder is.

use std::sync::Arc;

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action, out};

pub(crate) const COMMAND: Command = Command {
    name: "stat",
    summary: "show what one file or folder is",
    about: "",
    actions: &[action!(
        "",
        "<location>[:<path>]",
        "show one entry",
        &[],
        run
    )],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let target = app.target(&args.next("<location>[:<path>]")?).await?;
    args.done()?;
    let core = app.core().await?;
    let entry = core.stat(target.location.id, target.path.clone()).await?;
    app.out.result(&entry, |entry| {
        let mut text = format!(
            "path      {}\nkind      {}\n",
            target.shown(),
            format!("{:?}", entry.kind).to_lowercase()
        );
        if let Some(size) = entry.size {
            text.push_str(&format!("size      {size} ({})\n", out::size(size)));
        }
        if let Some(modified) = entry.modified_ms {
            text.push_str(&format!("modified  {} UTC\n", out::time(modified)));
        }
        if let Some(version) = &entry.version {
            text.push_str(&format!("version   {version}\n"));
        }
        if let Some(id) = &entry.store_id {
            text.push_str(&format!("id        {id}\n"));
        }
        if entry.hidden {
            text.push_str("hidden    yes\n");
        }
        if entry.read_only {
            text.push_str("read-only yes\n");
        }
        text
    });
    Ok(())
}

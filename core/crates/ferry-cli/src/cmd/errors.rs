//! `ferry errors`: the table of error codes and the words for each
//! (ARCHITECTURE §5.1.1).

use std::sync::Arc;

use ferry_ffi::{ErrorKind, error_codes, error_words};

use crate::app::App;
use crate::args::Args;
use crate::fail::Failure;
use crate::{Command, action, out};

pub(crate) const COMMAND: Command = Command {
    name: "errors",
    summary: "list the error codes, or say what one means",
    about: "A failed item of a sync run or a transfer carries a code, such as\n\
            'store.unreachable.timeout'. The codes are stable: scripts and translations may\n\
            rely on them. With no argument every code is listed with plain words for it;\n\
            with a code, its words are printed. A code Ferry does not know is status 5.",
    actions: &[action!(
        "",
        "[<code>]",
        "list codes, or explain one",
        &[],
        run
    )],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let only = args.maybe();
    args.done()?;
    if let Some(code) = only {
        let Some(words) = error_words(code.clone()) else {
            return Err(Failure::new(
                ErrorKind::NotFound,
                "cli.errors.unknown",
                format!("no error has the code {code}: 'ferry errors' lists them"),
            ));
        };
        app.out
            .result(&serde_json::json!({ "code": code, "words": words }), |_| {
                words.clone()
            });
        return Ok(());
    }
    let all = error_codes();
    app.out.result(&all, |all| {
        let rows: Vec<Vec<String>> = all
            .iter()
            .map(|code| vec![code.code.clone(), code.family.clone(), code.words.clone()])
            .collect();
        out::table(&["CODE", "MET IN", "MEANS"], &rows)
    });
    Ok(())
}

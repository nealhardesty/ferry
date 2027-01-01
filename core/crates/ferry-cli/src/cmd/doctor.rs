//! `ferry doctor`: is this installation sound?

use std::sync::Arc;

use ferry_ffi::{
    BackendInfo, BuildInfo, DatabaseReport, SelfTestOptions, SelfTestReport, StartReport,
};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const FLAGS: &[Flag] = &[Flag::switch(
    "full",
    "read every page of the database, not only its structure",
)];

pub(crate) const COMMAND: Command = Command {
    name: "doctor",
    summary: "check that this installation is sound",
    about: "Starts the core, checks the database, runs the core's self-test (its threads,\n\
            its folders, the secret store) and says what this build can connect to. Exits\n\
            with 0 only when everything passed. Attach its --json output to a bug report:\n\
            it holds no secret, no file name and no server address.",
    actions: &[action!("", "", "run the checks", FLAGS, run)],
};

/// What `ferry doctor --json` prints.
#[derive(Serialize)]
struct Report {
    build: BuildInfo,
    data_dir: String,
    secret_store: &'static str,
    start: StartReport,
    database: DatabaseReport,
    self_test: SelfTestReport,
    backends: Vec<BackendInfo>,
    accounts: usize,
    connections: usize,
    locations: usize,
    vaults: usize,
    sound: bool,
}

async fn run(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let database = core.database_report(args.has("full")).await?;
    let self_test = app
        .ended(core.self_test(SelfTestOptions::default())?)
        .await?;
    let sound = database.sound && self_test.passed;
    let report = Report {
        build: BuildInfo::current(),
        data_dir: app.data_dir.to_string_lossy().into_owned(),
        secret_store: app.secrets.name(),
        start: app.start_report().await?,
        backends: core.backends(),
        accounts: core.accounts().await?.len(),
        connections: core.connections().await?.len(),
        locations: core.locations().await?.len(),
        vaults: core.vaults().await?.len(),
        database,
        self_test,
        sound,
    };
    app.out.result(&report, |report| {
        let mut text = format!("ferry      {}\n", report.build);
        text.push_str(&format!("data       {}\n", report.data_dir));
        text.push_str(&format!("secrets    {}\n", report.secret_store));
        let database = &report.database;
        text.push_str(&format!(
            "database   schema {}, SQLite {}, {}, {}\n",
            database.schema_version,
            database.sqlite_version,
            out::size(database.file_bytes + database.wal_bytes),
            if database.sound { "sound" } else { "DAMAGED" }
        ));
        for problem in &database.problems {
            text.push_str(&format!("           {problem}\n"));
        }
        if report.start.database_created {
            text.push_str("           created just now\n");
        }
        if report.start.interrupted_runs + report.start.interrupted_transfers > 0 {
            text.push_str(&format!(
                "           closed {} interrupted runs and {} transfers at start\n",
                report.start.interrupted_runs, report.start.interrupted_transfers
            ));
        }
        for step in &report.self_test.steps {
            let name = format!("{:?}", step.check).to_lowercase();
            match &step.failure {
                None => text.push_str(&format!(
                    "ok         {name}{}\n",
                    step.note
                        .as_deref()
                        .map(|note| format!(": {note}"))
                        .unwrap_or_default()
                )),
                Some(error) => text.push_str(&format!("FAIL       {name}: {error}\n")),
            }
        }
        let built: Vec<String> = report
            .backends
            .iter()
            .map(|backend| {
                let name = format!("{:?}", backend.kind).to_lowercase();
                if backend.built {
                    name
                } else {
                    format!("{name} (not available yet)")
                }
            })
            .collect();
        text.push_str(&format!("connects   {}\n", built.join(", ")));
        text.push_str(&format!(
            "holds      {} accounts, {} connections, {} locations, {} vaults\n",
            report.accounts, report.connections, report.locations, report.vaults
        ));
        text.push_str(if report.sound {
            "all sound"
        } else {
            "NOT SOUND"
        });
        text
    });
    if sound {
        Ok(())
    } else {
        Err(Failure::Quiet(if report.database.sound { 1 } else { 9 }))
    }
}

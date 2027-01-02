//! `ferry daemon`: the daemon itself, and starting, stopping and asking
//! after it (SPEC §28.3).
//!
//! These commands are never given to a daemon: they are about it.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ferry_config::{Standing, Watch};
use ferry_daemon::by_itself::{ByItself, Parts};
use ferry_daemon::server::Server;
use ferry_ffi::{BuildInfo, ErrorKind};
use ferry_wire::{ConnectError, Connection, DaemonInfo, PROTOCOL, socket};
use serde::Serialize;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::Notify;

use crate::app::{App, ENV_COMPUTER, ENV_CONFIG, utc_offset_minutes};
use crate::args::{Args, Flag};
use crate::fail::{EXIT_NO_DAEMON, Failure};
use crate::within::{Daemon, Within};
use crate::{Command, action, out, through};

/// What the lock says a daemon is doing.
pub(crate) const NAME: &str = "daemon";

/// Says to a daemon that `ferry daemon start` started it: it leaves the
/// terminal it came from.
const ENV_STARTED_BY: &str = "FERRY_DAEMON_STARTED_BY";

/// How long the runs under way have to wind down when the daemon stops.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long a daemon may take until it answers.
const READY: Duration = Duration::from_secs(30);

/// How often what had to wait in the setup file is tried again, when
/// nothing else happens.
const AGAIN: Duration = Duration::from_secs(15 * 60);

/// How soon, when it waits for a run to end.
const SOON: Duration = Duration::from_secs(2);

const LOG: &[Flag] = &[
    Flag::switch("follow", "go on showing what is added, until interrupted").short('f'),
    Flag::value("lines", "N", "how many of the last lines to show (200)"),
];

pub(crate) const COMMAND: Command = Command {
    name: NAME,
    summary: "the process that has Ferry's data open and carries out every command",
    about: "While a daemon runs, every ferry command on this computer is carried out by it,\n\
            with the same output and the same exit status. Without one, each command does\n\
            its work itself, one at a time.",
    actions: &[
        action!("run", "", "run it here, until interrupted", &[], run),
        action!("start", "", "start it in the background", &[], start),
        action!(
            "stop",
            "",
            "stop it: runs under way end, and go on with their next run",
            &[],
            stop
        ),
        action!(
            "restart",
            "",
            "stop it and start this version",
            &[],
            restart
        ),
        action!(
            "status",
            "",
            "whether it runs, since when and which version",
            &[],
            status
        ),
        action!("log", "", "show the log", LOG, log),
        action!(
            "install",
            "",
            "start it at every login (not available yet)",
            &[],
            install
        ),
        action!(
            "uninstall",
            "",
            "undo install (not available yet)",
            &[],
            install
        ),
    ],
};

/// A daemon that answers: who it is, and the connection to it.
struct Found {
    info: DaemonInfo,
    connection: Connection,
}

/// Finds the daemon of the data folder, of whatever version. One that is
/// just stopping is waited for.
async fn find(app: &App) -> Result<Option<Found>, Failure> {
    let asked = Instant::now();
    loop {
        let Some(holder) = app.last_holder() else {
            return Ok(None);
        };
        let Some(socket) = &holder.socket else {
            return Ok(None);
        };
        match through::connect(socket).await {
            Ok((info, connection)) => return Ok(Some(Found { info, connection })),
            Err(ConnectError::OtherVersion(other)) => {
                let (info, connection) = *other;
                return Ok(Some(Found { info, connection }));
            }
            // What is left of one that was killed.
            Err(_) if !app.is_locked() => return Ok(None),
            Err(error) if asked.elapsed() >= app.wait => {
                return Err(Failure::Busy(
                    "cli.daemon.silent",
                    format!(
                        "the daemon (process {}) has the data folder open and does not answer: \
                         {error}",
                        holder.pid
                    ),
                ));
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(25)).await,
        }
    }
}

/// What `status`, `start` and `restart` print.
#[derive(Serialize)]
pub(crate) struct Shown {
    running: bool,
    /// It is the same version as this command.
    same_version: bool,
    #[serde(flatten)]
    daemon: Option<DaemonInfo>,
    setup: SetupShown,
}

/// The setup file, as `status` shows it.
#[derive(Serialize)]
struct SetupShown {
    file: String,
    /// What is wrong with it, if something is.
    problem: Option<String>,
    /// What in it could not be set up yet.
    waits: Vec<String>,
}

impl SetupShown {
    fn of(app: &App) -> Self {
        Self {
            file: app.setup.place().file.to_string_lossy().into_owned(),
            problem: match app.setup.look() {
                Standing::Wrong(problem) => Some(problem.to_string()),
                _ => None,
            },
            waits: app.setup.held().iter().map(ToString::to_string).collect(),
        }
    }
}

impl Shown {
    fn of(app: &App, info: DaemonInfo) -> Self {
        Self {
            setup: SetupShown::of(app),
            running: true,
            same_version: info.version == BuildInfo::current().summary()
                && info.protocol == PROTOCOL,
            daemon: Some(info),
        }
    }
}

fn describe(shown: &Shown) -> String {
    let Some(info) = &shown.daemon else {
        return "No daemon is running: 'ferry daemon start' starts one.".to_owned();
    };
    let mut text = format!(
        "running   since {} UTC (process {})\nversion   {}\nstarted   by 'ferry daemon {}'\n\
         secrets   {}\ndata      {}\nsetup     {}\n",
        out::time(info.started_ms),
        info.pid,
        info.version,
        info.started_by,
        info.secrets,
        info.data_dir,
        shown.setup.file,
    );
    for line in shown.setup.problem.iter().chain(&shown.setup.waits) {
        text.push_str(&format!("          {line}\n"));
    }
    if !shown.same_version {
        text.push_str(&format!(
            "This command is ferry {}: 'ferry daemon restart' starts that version.\n",
            BuildInfo::current()
        ));
    }
    text
}

fn refuse_root() -> Result<(), Failure> {
    if socket::this_user() == 0 {
        return Err(Failure::new(
            ErrorKind::Permission,
            "cli.daemon.root",
            "the daemon does not run as root: the files it writes would belong to the wrong \
             user. Start it as yourself, without sudo",
        ));
    }
    Ok(())
}

async fn run(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    refuse_root()?;
    if let Some(found) = find(&app).await? {
        return Err(Failure::Busy(
            "cli.daemon.running",
            format!("a daemon is running already (process {})", found.info.pid),
        ));
    }
    let started_by = match app.caller.variable(ENV_STARTED_BY) {
        Some(_) => {
            // Out of the terminal's session, so that closing it is nothing
            // to the daemon. It cannot fail for a process just started.
            let _ = rustix::process::setsid();
            "start"
        }
        None => "run",
    };
    // Before anybody can find the daemon, and so before anybody can end it.
    let listen = |kind| {
        signal(kind).map_err(|error| Failure::new(ErrorKind::Internal, "cli.daemon.signals", error))
    };
    let (mut terminated, mut hung_up) = (
        listen(SignalKind::terminate())?,
        listen(SignalKind::hangup())?,
    );
    let core = app.core().await?;
    let dir = app.whole_data_dir()?;
    let runtime_dir = app.caller.variable("XDG_RUNTIME_DIR").map(PathBuf::from);
    let no_socket = |error: std::io::Error| {
        Failure::new(
            ErrorKind::Internal,
            "cli.daemon.socket",
            format!("the daemon's socket could not be made: {error}"),
        )
    };
    let socket = socket::place(&dir, runtime_dir.as_deref()).map_err(no_socket)?;
    let info = DaemonInfo {
        version: BuildInfo::current().summary(),
        protocol: PROTOCOL,
        pid: std::process::id(),
        started_ms: ferry_daemon::now_ms(),
        started_by: started_by.to_owned(),
        data_dir: dir.to_string_lossy().into_owned(),
        secrets: app.secrets.name().to_owned(),
    };
    let within = Arc::new(Within::new(
        Arc::clone(&core),
        app.secrets,
        Arc::clone(&app.setup),
        info.started_ms,
    ));
    if let Some(folder) = app.setup.place().file.parent() {
        // So that there is something to watch. Not being able to is no
        // reason not to run: the file is looked at once a minute anyway.
        let _ = std::fs::create_dir_all(folder);
    }
    let server = Server::new(
        &socket,
        info,
        Arc::clone(&core),
        Arc::new(Daemon(Arc::clone(&within))),
        &within.known,
    )
    .map_err(no_socket)?;
    app.say_where(&socket);
    app.out.note(&format!(
        "the daemon is running (process {}); Ctrl-C stops it",
        std::process::id()
    ));

    let stop = server.stop_token();
    let asked_to_stop = async {
        tokio::select! {
            _ = app.caller.stopped() => {}
            _ = terminated.recv() => {}
            _ = hung_up.recv() => {}
        }
        stop.cancel();
        std::future::pending::<()>().await;
    };
    let setup_read = Notify::new();
    let by_itself = async {
        // What the setup file no longer has does not run once more.
        setup_read.notified().await;
        let vaults = Arc::clone(&within);
        let parts = Parts {
            known: Arc::clone(&within.known),
            stated: Arc::clone(&within.device),
            at_rest: Box::new(move || vaults.vaults.at_rest()),
            ..Parts::of_this_computer(utc_offset_minutes)
        };
        match ByItself::start(&core, parts) {
            Ok(by_itself) => by_itself.run().await,
            Err(error) => {
                let why = format!("no sync runs by itself: {}", Failure::from(error).code());
                core.log_note(NAME.to_owned(), why);
                std::future::pending::<()>().await;
            }
        }
    };
    let all_ended = tokio::select! {
        ended = server.serve(PATIENCE) => ended,
        () = asked_to_stop => true,
        () = by_itself => true,
        () = follow(&within, &setup_read) => true,
    };
    if !all_ended {
        core.log_note(
            NAME.to_owned(),
            "stopped with a command still running".to_owned(),
        );
        // Stopping the core would wait for it. The next start tidies up
        // after it, as after a daemon that was killed (P4).
        app.abandon();
    }
    Ok(())
}

/// Follows the setup file (SPEC §28.4) for as long as the daemon runs, and
/// says when it has been read for the first time.
async fn follow(within: &Arc<Within>, read: &Notify) {
    let (core, setup) = (&within.core, &within.setup);
    let note = |text: String| core.log_note("setup".to_owned(), text);
    if setup.look() == Standing::Nothing {
        // What was set up before there was a file is written into one.
        let written = async { setup.begin(core).await?.record(core).await }.await;
        if let Err(error) = written {
            note(format!("not written: {}", Failure::from(error).code()));
        }
    }
    let mut watch = Watch::new(&setup.place().file);
    let mut before = None;
    let mut tried = Instant::now();
    let mut again = true;
    loop {
        let now = match within.follow_setup(again).await {
            Ok(None) => String::new(),
            // Counts and places: no name belongs in the log.
            Ok(Some(report)) => format!(
                "used: {} done, {} waiting",
                report.done.len(),
                report.held.len()
            ),
            Err(ferry_config::Error::Problem(ferry_config::Problem::Mistakes(mistakes))) => {
                let first = mistakes.first();
                let (line, column) = first.map_or((0, 0), |first| (first.line, first.column));
                format!("not used: config.mistake, line {line}, column {column}")
            }
            Err(error) => format!("not used: {}", Failure::from(error).code()),
        };
        read.notify_one();
        if !now.is_empty() && before.as_ref() != Some(&now) {
            note(now.clone());
            before = Some(now);
        }
        if setup.held().iter().any(|held| held.soon) {
            tokio::time::sleep(SOON).await;
            again = true;
        } else {
            watch.changed().await;
            again = tried.elapsed() >= AGAIN;
        }
        if again {
            tried = Instant::now();
        }
    }
}

async fn start(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    if let Some(found) = find(&app).await? {
        app.out.result(&Shown::of(&app, found.info), |shown| {
            format!("It is running already.\n{}", describe(shown))
        });
        return Ok(());
    }
    begin(&app, None).await
}

/// Starts a daemon and waits until it answers. `secrets` is where the one
/// before it kept them.
async fn begin(app: &App, secrets: Option<&str>) -> Result<(), Failure> {
    let shown = launch(app, secrets).await?;
    app.out.result(&shown, describe);
    Ok(())
}

async fn launch(app: &App, secrets: Option<&str>) -> Result<Shown, Failure> {
    refuse_root()?;
    let cannot = |error: &dyn std::fmt::Display| {
        Failure::new(
            ErrorKind::Internal,
            "cli.daemon.start",
            format!("the daemon could not be started: {error}"),
        )
    };
    let program = std::env::current_exe().map_err(|error| cannot(&error))?;
    let data_dir = std::path::absolute(app.at(&app.data_dir)?).map_err(|error| cannot(&error))?;
    let mut command = std::process::Command::new(program);
    // A password in the environment of whoever starts it is not the
    // daemon's to keep.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("FERRY_") {
            command.env_remove(name);
        }
    }
    command
        .args(["daemon", "run", "--data-dir"])
        .arg(data_dir)
        .args(["--wait", &app.wait.as_secs().to_string()])
        .env(ENV_STARTED_BY, "start")
        .env(ENV_CONFIG, &app.setup.place().file)
        .env(ENV_COMPUTER, &app.setup.place().computer)
        // No folder is kept in use by it.
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let chosen = if app.secrets_chosen {
        Some(app.secrets.name())
    } else {
        secrets.filter(|name| *name != "none")
    };
    if let Some(name) = chosen {
        command.args(["--secrets", name]);
    }
    if app.out.is_json() {
        command.arg("--json");
    }
    let mut child = command.spawn().map_err(|error| cannot(&error))?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|error| cannot(&error))? {
            // It said why, in the form that was asked for.
            let mut why = Vec::new();
            if let Some(mut said) = child.stderr.take() {
                let _ = said.read_to_end(&mut why);
            }
            // Somebody else may have started one at the same moment.
            if let Ok(Some(found)) = find(app).await {
                return Ok(Shown::of(app, found.info));
            }
            app.caller.err(&why);
            let status = status
                .code()
                .and_then(|status| u8::try_from(status).ok())
                .filter(|status| *status != 0)
                .unwrap_or(1);
            return Err(Failure::Quiet(status));
        }
        if let Ok(Some(found)) = find(app).await
            && found.info.pid == child.id()
        {
            return Ok(Shown::of(app, found.info));
        }
        if started.elapsed() > READY + app.wait {
            return Err(cannot(&format!("process {} does not answer", child.id())));
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// What `stop` prints.
#[derive(Serialize)]
struct Stopped {
    /// One was running.
    was_running: bool,
}

/// Stops a daemon and waits until its process has ended.
async fn end(found: Found) -> Result<(), Failure> {
    found.connection.shut_down().await.map_err(|error| {
        Failure::new(
            ErrorKind::Internal,
            "cli.daemon.stop",
            format!("the daemon could not be told to stop: {error}"),
        )
    })
}

async fn stop(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let found = find(&app).await?;
    let was_running = found.is_some();
    if let Some(found) = found {
        end(found).await?;
    }
    app.out.result(&Stopped { was_running }, |stopped| {
        if stopped.was_running {
            "The daemon has stopped.".to_owned()
        } else {
            "No daemon was running.".to_owned()
        }
    });
    Ok(())
}

async fn restart(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let shown = replace(&app).await?;
    app.out.result(&shown, describe);
    Ok(())
}

/// Stops the daemon that runs, of whatever version, and starts this one,
/// keeping secrets where that one did.
pub(crate) async fn replace(app: &App) -> Result<Shown, Failure> {
    let mut secrets = None;
    if let Some(found) = find(app).await? {
        secrets = Some(found.info.secrets.clone());
        end(found).await?;
    }
    launch(app, secrets.as_deref()).await
}

/// A command met a daemon of another version: says so, and when somebody
/// can answer offers to restart it (SPEC §28.3). Returns once the daemon is
/// this version.
pub(crate) async fn meet_another_version(app: &App, info: &DaemonInfo) -> Result<(), Failure> {
    let what = format!(
        "the daemon is ferry {}, and this is ferry {}",
        info.version,
        BuildInfo::current()
    );
    if !app.out.is_json()
        && crate::prompt::yes(&format!(
            "ferry: {what}. Restart it now? What it is doing goes on afterwards. [y/N] "
        ))
    {
        replace(app).await.map(|_| ())
    } else {
        Err(Failure::Busy(
            "cli.daemon.other-version",
            format!("{what}. Nothing was done"),
        ))
    }
}

async fn status(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let shown = match find(&app).await? {
        Some(found) => Shown::of(&app, found.info),
        None => Shown {
            setup: SetupShown::of(&app),
            running: false,
            same_version: false,
            daemon: None,
        },
    };
    app.out.result(&shown, describe);
    if shown.running {
        Ok(())
    } else {
        Err(Failure::Quiet(EXIT_NO_DAEMON))
    }
}

/// The log's files, oldest first: `ferry.9.log` … `ferry.1.log`,
/// `ferry.log` (SPEC §14.6).
fn log_files(folder: &Path) -> Vec<PathBuf> {
    (1..=20)
        .rev()
        .map(|number| folder.join(format!("ferry.{number}.log")))
        .chain([folder.join("ferry.log")])
        .filter(|file| file.is_file())
        .collect()
}

/// Shows the log. It is read from its files, so it can be read whether a
/// daemon runs or not.
async fn log(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let most = args.number::<usize>("lines")?.unwrap_or(200);
    let folder = app.at(&app.data_dir)?.join("logs");
    let newest = folder.join("ferry.log");
    let read = |file: &Path| {
        std::fs::read(file).map_err(|error| Failure::io("cli.daemon.log", file, &error))
    };
    let mut last: VecDeque<String> = VecDeque::new();
    let mut shown_to = 0;
    for file in log_files(&folder) {
        let mut bytes = read(&file)?;
        if file == newest {
            // A line that is half written is shown when it is whole.
            shown_to = bytes
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |at| at + 1);
            if args.has("follow") {
                bytes.truncate(shown_to);
            }
        }
        for line in String::from_utf8_lossy(&bytes).lines() {
            last.push_back(line.to_owned());
            if last.len() > most {
                last.pop_front();
            }
        }
    }
    for line in &last {
        app.out.text(&format!("{line}\n"));
    }
    if !args.has("follow") {
        return Ok(());
    }
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let Ok(mut file) = std::fs::File::open(&newest) else {
            continue;
        };
        let length = file.metadata().map_or(0, |found| found.len());
        let from = u64::try_from(shown_to).unwrap_or(0);
        if length < from {
            // A new file was begun.
            shown_to = 0;
            continue;
        }
        let mut more = Vec::new();
        if length == from
            || file.seek(SeekFrom::Start(from)).is_err()
            || file.read_to_end(&mut more).is_err()
        {
            continue;
        }
        if let Some(end) = more.iter().rposition(|byte| *byte == b'\n') {
            shown_to += end + 1;
            app.out.bytes(&more[..=end]);
        }
    }
}

async fn install(_: Arc<App>, _: Args) -> Result<(), Failure> {
    Err(Failure::new(
        ErrorKind::Unsupported,
        "cli.daemon.not-built",
        "starting the daemon at every login is not available yet: it is step 5 of ROADMAP §4.4. \
         'ferry daemon start' starts it now, and 'ferry daemon run' runs it for a supervisor of \
         your own",
    ))
}

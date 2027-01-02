//! What `ferry daemon install` needs of this process and this computer
//! (SPEC §28.3): which program to start, and what to tell the person.
//! The service itself is `ferry_daemon::service`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use ferry_config::Place;
use ferry_daemon::service::{Kind, Places, Service, Start};
use ferry_ffi::ErrorKind;
use ferry_wire::socket;

use crate::app::{App, ENV_COMPUTER, ENV_CONFIG, ENV_DATA_DIR};
use crate::fail::Failure;

/// How long a folder may take to be looked at. macOS asks the person about
/// some, and its question can stand there for hours.
const LOOK: Duration = Duration::from_secs(20);

/// The way this computer has of starting a program at login.
pub(crate) fn service(app: &App) -> Option<Service> {
    let folder = |name: &str| app.caller.variable(name).map(PathBuf::from);
    Service::of_this_computer(Places {
        home: folder("HOME").filter(|home| home.is_absolute())?,
        config: folder("XDG_CONFIG_HOME"),
        runtime: folder("XDG_RUNTIME_DIR"),
        user: socket::this_user(),
    })
}

/// The service, when it is installed and for this data folder.
pub(crate) fn installed(app: &App) -> Option<Service> {
    let data_dir = app.whole_data_dir().ok()?;
    service(app).filter(|service| {
        service
            .installed()
            .is_some_and(|installed| installed.data_dir == data_dir)
    })
}

/// Linux inside Windows.
pub(crate) fn in_wsl() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .is_ok_and(|system| system.to_lowercase().contains("microsoft"))
}

/// What to do where nothing starts programs that Ferry knows.
pub(crate) fn no_service(app: &App) -> Failure {
    let line = format!(
        "{} daemon run --data-dir {}",
        quoted(&program()),
        quoted(&app.data_dir)
    );
    let advice = if in_wsl() {
        "this WSL system runs without systemd, so nothing here starts programs by itself. Put \
         the two lines '[boot]' and 'systemd=true' into /etc/wsl.conf, run 'wsl --shutdown' in \
         Windows, and give this command again"
            .to_owned()
    } else {
        "nothing on this computer starts programs in a way that Ferry knows (systemd or \
         launchd)"
            .to_owned()
    };
    Failure::new(
        ErrorKind::Unsupported,
        "cli.daemon.no-service",
        format!("{advice}. Or have this line run at every start, as yourself: {line}"),
    )
}

/// A path for a command line that somebody copies.
fn quoted(path: &Path) -> String {
    let text = path.to_string_lossy();
    let plain = |c: char| c.is_alphanumeric() || "/._-+~".contains(c);
    if text.chars().all(plain) {
        text.into_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// This program by the path that outlives an update of it: as it was typed,
/// or as the shell found it, where that is this very file. The file itself
/// may be in a folder with its version in the name, which the next update
/// takes away (Homebrew).
pub(crate) fn program() -> PathBuf {
    let this = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ferry"));
    let Ok(real) = std::fs::canonicalize(&this) else {
        return this;
    };
    let typed = std::env::args_os()
        .next()
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut ways = Vec::new();
    if typed.components().count() > 1 {
        ways.extend(std::path::absolute(&typed));
    } else if let Some(folders) = std::env::var_os("PATH") {
        let folders = std::env::split_paths(&folders).filter(|folder| folder.is_absolute());
        ways.extend(folders.map(|folder| folder.join(&typed)));
    }
    ways.into_iter()
        .find(|way| std::fs::canonicalize(way).is_ok_and(|way| way == real))
        .unwrap_or(this)
}

/// What the service starts.
pub(crate) fn start(app: &App, data_dir: PathBuf) -> Start {
    let setup = app.setup.place();
    let mut environment = Vec::new();
    // Where the setup file is depends on variables that a service does not
    // have.
    environment.push((
        ENV_CONFIG.to_owned(),
        setup.file.to_string_lossy().into_owned(),
    ));
    if let Some(computer) = app.caller.variable(ENV_COMPUTER) {
        environment.push((ENV_COMPUTER.to_owned(), computer));
    }
    Start {
        program: program(),
        data_dir,
        environment,
    }
}

/// What is about to be done, in two lines at most.
pub(crate) fn explained(service: &Service) -> String {
    let file = service.file();
    let way = match service.kind() {
        Kind::LaunchAgent => "a launch agent of yours",
        Kind::Systemd => "a user service of systemd",
    };
    format!(
        "Ferry will start now and whenever you log in, by {way}:\n{}. \
         'ferry daemon uninstall' undoes it.",
        file.display()
    )
}

/// A folder of a sync that the daemon could not look into.
#[derive(Debug, serde::Serialize)]
pub(crate) struct Refused {
    pub folder: String,
    /// The system would not let it, or has asked the person and waits.
    pub why: &'static str,
}

/// Has the daemon look into each folder of this computer that a sync names,
/// and gives those it may not see. macOS decides by the program that looks,
/// so looking from here would prove nothing (⚠ V-51).
pub(crate) async fn refused_folders(app: &App) -> Vec<Refused> {
    let mut folders = Vec::new();
    let setup = app.setup.used().unwrap_or_default();
    for place in setup.syncs.values().flat_map(|sync| &sync.folders) {
        if let Place::Here(folder) = place
            && !folders.contains(folder)
        {
            folders.push(folder.clone());
        }
    }
    let mut refused = Vec::new();
    for folder in folders {
        let why = match look(app, &folder).await {
            Some(6) => "the system does not allow it",
            Some(_) => continue,
            None => "it does not answer; the system may be asking you on the screen",
        };
        refused.push(Refused { folder, why });
    }
    refused
}

/// Lists a folder by a command of its own, which the daemon carries out.
/// Its exit status, or `None` when it took too long.
async fn look(app: &App, folder: &str) -> Option<i32> {
    let mut command = tokio::process::Command::new(std::env::current_exe().ok()?);
    command
        .args(["ls", folder])
        .env(ENV_DATA_DIR, &app.data_dir)
        .env(ENV_CONFIG, &app.setup.place().file)
        .env_remove("FERRY_SECRETS")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let ended = tokio::time::timeout(LOOK, command.status()).await.ok()?;
    ended.ok()?.code()
}

/// Where the person allows it.
pub(crate) fn allow() -> String {
    if cfg!(target_os = "macos") {
        format!(
            "Allow it in System Settings, Privacy & Security, Full Disk Access: add {}. Then \
             'ferry daemon restart'.",
            program().display()
        )
    } else {
        "Its permissions are not for you: 'ls -ld' shows whose it is.".to_owned()
    }
}

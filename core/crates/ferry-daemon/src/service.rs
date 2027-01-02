//! Starting the daemon at every login, in the way the computer has for it
//! (SPEC §28.3): a launch agent on a Mac, a user service where there is
//! systemd. Each is one file of this user's and a few calls of the system's
//! own tool, which is found through `PATH`.
//!
//! Nothing here starts a daemon by itself or looks for one: that is for
//! whoever calls it.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

/// The launch agent's name.
pub const LABEL: &str = "com.roadwaffle.ferry.daemon";

/// The user service's name.
pub const UNIT: &str = "ferry.service";

/// The environment variable in which a daemon is told who starts it.
pub const ENV_STARTED_BY: &str = "FERRY_DAEMON_STARTED_BY";

/// Which way this computer has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A launch agent of macOS.
    LaunchAgent,
    /// A user service of systemd.
    Systemd,
}

impl Kind {
    /// The word a daemon gets in [`ENV_STARTED_BY`].
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::LaunchAgent => "launchd",
            Self::Systemd => "systemd",
        }
    }
}

/// What is started, and for which data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The program, by a path that outlives an update of it.
    pub program: PathBuf,
    /// The data folder.
    pub data_dir: PathBuf,
    /// What else it finds in its environment.
    pub environment: Vec<(String, String)>,
}

/// Why something could not be done: what was tried, and what was said.
#[derive(Debug)]
pub struct Error {
    /// In words.
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

fn error(message: impl Into<String>) -> Error {
    Error {
        message: message.into(),
    }
}

/// Where the user's things are, as their environment says.
#[derive(Debug, Clone)]
pub struct Places {
    /// Their home.
    pub home: PathBuf,
    /// `XDG_CONFIG_HOME`, when it is set.
    pub config: Option<PathBuf>,
    /// `XDG_RUNTIME_DIR`, when it is set.
    pub runtime: Option<PathBuf>,
    /// The number of the user.
    pub user: u32,
}

/// The daemon as something the system starts.
#[derive(Debug)]
pub struct Service {
    kind: Kind,
    places: Places,
}

/// What [`Service::installed`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The data folder it is for.
    pub data_dir: PathBuf,
    /// Lingering was switched on for it, and was off before.
    pub linger: bool,
}

impl Service {
    /// The way this computer has, if it has one.
    #[must_use]
    pub fn of_this_computer(places: Places) -> Option<Self> {
        let kind = if cfg!(target_os = "macos") {
            Kind::LaunchAgent
        } else if Path::new("/run/systemd/system").is_dir() {
            Kind::Systemd
        } else {
            return None;
        };
        Some(Self { kind, places })
    }

    /// One of this kind, whatever the computer.
    #[cfg(test)]
    fn of(kind: Kind, home: &Path) -> Self {
        Self {
            kind,
            places: Places {
                home: home.to_owned(),
                config: None,
                runtime: None,
                user: 501,
            },
        }
    }

    /// Which way it is.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The file that says what is started.
    #[must_use]
    pub fn file(&self) -> PathBuf {
        match self.kind {
            Kind::LaunchAgent => {
                let folder = self.places.home.join("Library/LaunchAgents");
                folder.join(format!("{LABEL}.plist"))
            }
            Kind::Systemd => {
                let config = self.places.config.clone();
                let config = config.filter(|folder| folder.is_absolute());
                let config = config.unwrap_or_else(|| self.places.home.join(".config"));
                config.join("systemd/user").join(UNIT)
            }
        }
    }

    /// What is installed. `None` when nothing is, or when what has the name
    /// is not what Ferry wrote.
    #[must_use]
    pub fn installed(&self) -> Option<Installed> {
        let text = std::fs::read_to_string(self.file()).ok()?;
        match self.kind {
            Kind::LaunchAgent => {
                let after = "<string>--data-dir</string>";
                let rest = &text[text.find(after)? + after.len()..];
                let rest = rest.trim_start().strip_prefix("<string>")?;
                let data_dir = PathBuf::from(from_xml(&rest[..rest.find("</string>")?]));
                Some(Installed {
                    data_dir,
                    linger: false,
                })
            }
            Kind::Systemd => {
                let (_, ours) = text.split_once("[X-Ferry]\n")?;
                let of = |name: &str| ours.lines().find_map(|line| line.strip_prefix(name));
                Some(Installed {
                    data_dir: PathBuf::from(of("Data=")?),
                    linger: of("Linger=") == Some("yes"),
                })
            }
        }
    }

    /// The text of the file.
    ///
    /// # Errors
    ///
    /// When a path cannot be written in it.
    pub fn text(&self, start: &Start, linger: bool) -> Result<String, Error> {
        let mut all = vec![("program", start.program.to_str())];
        all.push(("data folder", start.data_dir.to_str()));
        for (name, text) in all {
            if text.is_none_or(|text| text.chars().any(char::is_control)) {
                return Err(error(format!("the path of the {name} has odd characters")));
            }
        }
        for (name, value) in &start.environment {
            if value.chars().any(char::is_control) {
                return Err(error(format!("{name} has odd characters")));
            }
        }
        Ok(match self.kind {
            Kind::LaunchAgent => plist(start),
            Kind::Systemd => unit(start, linger),
        })
    }

    /// Writes the file and tells the system of it, so that the daemon is
    /// started at the next login. Whether anything was not as it is now.
    ///
    /// # Errors
    ///
    /// When the file cannot be written, something else has its name, or the
    /// system refuses.
    pub fn install(&self, start: &Start, linger: bool) -> Result<bool, Error> {
        let (file, text) = (self.file(), self.text(start, linger)?);
        let before = match std::fs::read_to_string(&file) {
            Ok(before) => Some(before),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => None,
            Err(why) => return Err(error(format!("{}: {why}", file.display()))),
        };
        if before.is_some() && self.installed().is_none() {
            return Err(error(format!(
                "{} is not Ferry's, and it was left as it is",
                file.display()
            )));
        }
        let changed = before.as_ref() != Some(&text);
        if changed {
            replace(&file, &text).map_err(|why| error(format!("{}: {why}", file.display())))?;
        }
        match self.kind {
            // Read when it is started.
            Kind::LaunchAgent => {}
            Kind::Systemd => {
                self.systemctl(&["daemon-reload"])?;
                self.systemctl(&["enable", UNIT])?;
            }
        }
        Ok(changed)
    }

    /// Starts the daemon through the system. One that it started and that
    /// still runs is left alone.
    ///
    /// # Errors
    ///
    /// When the system refuses. At the next login it will start all the same.
    pub fn start(&self) -> Result<(), Error> {
        match self.kind {
            Kind::Systemd => {
                // One that failed too often is given another chance.
                let _ = self.systemctl(&["reset-failed", UNIT]);
                self.systemctl(&["start", UNIT]).map(|_| ())
            }
            Kind::LaunchAgent => {
                // What is known under the name may be an older file.
                let _ = self.launchctl(&["bootout", &self.target()]);
                let _ = self.launchctl(&["enable", &self.target()]);
                let file = self.file();
                let file = file.to_string_lossy();
                let mut tried = 0;
                loop {
                    match self.launchctl(&["bootstrap", &self.domain(), &file]) {
                        Ok(_) => return Ok(()),
                        // The old one is still on its way out.
                        Err(_) if tried < 20 => tried += 1,
                        Err(why) => return Err(why),
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }

    /// Asks again while nothing answers. A daemon that has just been told to
    /// stop still counts as running for systemd until its process is gone,
    /// and until then a start is none.
    ///
    /// # Errors
    ///
    /// When the system refuses: it does after several starts that failed.
    pub fn start_again(&self) -> Result<(), Error> {
        match self.kind {
            Kind::Systemd => self.systemctl(&["start", UNIT]).map(|_| ()),
            // It was made anew, and launchd starts that by itself.
            Kind::LaunchAgent => Ok(()),
        }
    }

    /// Takes the file away again and tells the system. A daemon that the
    /// system started ends with it. Whether there was something.
    ///
    /// # Errors
    ///
    /// When the file cannot be removed.
    pub fn uninstall(&self) -> Result<bool, Error> {
        let Some(installed) = self.installed() else {
            return Ok(false);
        };
        match self.kind {
            Kind::LaunchAgent => {
                let _ = self.launchctl(&["bootout", &self.target()]);
            }
            Kind::Systemd => {
                let _ = self.systemctl(&["disable", "--now", UNIT]);
            }
        }
        let file = self.file();
        std::fs::remove_file(&file).map_err(|why| error(format!("{}: {why}", file.display())))?;
        if self.kind == Kind::Systemd {
            let _ = self.systemctl(&["daemon-reload"]);
            if installed.linger {
                let _ = self.loginctl(&["disable-linger"]);
            }
        }
        Ok(true)
    }

    /// Whether what this user started goes on when they log out. `None`
    /// when that is no question here.
    #[must_use]
    pub fn lingers(&self) -> Option<bool> {
        (self.kind == Kind::Systemd).then(starts_with_the_computer)
    }

    /// Lets what this user started go on when they log out, and start with
    /// the computer.
    ///
    /// # Errors
    ///
    /// When an administrator has to do it.
    pub fn linger(&self) -> Result<(), Error> {
        self.loginctl(&["enable-linger"])?;
        if self.lingers() == Some(true) {
            Ok(())
        } else {
            Err(error("loginctl did not switch it on"))
        }
    }

    fn domain(&self) -> String {
        format!("gui/{}", self.places.user)
    }

    fn target(&self) -> String {
        format!("{}/{LABEL}", self.domain())
    }

    fn launchctl(&self, args: &[&str]) -> Result<String, Error> {
        said("launchctl", args, Command::new("launchctl").args(args))
    }

    fn systemctl(&self, args: &[&str]) -> Result<String, Error> {
        let mut command = Command::new("systemctl");
        command.arg("--user").args(args);
        if self.places.runtime.is_none() {
            // Left out by `su` and by some `cron`, and it is always there.
            let folder = format!("/run/user/{}", self.places.user);
            if Path::new(&folder).is_dir() {
                command.env("XDG_RUNTIME_DIR", folder);
            }
        }
        said("systemctl --user", args, &mut command)
    }

    fn loginctl(&self, args: &[&str]) -> Result<String, Error> {
        let mut command = Command::new("loginctl");
        command.arg("--no-ask-password").args(args);
        said("loginctl", args, &mut command)
    }
}

/// Whether what this user starts is started with the computer, before they
/// log in (lingering).
#[must_use]
pub fn starts_with_the_computer() -> bool {
    let user = rustix::process::geteuid().as_raw().to_string();
    Command::new("loginctl")
        .args(["--no-ask-password", "show-user", &user, "--property=Linger"])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|said| String::from_utf8_lossy(&said.stdout).trim() == "Linger=yes")
}

/// Runs a tool and gives what it printed.
fn said(name: &str, args: &[&str], command: &mut Command) -> Result<String, Error> {
    let what = || format!("{name} {}", args.join(" "));
    let Output {
        status,
        stdout,
        stderr,
    } = command
        .stdin(Stdio::null())
        .output()
        .map_err(|why| error(format!("{}: {why}", what())))?;
    if status.success() {
        return Ok(String::from_utf8_lossy(&stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&stderr);
    let why = why.trim();
    Err(error(if why.is_empty() {
        format!("{} ended with {status}", what())
    } else {
        format!("{}: {why}", what())
    }))
}

/// Writes a file whole, or leaves the old one.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut partial = file.to_owned().into_os_string();
    partial.push(format!(".new-{}", std::process::id()));
    let written = std::fs::File::create(&partial)
        .and_then(|mut new| {
            new.write_all(text.as_bytes())?;
            new.sync_all()
        })
        .and_then(|()| std::fs::rename(&partial, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// The words after the program.
fn arguments(start: &Start) -> [String; 4] {
    [
        "daemon".to_owned(),
        "run".to_owned(),
        "--data-dir".to_owned(),
        start.data_dir.to_string_lossy().into_owned(),
    ]
}

fn to_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn from_xml(text: &str) -> String {
    text.replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

fn plist(start: &Start) -> String {
    let mut text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <!-- Made by 'ferry daemon install'. 'ferry daemon uninstall' takes it away. -->\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>Label</key>\n\t<string>{LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\t<array>\n"
    );
    let program = start.program.to_string_lossy().into_owned();
    for word in [program].iter().chain(&arguments(start)) {
        let _ = writeln!(text, "\t\t<string>{}</string>", to_xml(word));
    }
    text.push_str("\t</array>\n\t<key>EnvironmentVariables</key>\n\t<dict>\n");
    let by = [(
        ENV_STARTED_BY.to_owned(),
        Kind::LaunchAgent.word().to_owned(),
    )];
    for (name, value) in by.iter().chain(&start.environment) {
        let _ = writeln!(
            text,
            "\t\t<key>{}</key>\n\t\t<string>{}</string>",
            to_xml(name),
            to_xml(value)
        );
    }
    // Started at login, and again when it crashed; one that somebody stopped
    // stays stopped. macOS gives background work less of the processor.
    text.push_str(
        "\t</dict>\n\
         \t<key>RunAtLoad</key>\n\t<true/>\n\
         \t<key>KeepAlive</key>\n\t<dict>\n\t\t<key>SuccessfulExit</key>\n\t\t<false/>\n\t</dict>\n\
         \t<key>ThrottleInterval</key>\n\t<integer>30</integer>\n\
         \t<key>ExitTimeOut</key>\n\t<integer>40</integer>\n\
         \t<key>ProcessType</key>\n\t<string>Standard</string>\n\
         </dict>\n</plist>\n",
    );
    text
}

/// A word in a service file, in quotes. `dollar` where a `$` begins the
/// name of a variable.
fn quoted(word: &str, dollar: bool) -> String {
    let word = word
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    if dollar {
        format!("\"{}\"", word.replace('$', "$$"))
    } else {
        format!("\"{word}\"")
    }
}

fn unit(start: &Start, linger: bool) -> String {
    let mut command = quoted(&start.program.to_string_lossy(), false);
    for word in arguments(start) {
        command.push(' ');
        command.push_str(&quoted(&word, true));
    }
    let mut environment = format!(
        "Environment={}\n",
        quoted(&format!("{ENV_STARTED_BY}={}", Kind::Systemd.word()), false)
    );
    for (name, value) in &start.environment {
        let _ = writeln!(
            environment,
            "Environment={}",
            quoted(&format!("{name}={value}"), false)
        );
    }
    format!(
        "# Made by 'ferry daemon install'. 'ferry daemon uninstall' takes it away.\n\
         [Unit]\n\
         Description=Ferry: keeps folders in sync\n\
         \n\
         [Service]\n\
         ExecStart={command}\n\
         {environment}\
         Restart=on-failure\n\
         RestartSec=30\n\
         TimeoutStopSec=40\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n\
         \n\
         [X-Ferry]\n\
         Data={}\n\
         Linger={}\n",
        start.data_dir.to_string_lossy(),
        if linger { "yes" } else { "no" }
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const ODD: &str = "/home/o'ne/a & <b> \"c\" 100% $HOME \\x é";

    fn start(data_dir: &str) -> Start {
        Start {
            program: PathBuf::from("/opt/home brew/bin/ferry"),
            data_dir: PathBuf::from(data_dir),
            environment: vec![("FERRY_CONFIG".to_owned(), format!("{ODD}/ferry.toml"))],
        }
    }

    #[test]
    fn each_file_says_which_data_folder_it_is_for() {
        let home = tempfile::tempdir().unwrap();
        for kind in [Kind::LaunchAgent, Kind::Systemd] {
            let service = Service::of(kind, home.path());
            assert_eq!(service.installed(), None);
            let file = service.file();
            assert!(file.starts_with(home.path()), "{file:?}");
            for linger in [false, true] {
                let text = service.text(&start(ODD), linger).unwrap();
                replace(&file, &text).unwrap();
                let installed = service.installed().unwrap();
                assert_eq!(installed.data_dir, Path::new(ODD));
                assert_eq!(installed.linger, linger && kind == Kind::Systemd);
            }
            // Something of the user's own under the same name.
            replace(&file, "mine").unwrap();
            assert_eq!(service.installed(), None);
            assert!(service.install(&start(ODD), false).is_err());
            assert!(!service.uninstall().unwrap());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
            assert!(service.text(&start("/a\nb"), false).is_err());
        }
    }

    #[test]
    fn a_service_file_keeps_odd_names_whole() {
        let service = Service::of(Kind::Systemd, Path::new("/home/one"));
        let text = service.text(&start(ODD), false).unwrap();
        let line = text.lines().find(|line| line.starts_with("ExecStart="));
        assert_eq!(
            line.unwrap(),
            "ExecStart=\"/opt/home brew/bin/ferry\" \"daemon\" \"run\" \"--data-dir\" \
             \"/home/o'ne/a & <b> \\\"c\\\" 100%% $$HOME \\\\x é\""
        );
        assert!(
            text.contains(" 100%% $HOME \\\\x é/ferry.toml\"\n"),
            "{text}"
        );
    }

    /// macOS's own tool reads the launch agent as it was meant.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_launch_agent_is_what_macos_can_read() {
        let home = tempfile::tempdir().unwrap();
        let service = Service::of(Kind::LaunchAgent, home.path());
        let file = service.file();
        replace(&file, &service.text(&start(ODD), false).unwrap()).unwrap();
        let plutil = |args: &[&str]| {
            let out = Command::new("/usr/bin/plutil")
                .args(args)
                .arg(&file)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        plutil(&["-lint"]);
        let of = |key: &str| plutil(&["-extract", key, "raw", "-o", "-"]);
        assert_eq!(of("Label").trim(), LABEL);
        assert_eq!(of("ProgramArguments.0").trim(), "/opt/home brew/bin/ferry");
        assert_eq!(of("ProgramArguments.4").trim_end_matches('\n'), ODD);
        assert_eq!(of("RunAtLoad").trim(), "true");
        assert_eq!(of("KeepAlive.SuccessfulExit").trim(), "false");
        assert_eq!(
            of("EnvironmentVariables.FERRY_CONFIG").trim_end_matches('\n'),
            format!("{ODD}/ferry.toml")
        );
    }
}

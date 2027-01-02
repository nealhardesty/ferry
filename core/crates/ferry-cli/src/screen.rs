//! `ferry` alone, in a terminal: the screen (SPEC §28.9). It is in the crate
//! `ferry-tui`, which knows the daemon only by its messages; here is what it
//! needs of this program.

use std::future::Future;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ferry_ffi::{BuildInfo, ErrorKind};
use ferry_tui::link::Host;
use ferry_wire::CallRequest;
use zeroize::Zeroizing;

use crate::app::{App, utc_offset_minutes};
use crate::args::Args;
use crate::caller::{Caller, Stop, ThisTerminal, open_browser};
use crate::cmd::daemon;
use crate::fail::Failure;
use crate::prompt::Secret;
use crate::through;

/// How long the distance from UTC is taken to be the same.
const OFFSET_HOLDS: Duration = Duration::from_secs(10 * 60);

/// Whether there is a terminal to show it on.
pub(crate) fn can_be_shown() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// Shows it until somebody leaves it.
pub(crate) async fn show(args: &Args, terminal: &Arc<ThisTerminal>) -> Result<(), Failure> {
    let behind = Arc::new(Behind {
        terminal: Arc::clone(terminal),
        said: Mutex::default(),
    });
    let caller: Arc<dyn Caller> = Arc::clone(&behind) as _;
    let host = Arc::new(Here {
        app: App::new("daemon start", args, &caller, None, Instant::now())?,
        args: args.clone(),
        caller,
        behind,
        offset: Mutex::default(),
    });
    ferry_tui::open(host).await.map_err(|error| {
        Failure::new(
            ErrorKind::Internal,
            "cli.screen",
            format!("the screen cannot be shown here: {error}. 'ferry help' lists the commands"),
        )
    })
}

/// The terminal behind the screen: what would be written over it is kept
/// to be said on it.
struct Behind {
    terminal: Arc<ThisTerminal>,
    said: Mutex<Vec<u8>>,
}

impl Behind {
    fn take(&self) -> String {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&std::mem::take(&mut *said)).into_owned()
    }
}

impl Caller for Behind {
    fn out(&self, _: &[u8]) {}

    fn err(&self, bytes: &[u8]) {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        said.extend_from_slice(bytes);
    }

    fn progress(&self, _: &[u8]) {}

    fn shows_progress(&self) -> bool {
        false
    }

    fn read(&self, _: usize) -> std::io::Result<Zeroizing<Vec<u8>>> {
        Ok(Zeroizing::default())
    }

    fn ask(&self, _: &str) -> Result<Secret, Failure> {
        Err(Failure::usage("nobody can be asked behind the screen"))
    }

    fn open(&self, address: &str) -> bool {
        self.terminal.open(address)
    }

    fn variable(&self, name: &str) -> Option<String> {
        self.terminal.variable(name)
    }

    fn folder(&self) -> Option<PathBuf> {
        self.terminal.folder()
    }

    fn stopped(&self) -> Pin<Box<dyn Future<Output = Stop> + Send + '_>> {
        self.terminal.stopped()
    }

    fn go_on(&self) {}
}

/// This program, as the screen knows it.
struct Here {
    app: App,
    args: Args,
    caller: Arc<dyn Caller>,
    behind: Arc<Behind>,
    /// The distance from UTC, and when it was asked for.
    offset: Mutex<Option<(Instant, i32)>>,
}

impl Host for Here {
    fn version(&self) -> String {
        BuildInfo::current().summary()
    }

    fn socket(&self) -> Option<PathBuf> {
        self.app.last_holder().and_then(|holder| holder.socket)
    }

    fn request(&self, args: &[String]) -> CallRequest {
        through::request(args)
    }

    fn program(&self, args: &[String]) -> Vec<String> {
        let here = std::env::current_exe().map_or("ferry".into(), |path| path.into_os_string());
        let mut words = vec![here.to_string_lossy().into_owned()];
        words.extend_from_slice(args);
        // As the screen itself was told.
        for flag in ["data-dir", "secrets"] {
            if let Some(value) = self.args.value(flag) {
                words.push(format!("--{flag}={value}"));
            }
        }
        words
    }

    fn start_daemon(&self) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            let now = Instant::now();
            let started = match App::new("daemon start", &self.args, &self.caller, None, now) {
                Ok(app) => daemon::replace(&app).await.map(|_| ()),
                Err(failure) => Err(failure),
            };
            let said = self.behind.take();
            started.map_err(|failure| match said.trim() {
                "" => failure.plainly(),
                said => said.trim_start_matches("ferry: ").to_owned(),
            })
        })
    }

    fn open(&self, address: &str) -> bool {
        open_browser(address)
    }

    fn offset_minutes(&self) -> i32 {
        // Another program is asked for it, so not for every picture.
        let mut kept = self.offset.lock().unwrap_or_else(PoisonError::into_inner);
        match *kept {
            Some((asked, minutes)) if asked.elapsed() < OFFSET_HOLDS => minutes,
            _ => {
                let minutes = utc_offset_minutes().unwrap_or(0);
                *kept = Some((Instant::now(), minutes));
                minutes
            }
        }
    }
}

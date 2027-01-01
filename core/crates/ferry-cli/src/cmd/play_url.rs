//! `ferry play-url`: an address a media player can seek within (SPEC §9.5).

use std::sync::Arc;
use std::time::{Duration, Instant};

use ferry_ffi::{Core, PlayableFile};

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action};

const FLAGS: &[Flag] = &[Flag::value(
    "for",
    "SECONDS",
    "stop serving after this long; without it, serve until interrupted",
)];

pub(crate) const COMMAND: Command = Command {
    name: "play-url",
    summary: "serve one file on 127.0.0.1 for a media player to seek within",
    about: "Prints an address on 127.0.0.1 and serves the file from it, a range at a time,\n\
            for as long as the command runs: 'mpv \"$(ferry play-url NAS:films/a.mkv)\"'\n\
            will not work, because the address dies with the command; run it in one\n\
            terminal and the player in another. Nothing is downloaded first. Out of a\n\
            vault only the parts the player asks for are decrypted.\n\n\
            The address is the key to the file: any program on this machine that has it\n\
            can read the file while the command runs. It answers to nothing off this\n\
            machine.",
    actions: &[action!(
        "",
        "<location>:<path>",
        "print an address and serve the file until interrupted",
        FLAGS,
        run
    )],
};

async fn run(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let target = app.target(&args.next("<location>:<path>")?).await?;
    args.done()?;
    let limit = args.number::<u64>("for")?.map(Duration::from_secs);
    let core = app.core().await?;
    let playing = core
        .play_address(target.location.id, target.path.clone())
        .await?;
    app.out.result(&playing, |playing| playing.url.clone());
    app.out.note("serving until interrupted (Ctrl-C)");
    // The command is the player's screen: keep the address alive, the way
    // an app does while a paused player is showing, and take it back at
    // the end, however that comes.
    let served = Served { core, playing };
    let every = Duration::from_secs((served.playing.idle_seconds / 3).max(1));
    let started = Instant::now();
    let mut renewed = Instant::now();
    loop {
        if limit.is_some_and(|limit| started.elapsed() >= limit) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        if renewed.elapsed() >= every {
            served.core.play_renew(served.playing.registration)?;
            renewed = Instant::now();
        }
    }
}

/// An address that is served until this is dropped.
struct Served {
    core: Arc<Core>,
    playing: PlayableFile,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.core.play_release(self.playing.registration);
    }
}

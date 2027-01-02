//! Terminals that last, against real tmux of every age (SPEC §8.12).
//!
//! Needs the test stores (`make stores-up`, then
//! `eval "$(scripts/stores/env.sh)"`) and skips loudly without them;
//! `make test-tmux` does both. Each account there has another tmux, or
//! another start-up file (`scripts/stores/ssh-tmux/accounts.sh`).

// A skipped test says so where the person running it will see.
#![allow(clippy::print_stderr)]

use std::future::Future;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use ferry_store::StoreExt as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use super::*;
use crate::connections::{ConnectionDraft, ConnectionSettings};
use crate::core::testing::started;

const SIZE: TerminalSize = TerminalSize {
    columns: 90,
    rows: 30,
};

/// Every tmux there is, oldest first.
const AGES: [&str; 10] = [
    "t23", "t26", "t29", "t30", "t31", "t32", "t33", "t34", "t35", "t36",
];

/// A way to the computer that a test can cut.
struct Relay {
    port: u16,
    /// Counts cuts: a connection ends when the number changes.
    cut: watch::Sender<u32>,
    /// From this cut on nothing passes, and neither side is told.
    hole: watch::Sender<u32>,
    /// Whether new connections are turned away.
    closed: watch::Sender<bool>,
    /// Whether what goes to the computer goes slowly.
    slow: watch::Sender<bool>,
    /// How many connections there were.
    met: AtomicU32,
}

/// Passes on what comes, and 200 KB a second of it while it is slow.
async fn pass(
    mut from: tokio::net::tcp::ReadHalf<'_>,
    mut to: tokio::net::tcp::WriteHalf<'_>,
    slow: Option<watch::Receiver<bool>>,
) {
    let mut piece = vec![0; 10 * 1024];
    while let Ok(length @ 1..) = from.read(&mut piece).await {
        if to.write_all(&piece[..length]).await.is_err() {
            break;
        }
        if slow.as_ref().is_some_and(|slow| *slow.borrow()) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let _ = to.shutdown().await;
}

impl Relay {
    async fn to(port: u16) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = Arc::new(Self {
            port: listener.local_addr().unwrap().port(),
            cut: watch::Sender::new(0),
            hole: watch::Sender::new(0),
            closed: watch::Sender::new(false),
            slow: watch::Sender::new(false),
            met: AtomicU32::new(0),
        });
        let here = Arc::clone(&relay);
        tokio::spawn(async move {
            while let Ok((mut near, _)) = listener.accept().await {
                if *here.closed.borrow() {
                    let _ = near.shutdown().await;
                    continue;
                }
                here.met.fetch_add(1, Ordering::SeqCst);
                let slow = here.slow.subscribe();
                let (mut cut, mut hole) = (here.cut.subscribe(), here.hole.subscribe());
                tokio::spawn(async move {
                    let mut far = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                    let (from_near, to_near) = near.split();
                    let (from_far, to_far) = far.split();
                    let both = async {
                        tokio::join!(
                            pass(from_near, to_far, Some(slow)),
                            pass(from_far, to_near, None)
                        )
                    };
                    tokio::select! {
                        _ = both => {}
                        _ = cut.changed() => {}
                        _ = hole.changed() => {
                            // Both ends are held, and nobody hears anything.
                            std::future::pending::<()>().await;
                        }
                    }
                });
            }
        });
        relay
    }

    /// Ends every connection, and both sides hear it.
    fn cut(&self) {
        self.cut.send_modify(|n| *n += 1);
    }

    /// Every connection there is goes silent, as when a phone is out of
    /// reach. New ones get through.
    fn silence(&self) {
        self.hole.send_modify(|n| *n += 1);
    }

    fn close(&self, closed: bool) {
        self.closed.send_replace(closed);
    }
}

/// A computer of the tests, a core that knows it, and the way between.
struct Bench {
    core: Arc<Core>,
    _dir: tempfile::TempDir,
    relay: Arc<Relay>,
    settings: SshSettings,
    password: String,
    id: i64,
}

impl Bench {
    async fn new(port: u16, user: &str, terminal: SshTerminal) -> Self {
        let (core, dir) = tokio::task::spawn_blocking(started).await.unwrap();
        let relay = Relay::to(port).await;
        let key = ssh_host_key("127.0.0.1".into(), port).await.unwrap();
        let settings = SshSettings {
            host: "127.0.0.1".into(),
            away_host: None,
            port: relay.port,
            user: user.into(),
            sign_in: SshSignIn::Password,
            public_key: None,
            host_key: Some(key.key),
            folder: None,
            terminal,
            files: None,
        };
        let password = std::env::var("FERRY_TEST_SSH_PASSWORD").unwrap();
        let id = core
            .add_connection(draft(&settings, &password))
            .await
            .unwrap()
            .id;
        let bench = Self {
            core,
            _dir: dir,
            relay,
            settings,
            password,
            id,
        };
        // tmux may still be ending from the test before.
        bench.sh("tmux kill-server; rm -f .tmux-is.kept").await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        bench
    }

    /// What a command on the computer prints.
    async fn sh(&self, command: &str) -> String {
        let server = self.core.shared.ssh_server_of(self.id).await.unwrap();
        let printed = server
            .run_in(None, &format!("{{ {command}; }} 2>&1"))
            .await
            .unwrap();
        printed.map_or_else(String::new, |output| {
            String::from_utf8_lossy(&output.stdout)
                .trim_end()
                .to_owned()
        })
    }

    async fn open(&self, start: TerminalStart) -> Arc<TerminalSession> {
        self.open_in(None, start).await
    }

    async fn open_in(&self, folder: Option<&str>, start: TerminalStart) -> Arc<TerminalSession> {
        let folder = folder.map(str::to_owned);
        let terminal = self
            .core
            .open_terminal(self.id, folder, start, SIZE)
            .await
            .unwrap();
        self.opened(&terminal).await;
        terminal
    }

    async fn opened(&self, terminal: &TerminalSession) {
        until("open", || async {
            let state = terminal.state();
            assert!(
                !matches!(state, TerminalState::Ended { .. }),
                "ended: {state:?}"
            );
            state == TerminalState::Open
        })
        .await;
    }

    async fn clients(&self) -> usize {
        let clients = self.sh("tmux list-clients -F \"#{client_pid}\"").await;
        clients
            .lines()
            .filter(|line| line.parse::<u32>().is_ok())
            .count()
    }

    async fn size_of(&self, name: &str) -> String {
        self.sh(&format!(
            "tmux display-message -p -t {name} \"#{{window_width}}x#{{window_height}}\""
        ))
        .await
    }
}

fn draft(ssh: &SshSettings, secret: &str) -> ConnectionDraft {
    ConnectionDraft {
        name: "Pi".into(),
        settings: ConnectionSettings::Ssh { ssh: ssh.clone() },
        secret: Some(secret.to_owned()),
        account_id: None,
    }
}

/// A port of the test stores, or `None` and a word that the test is skipped.
fn port(test: &str, name: &str) -> Option<u16> {
    let port = std::env::var(name).ok().and_then(|port| port.parse().ok());
    if port.is_none() {
        eprintln!("SKIPPED {test}: {name} is not set. Run `make stores-up` and `make test-tmux`.");
    }
    port
}

async fn until<F: Future<Output = bool>>(what: &str, mut is: impl FnMut() -> F) {
    let began = Instant::now();
    while !is().await {
        assert!(began.elapsed() < Duration::from_secs(25), "never: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What a terminal has shown since it was last asked.
#[derive(Clone, Default)]
struct Shown(Arc<Mutex<String>>);

impl Shown {
    fn of(terminal: &Arc<TerminalSession>) -> Self {
        let shown = Self::default();
        let (text, terminal) = (Arc::clone(&shown.0), Arc::downgrade(terminal));
        tokio::spawn(async move {
            while let Some(terminal) = terminal.upgrade() {
                let next = terminal.next_output();
                match tokio::time::timeout(Duration::from_millis(300), next).await {
                    Ok(Some(bytes)) => text
                        .lock()
                        .unwrap()
                        .push_str(&String::from_utf8_lossy(&bytes)),
                    Ok(None) => break,
                    Err(_) => {}
                }
            }
        });
        shown
    }

    fn has(&self, text: &str) -> bool {
        self.0.lock().unwrap().contains(text)
    }

    fn forget(&self) {
        self.0.lock().unwrap().clear();
    }

    async fn until(&self, text: &str) {
        let began = Instant::now();
        while !self.has(text) {
            assert!(
                began.elapsed() < Duration::from_secs(25),
                "{text:?} was never shown, but {:?}",
                self.0.lock().unwrap()
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
}

async fn typed(terminal: &TerminalSession, text: &str) {
    terminal.send(text.as_bytes().to_vec()).await.unwrap();
}

fn key(terminal: &TerminalSession) -> String {
    terminal.details().session.unwrap().key
}

/// The heart of it, in every tmux: a program goes on while the line is cut,
/// and the terminal comes back to it and to what it printed.
#[test]
fn what_runs_goes_on_while_the_line_is_cut() {
    let test = "what_runs_goes_on_while_the_line_is_cut";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        for user in AGES {
            let bench = Bench::new(port, user, SshTerminal::Automatic).await;
            let version = bench.sh("tmux -V").await;
            let terminal = bench.open(TerminalStart::GoOn).await;
            let shown = Shown::of(&terminal);
            let details = terminal.details();
            assert_eq!(details.way, Some(TerminalWay::Tmux), "{version}");
            assert_eq!(details.not_used, ["terminal.mosh.no-answer"]);
            assert_eq!(details.notice, None);
            let session = details.session.unwrap();
            assert_eq!(session.name, "ferry");
            assert!(session.fits && !session.open_elsewhere);

            typed(
                &terminal,
                "i=0; while sleep 0.1; do i=$((i+1)); echo tick-$i.; done\n",
            )
            .await;
            shown.until("tick-5.").await;
            bench.relay.cut();
            until("noticed", || async {
                matches!(terminal.state(), TerminalState::Reconnecting { .. })
            })
            .await;
            shown.forget();
            bench.opened(&terminal).await;
            shown.until("tick-60.").await;
            assert_eq!(key(&terminal), session.key, "{version}");
            assert_eq!(bench.clients().await, 1, "{version}");
            typed(&terminal, "\u{3}").await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            typed(&terminal, "echo back-$((40+2))\n").await;
            shown.until("back-42").await;

            // Closed in Ferry it goes on, and the next terminal is in it.
            terminal.end();
            until("left", || async { bench.clients().await == 0 }).await;
            let again = bench.open(TerminalStart::GoOn).await;
            let shown = Shown::of(&again);
            assert_eq!(key(&again), session.key, "{version}");
            shown.until("back-42").await;
            bench.sh("tmux kill-server").await;
            until("over", || async {
                matches!(again.state(), TerminalState::Ended { .. })
            })
            .await;
            assert!(!again.details().left_running);
            eprintln!("{version}: ok");
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// The device was out of reach when the line died: the computer still counts
/// the old terminal, and nobody told Ferry either.
#[test]
fn a_line_that_dies_in_silence_is_found_out_and_leaves_nothing_behind() {
    let test = "a_line_that_dies_in_silence_is_found_out_and_leaves_nothing_behind";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        for user in ["t23", "t30", "t36"] {
            let bench = Bench::new(port, user, SshTerminal::Tmux).await;
            let terminal = bench.open(TerminalStart::GoOn).await;
            let shown = Shown::of(&terminal);
            typed(&terminal, "echo up-$((40+2))\n").await;
            shown.until("up-42").await;
            let before = key(&terminal);

            // Back in front: found out within seconds, not after a minute.
            bench.relay.silence();
            let began = Instant::now();
            terminal.network_changed();
            until("noticed", || async {
                matches!(terminal.state(), TerminalState::Reconnecting { .. })
            })
            .await;
            let noticed = began.elapsed();
            bench.opened(&terminal).await;
            let took = began.elapsed();
            eprintln!("{user}: noticed after {noticed:?}, back after {took:?}");
            assert!(took < Duration::from_secs(9), "{user}: {took:?}");
            assert_eq!(key(&terminal), before);
            let session = terminal.details().session.unwrap();
            assert!(session.fits && !session.open_elsewhere, "{session:?}");
            assert_eq!(bench.clients().await, 1, "{user}: the dead one is there");

            // A person who went to another session in tmux itself is there
            // again afterwards.
            bench.sh("tmux new-session -d -s theirs").await;
            tokio::time::sleep(Duration::from_millis(900)).await;
            bench
                .sh("tmux switch-client -c $(tmux list-clients -F \"#{client_tty}\") -t theirs")
                .await;
            bench.relay.silence();
            terminal.network_changed();
            until("there again", || async {
                let session = terminal.details().session.unwrap();
                terminal.state() == TerminalState::Open && session.name == "theirs"
            })
            .await;

            // The system ended the app at such a moment: the next one knows
            // its own dead terminal, and goes on with that session.
            bench.relay.silence();
            let Bench {
                core,
                _dir,
                settings,
                password,
                id,
                relay,
            } = bench;
            let (config, services) = (core.config(), core.shared.services.clone());
            drop(terminal);
            drop(core);
            let core = Core::start(config, services).await?;
            let bench = Bench {
                core,
                _dir,
                settings,
                password,
                id,
                relay,
            };
            let terminal = bench.open(TerminalStart::GoOn).await;
            assert_eq!(terminal.details().session.unwrap().name, "theirs");
            assert_eq!(bench.clients().await, 1, "{user}: the dead one is there");
            bench.sh("tmux kill-server").await;
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// An upload fills a slow line, so the computer's answer comes long after
/// the time a silent one is given. Neither the upload nor the terminal is
/// broken off; and silence is found out as soon as ever.
#[test]
fn a_busy_line_is_not_a_dead_one() {
    let test = "a_busy_line_is_not_a_dead_one";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        let bench = Bench::new(port, "t36", SshTerminal::Tmux).await;
        let terminal = bench.open(TerminalStart::GoOn).await;
        let shown = Shown::of(&terminal);
        let server = bench.core.shared.ssh_server_of(bench.id).await?;
        let upload = |name: &'static str, megabytes: usize| {
            let home = server.store_at(ferry_store::RelPath::root());
            tokio::spawn(async move {
                let body = vec![7; megabytes * 1024 * 1024];
                home.write_bytes(&name.parse().unwrap(), body.into()).await
            })
        };
        let met = bench.relay.met.load(Ordering::SeqCst);

        bench.relay.slow.send_replace(true);
        let began = Instant::now();
        let busy = upload("busy", 6);
        tokio::time::sleep(Duration::from_secs(3)).await;
        typed(&terminal, "echo late-$((40+2))\n").await;
        terminal.network_changed();
        while !busy.is_finished() {
            assert_eq!(terminal.state(), TerminalState::Open);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        busy.await.unwrap()?;
        let took = began.elapsed();
        eprintln!("the upload took {took:?}");
        assert!(took > Duration::from_secs(12), "not slow: {took:?}");
        shown.until("late-42").await;
        assert_eq!(terminal.state(), TerminalState::Open);
        assert_eq!(bench.relay.met.load(Ordering::SeqCst), met);

        // The same, and then the line dies.
        let busy = upload("lost", 6);
        tokio::time::sleep(Duration::from_secs(3)).await;
        bench.relay.slow.send_replace(false);
        bench.relay.silence();
        let began = Instant::now();
        terminal.network_changed();
        until("noticed", || async {
            matches!(terminal.state(), TerminalState::Reconnecting { .. })
        })
        .await;
        let noticed = began.elapsed();
        eprintln!("noticed after {noticed:?}");
        assert!(noticed < Duration::from_secs(7), "{noticed:?}");
        assert!(busy.await.unwrap().is_err());
        bench.opened(&terminal).await;
        bench.sh("rm -f busy lost; tmux kill-server").await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// Two terminals are two sessions, also when they are opened at once; and a
/// session that another computer has open is neither taken nor shrunk.
#[test]
fn nobody_loses_a_session_to_another() {
    let test = "nobody_loses_a_session_to_another";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        for user in ["t23", "t30", "t31", "t32", "t36"] {
            let bench = Bench::new(port, user, SshTerminal::Tmux).await;
            bench
                .sh("tmux new-session -d -s theirs; tmux new-session -d -s \"odd # name\"")
                .await;
            let wide = TerminalSize {
                columns: 150,
                rows: 50,
            };
            let other = Bench::new_beside(&bench).await;
            let open = |core: &Arc<Core>, id, size| {
                let core = Arc::clone(core);
                async move {
                    core.open_terminal(id, None, TerminalStart::GoOn, size)
                        .await
                }
            };
            let (one, two) = tokio::join!(
                open(&bench.core, bench.id, SIZE),
                open(&bench.core, bench.id, SIZE)
            );
            let (one, two) = (one?, two?);
            bench.opened(&one).await;
            bench.opened(&two).await;
            assert_ne!(key(&one), key(&two), "{user}");
            let names = [&one, &two].map(|one| one.details().session.unwrap().name);
            assert!(names.contains(&"theirs".to_owned()), "{names:?}");
            assert!(names.contains(&"odd # name".to_owned()), "{names:?}");

            // The other computer: everything is open, so a new one.
            let third = open(&other.core, other.id, wide).await?;
            bench.opened(&third).await;
            assert_eq!(third.details().session.unwrap().name, "ferry");
            until("its size", || async {
                bench.size_of("ferry").await.starts_with("150x")
            })
            .await;

            // Gone to by hand from here.
            let listed = one.tmux_sessions().await?;
            assert_eq!(listed.len(), 3, "{listed:?}");
            let there = listed.iter().find(|one| one.name == "ferry").unwrap();
            assert!(there.open_elsewhere && there.made_by_ferry && !there.shown_here);
            one.switch_to(there.key.clone()).await?;
            let session = one.details().session.unwrap();
            assert!(session.open_elsewhere);
            let can = ["t32", "t36"].contains(&user);
            assert_eq!((session.can_fit, session.fits), (can, !can), "{user}");
            tokio::time::sleep(Duration::from_millis(300)).await;
            let size = bench.size_of("ferry").await;
            assert_eq!(size.starts_with("150x"), can, "{user}: {size}");
            if can {
                typed(&one, "x").await;
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert!(bench.size_of("ferry").await.starts_with("150x"));
                one.fit(true).await?;
                assert!(one.details().session.unwrap().fits);
                until("smaller", || async {
                    bench.size_of("ferry").await.starts_with("90x")
                })
                .await;
                one.fit(false).await?;
            }
            one.end();
            until("its own size again", || async {
                bench.size_of("ferry").await.starts_with("150x")
            })
            .await;
            assert_eq!(third.state(), TerminalState::Open);
            bench.sh("tmux kill-server").await;
            eprintln!("{user}: ok");
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

impl Bench {
    /// Another device with the same computer.
    async fn new_beside(bench: &Bench) -> Self {
        let (core, dir) = tokio::task::spawn_blocking(started).await.unwrap();
        let saved = core.add_connection(draft(&bench.settings, &bench.password));
        let id = saved.await.unwrap().id;
        Self {
            core,
            _dir: dir,
            relay: Arc::clone(&bench.relay),
            settings: bench.settings.clone(),
            password: bench.password.clone(),
            id,
        }
    }
}

/// What is typed while the line is down: all of it once, when everything
/// before is known to have arrived; otherwise none of it, and that is said.
#[test]
fn what_is_typed_while_the_line_is_down_is_never_half_a_command() {
    let test = "what_is_typed_while_the_line_is_down_is_never_half_a_command";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        let bench = Bench::new(port, "t35", SshTerminal::Tmux).await;
        bench.sh("rm -f once half").await;
        let terminal = bench.open(TerminalStart::GoOn).await;
        let shown = Shown::of(&terminal);
        typed(&terminal, "echo up-$((40+2))\n").await;
        shown.until("up-42").await;
        // Long enough for the computer to confirm it.
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let down = || async {
            until("down", || async {
                matches!(terminal.state(), TerminalState::Reconnecting { .. })
            })
            .await;
        };

        bench.relay.close(true);
        bench.relay.cut();
        down().await;
        typed(&terminal, "echo run >>once\n").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        bench.relay.close(false);
        terminal.network_changed();
        bench.opened(&terminal).await;
        until("it ran", || async { bench.sh("cat once").await == "run" }).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(bench.sh("cat once").await, "run", "it ran twice");
        assert_eq!(terminal.details().notice, None);

        // The beginning is lost on the way.
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        bench.relay.silence();
        bench.relay.close(true);
        typed(&terminal, "echo never-").await;
        terminal.network_changed();
        down().await;
        typed(&terminal, "touch half\n").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        bench.relay.close(false);
        terminal.network_changed();
        bench.opened(&terminal).await;
        assert_eq!(
            terminal.details().notice.as_deref(),
            Some("terminal.typed-lost")
        );
        terminal.notice_was_read();
        assert_eq!(terminal.details().notice, None);
        shown.forget();
        typed(&terminal, "echo then-$((40+2))\n").await;
        shown.until("then-42").await;
        assert_eq!(bench.sh("ls half; echo").await.matches("half\n").count(), 0);
        bench.sh("tmux kill-server; rm -f once half").await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// A finger scrolls back in any session, and typing leads to the end again.
#[test]
fn a_finger_scrolls_back_and_typing_is_not_swallowed() {
    let test = "a_finger_scrolls_back_and_typing_is_not_swallowed";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        for user in AGES {
            let bench = Bench::new(port, user, SshTerminal::Tmux).await;
            // A session of the person's own: nothing in it is changed.
            bench.sh("tmux new-session -d -s theirs").await;
            let options = bench
                .sh("tmux show-options -t theirs; tmux show-options -g")
                .await;
            let terminal = bench.open(TerminalStart::GoOn).await;
            let shown = Shown::of(&terminal);
            typed(
                &terminal,
                "for i in $(seq 300); do echo line-$i.; done; echo end-$((40+2))\n",
            )
            .await;
            shown.until("end-42").await;
            shown.forget();
            for _ in 0..40 {
                terminal.scroll(3);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            // (By tmux's word: it sends no more of a line than has changed.)
            let back = "tmux display-message -p -t theirs \"#{scroll_position}\"";
            until("back", || async {
                bench.sh(back).await.parse::<u32>().unwrap_or(0) >= 100
            })
            .await;
            typed(&terminal, "echo typed-$((40+2))\n").await;
            shown.until("typed-42").await;
            let mode = "tmux display-message -p -t theirs \"#{pane_in_mode}\"";
            assert_eq!(bench.sh(mode).await, "0", "{user}");

            // Typed while lines still wait to be scrolled: those are not
            // scrolled after it, where they would hide what it did.
            for round in 0..8 {
                shown.forget();
                terminal.scroll(30);
                typed(&terminal, &format!("echo at-once-$((40+{round}))\n")).await;
                shown.until(&format!("at-once-{}", 40 + round)).await;
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert_eq!(bench.sh(mode).await, "0", "{user}, round {round}");
            }

            // Down to the end it is over by itself.
            terminal.scroll(60);
            until("looks back", || async { bench.sh(mode).await == "1" }).await;
            terminal.scroll(-90);
            until("at the end", || async { bench.sh(mode).await == "0" }).await;

            // In a program that fills the screen it is the arrow keys.
            typed(
                &terminal,
                "for i in $(seq 300); do echo row-$i.; done | less\n",
            )
            .await;
            let seen = "tmux capture-pane -p -t theirs";
            until("less", || async {
                bench.sh(seen).await.contains("row-28.")
            })
            .await;
            terminal.scroll(if user == "t23" { -30 } else { -12 });
            // (How far is not asked: the `less` of busybox loses keys that
            // come all at once.)
            until("further down", || async {
                !bench.sh(seen).await.contains("row-1.")
            })
            .await;
            typed(&terminal, "q").await;
            let full = "tmux display-message -p -t theirs \"#{alternate_on}\"";
            until("less is over", || async { bench.sh(full).await == "0" }).await;

            // Two who look: what one left looking back is not in the way.
            terminal.scroll(60);
            until("looks back", || async { bench.sh(mode).await == "1" }).await;
            terminal.end();
            until("closed at the end", || async {
                bench.sh(mode).await == "0"
            })
            .await;
            let after = bench
                .sh("tmux show-options -t theirs; tmux show-options -g")
                .await;
            assert_eq!(after, options, "{user}: options were changed");
            bench.sh("tmux kill-server").await;
            eprintln!("{user}: ok");
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// Open Terminal Here: a session in that folder, and the same one again.
#[test]
fn a_folder_has_its_own_session_whatever_it_is_called() {
    let test = "a_folder_has_its_own_session_whatever_it_is_called";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    let names = [
        ("photos", "ferry-photos"),
        ("two words", "ferry-two-words"),
        ("it's", "ferry-it-s"),
        ("#(touch pwned)", "ferry-touch-pwned"),
        ("$(touch pwned)", "ferry-touch-pwned-2"),
        ("#{version}", "ferry-version"),
        ("-rf", "ferry-rf"),
        ("a:b.c", "ferry-a-b-c"),
        ("new\nline", "ferry-new-line"),
        ("ends in a line break\n", "ferry-ends-in-a-line-break"),
        ("!!", "ferry"),
        ("grüße 日本", "ferry-grüße-日本"),
    ];
    runtime::block_on(async {
        for user in ["t23", "t26", "t31", "t36", "fish", "tcsh"] {
            let bench = Bench::new(port, user, SshTerminal::Tmux).await;
            bench.sh("rm -rf here; mkdir here").await;
            let whole = ["t36", "t23"].contains(&user);
            for (name, called) in &names[..if whole { names.len() } else { 5 }] {
                let folder = format!("here/{name}");
                make_folder(&bench, &folder).await;
                let terminal = bench.open_in(Some(&folder), TerminalStart::InFolder).await;
                let session = terminal.details().session.unwrap();
                assert_eq!(session.name, *called, "{user} {name:?}");
                assert_eq!(terminal.details().notice, None, "{user} {name:?}");
                typed(&terminal, "touch was-here\n").await;
                let path = ferry_store::RelPath::new(&folder).unwrap();
                let server = bench.core.shared.ssh_server_of(bench.id).await?;
                until("in the folder", || async {
                    let listed = server.run_in(Some(&path), "ls").await.unwrap().unwrap();
                    String::from_utf8_lossy(&listed.stdout).contains("was-here")
                })
                .await;
                // While it is open, another one; afterwards the same.
                let second = bench.open_in(Some(&folder), TerminalStart::InFolder).await;
                assert_ne!(key(&second), session.key);
                second.end_session(key(&second)).await?;
                terminal.end();
                until("left", || async { bench.clients().await == 0 }).await;
                let again = bench.open_in(Some(&folder), TerminalStart::InFolder).await;
                assert_eq!(key(&again), session.key, "{user} {name:?}");
                again.end();
                until("left", || async { bench.clients().await == 0 }).await;
            }
            assert!(!bench.sh("find . -name pwned").await.contains("pwned"));

            // A folder that is gone: the home folder, and a word about it.
            let gone = bench
                .open_in(Some("here/no such"), TerminalStart::InFolder)
                .await;
            let details = gone.details();
            assert_eq!(details.notice.as_deref(), Some("terminal.tmux.folder-gone"));
            assert_eq!(
                details.session.unwrap().name,
                if whole { "ferry-2" } else { "ferry" }
            );
            bench.sh("tmux kill-server; rm -rf here").await;
            eprintln!("{user}: ok");
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// Makes a folder whose name may be anything, without a file server: the
/// shell in it is started by Ferry's own quoting.
async fn make_folder(bench: &Bench, folder: &str) {
    let spelled: String = folder
        .bytes()
        .map(|byte| format!("\\0{byte:03o}"))
        .collect();
    bench
        .sh(&format!(
            "d=$(printf %b \"{spelled}x\"); mkdir -p \"${{d%x}}\""
        ))
        .await;
}

/// Start-up files that print, or start tmux themselves, and settings of the
/// person's own. No tmux runs inside another.
#[test]
fn start_up_files_and_settings_of_ones_own() {
    let test = "start_up_files_and_settings_of_ones_own";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        for user in ["starts", "talks", "own", "unkept", "fish", "tcsh"] {
            let bench = Bench::new(port, user, SshTerminal::Automatic).await;
            let terminal = bench.open(TerminalStart::GoOn).await;
            let shown = Shown::of(&terminal);
            assert_eq!(terminal.details().way, Some(TerminalWay::Tmux), "{user}");
            typed(&terminal, "echo up''-42\n").await;
            shown.until("up-42").await;
            let sessions = terminal.tmux_sessions().await?;
            assert_eq!(sessions.len(), 1, "{user}: {sessions:?}");
            let before = key(&terminal);
            bench.relay.cut();
            until("noticed", || async {
                terminal.state() != TerminalState::Open
            })
            .await;
            bench.opened(&terminal).await;
            assert_eq!(key(&terminal), before, "{user}");
            terminal.end();
            until("left", || async { bench.clients().await == 0 }).await;
            let again = bench.open(TerminalStart::GoOn).await;
            assert_eq!(key(&again), before, "{user}");
            bench.sh("tmux kill-server").await;
            eprintln!("{user}: ok");
        }

        // One that starts tmux whatever it is asked: no command runs there,
        // and a terminal is the person's own tmux.
        let bench = Bench::new(port, "always", SshTerminal::Automatic).await;
        let terminal = bench.open(TerminalStart::GoOn).await;
        let shown = Shown::of(&terminal);
        assert_eq!(terminal.details().way, Some(TerminalWay::Ssh));
        typed(&terminal, "echo up''-42 `tmux display-message -p \"#S\"`\n").await;
        shown.until("up-42 mine").await;
        typed(&terminal, "tmux kill-server\n").await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// Each way leads to the next, and says why.
#[test]
fn what_does_not_work_leads_on() {
    let test = "what_does_not_work_leads_on";
    let names = [
        "FERRY_TEST_SSH_TMUX_PORT",
        "FERRY_TEST_SSH_TMUX_DEBIAN_PORT",
        "FERRY_TEST_SSH_TMUX_NO_UTF8_PORT",
        "FERRY_TEST_SSH_PLAIN_PORT",
    ];
    let [Some(tmux), Some(debian), Some(no_utf8), Some(none)] = names.map(|name| port(test, name))
    else {
        return;
    };
    runtime::block_on(async {
        let check = async |bench: &Bench, way, why: &[&str]| {
            let terminal = bench.open(TerminalStart::GoOn).await;
            let shown = Shown::of(&terminal);
            typed(&terminal, "echo up-$((40+2))\n").await;
            shown.until("up-42").await;
            let details = terminal.details();
            assert_eq!(details.way, Some(way));
            assert_eq!(details.not_used, why);
            for code in &details.not_used {
                assert!(crate::codes::error_words(code.clone()).is_some(), "{code}");
            }
            assert_eq!(details.session.is_some(), way == TerminalWay::Tmux);
            terminal
        };
        use SshTerminal::{Automatic, Mosh, Plain, Tmux};
        // tmux where a command over SSH does not look.
        let bench = Bench::new(debian, "ferry", Automatic).await;
        check(&bench, TerminalWay::Tmux, &["terminal.mosh.missing"]).await;
        let support = bench.core.terminal_support(bench.id).await?;
        assert_eq!(
            (support.shell, support.mosh, support.tmux),
            (true, false, true)
        );
        bench.sh("/opt/homebrew/bin/tmux kill-server").await;

        let bench = Bench::new(no_utf8, "ferry", Automatic).await;
        let why = ["terminal.mosh.missing", "terminal.tmux.no-utf8"];
        let terminal = check(&bench, TerminalWay::Ssh, &why).await;
        // Nothing of tmux, and it ends as a shell does.
        assert_eq!(
            terminal.tmux_sessions().await.unwrap_err().detail().code,
            "terminal.tmux.not-used"
        );
        terminal.scroll(5);
        bench.relay.cut();
        until("over", || async {
            matches!(
                terminal.state(),
                TerminalState::Ended { error: Some(_), .. }
            )
        })
        .await;

        let bench = Bench::new(none, "ferry", Mosh).await;
        let why = ["terminal.mosh.no-answer", "terminal.tmux.missing"];
        check(&bench, TerminalWay::Ssh, &why).await;
        let bench = Bench::new(none, "ferry", Tmux).await;
        check(&bench, TerminalWay::Ssh, &["terminal.tmux.missing"]).await;
        let bench = Bench::new(tmux, "t36", Plain).await;
        check(&bench, TerminalWay::Ssh, &[]).await;
        assert!(bench.sh("tmux ls").await.contains("no server"));

        // mosh that did not get through once is not waited for again.
        let bench = Bench::new(tmux, "t36", Automatic).await;
        check(&bench, TerminalWay::Tmux, &["terminal.mosh.no-answer"]).await;
        let began = Instant::now();
        check(&bench, TerminalWay::Tmux, &["terminal.mosh.no-answer"]).await;
        let took = began.elapsed();
        assert!(took < Duration::from_secs(2), "{took:?}");
        bench.sh("tmux kill-server").await;

        // tmux was updated while its sessions ran, and the other way round.
        for (server, program) in [("t26", "t35"), ("t35", "t26")] {
            let bench = Bench::new(tmux, "t35", Tmux).await;
            let be = |is: &str| match is {
                "t35" => "rm -f .tmux-is".to_owned(),
                is => format!("echo {is} >.tmux-is"),
            };
            bench
                .sh(&format!("{}; tmux new-session -d -s old", be(server)))
                .await;
            bench.sh(&be(program)).await;
            let why = ["terminal.tmux.other-version"];
            check(&bench, TerminalWay::Ssh, &why).await;
            bench
                .sh(&format!("{}; tmux kill-server; rm -f .tmux-is", be(server)))
                .await;
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// Left with tmux's own key it goes on; exited, or ended from the menu, it
/// does not.
#[test]
fn leaving_is_told_from_ending() {
    let test = "leaving_is_told_from_ending";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        for user in ["t23", "t29", "t36"] {
            let bench = Bench::new(port, user, SshTerminal::Tmux).await;
            let over = |terminal: Arc<TerminalSession>| async move {
                until("over", || async {
                    matches!(terminal.state(), TerminalState::Ended { .. })
                })
                .await;
                terminal.details().left_running
            };
            let terminal = bench.open(TerminalStart::GoOn).await;
            let first = key(&terminal);
            typed(&terminal, "\u{2}d").await;
            assert!(over(terminal).await, "{user}");
            let back = TerminalStart::Session { key: first.clone() };
            let terminal = bench.open(back.clone()).await;
            assert_eq!(key(&terminal), first);

            terminal.new_session().await?;
            let second = key(&terminal);
            assert_ne!(second, first);
            assert_eq!(terminal.details().session.unwrap().name, "ferry-2");
            terminal.end_session(first.clone()).await?;
            assert_eq!(terminal.state(), TerminalState::Open);
            let gone = terminal.switch_to(first.clone()).await.unwrap_err();
            assert_eq!(gone.detail().code, "terminal.tmux.gone");
            // Ended twice is ended.
            terminal.end_session(first).await?;
            terminal.end_session(second).await?;
            assert!(!over(terminal).await, "{user}");

            // Gone back to, and it is not there any more.
            let terminal = bench.open(back).await;
            let notice = terminal.details().notice;
            assert_eq!(notice.as_deref(), Some("terminal.tmux.was-gone"));
            typed(&terminal, "exit\n").await;
            assert!(!over(terminal).await, "{user}");
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// On the way back the computer says no: once, and then it is over.
#[test]
fn a_refusal_on_the_way_back_ends_it() {
    let test = "a_refusal_on_the_way_back_ends_it";
    let Some(port) = port(test, "FERRY_TEST_SSH_TMUX_PORT") else {
        return;
    };
    runtime::block_on(async {
        for (code, password, changed) in [
            ("store.auth", "wrong-Synthetic-pw-7741", false),
            ("store.ssh.host-key.changed", "", true),
        ] {
            let bench = Bench::new(port, "t35", SshTerminal::Tmux).await;
            let terminal = bench.open(TerminalStart::GoOn).await;
            let mut settings = bench.settings.clone();
            let secret = if changed {
                settings.host_key = Some(ssh_make_key(String::new())?.public_key);
                bench.password.clone()
            } else {
                password.to_owned()
            };
            bench
                .core
                .update_connection(bench.id, draft(&settings, &secret))
                .await?;
            bench.relay.cut();
            until("over", || async {
                matches!(terminal.state(), TerminalState::Ended { .. })
            })
            .await;
            let TerminalState::Ended {
                error: Some(error), ..
            } = terminal.state()
            else {
                panic!("{:?}", terminal.state());
            };
            assert!(error.detail().code.starts_with(code), "{error:?}");
            // And nothing knocks again by itself.
            let server = bench.core.shared.ssh_server_in_use(bench.id);
            assert!(server.is_none_or(|server| server.connects() == 0));
        }
        // A computer that is away: tried for a while, then asked for.
        let bench = Bench::new(port, "t35", SshTerminal::Tmux).await;
        let terminal = bench.open(TerminalStart::GoOn).await;
        bench.relay.close(true);
        bench.relay.cut();
        until("trying", || async {
            matches!(
                terminal.state(),
                TerminalState::Reconnecting { trying: true, .. }
            )
        })
        .await;
        let began = Instant::now();
        while !matches!(
            terminal.state(),
            TerminalState::Reconnecting { trying: false, .. }
        ) {
            assert!(began.elapsed() < Duration::from_secs(90));
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let took = began.elapsed();
        assert!(took > Duration::from_secs(40), "{took:?}");
        bench.relay.close(false);
        terminal.network_changed();
        bench.opened(&terminal).await;
        // Given up while it is away.
        bench.relay.close(true);
        bench.relay.cut();
        until("down", || async { terminal.state() != TerminalState::Open }).await;
        terminal.end();
        until("over", || async {
            matches!(terminal.state(), TerminalState::Ended { error: None, .. })
        })
        .await;
        bench.relay.close(false);
        bench.sh("tmux kill-server").await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

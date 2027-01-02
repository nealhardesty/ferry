//! The client against an unchanged `mosh-server` in a container, through a
//! relay of our own that loses, doubles, delays and reorders datagrams and
//! changes the address they come from.
//!
//! Ignored by default, because they need Docker and take a few minutes:
//!
//! ```text
//! cargo test --manifest-path core/Cargo.toml -p ferry-mosh --test real_server -- --ignored
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::net::SocketAddr;
use std::process::{Command, Output as Done};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use ferry_mosh::{
    Client, Ended, Key, MakingSocket, Options, Output, Predict, Size, Sockets, State,
    SystemSockets, WIDTH_PROBE,
};
use tokio::net::UdpSocket;
use tokio::sync::Notify;
use tokio::time::sleep;

const IMAGE: &str = "ferry-mosh-test";
const SIZE: Size = Size {
    columns: 100,
    rows: 30,
};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn docker(args: &[&str]) -> Done {
    Command::new("docker")
        .args(args)
        .output()
        .expect("these tests need Docker")
}

fn ok(args: &[&str]) -> String {
    let done = docker(args);
    assert!(
        done.status.success(),
        "docker {args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).unwrap()
}

/// A container with one `mosh-server`. It is removed at the end.
struct Computer {
    name: String,
    port: u16,
    key: String,
}

impl Computer {
    fn start(program: &str) -> Self {
        static IMAGE_BUILT: Once = Once::new();
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        IMAGE_BUILT.call_once(|| {
            let from = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/server");
            ok(&["build", "-q", "-t", IMAGE, from]);
        });
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ferry-mosh-test-{}-{count}", std::process::id());
        ok(&[
            "run",
            "-d",
            "--init",
            "--rm",
            "--name",
            &name,
            "-p",
            "127.0.0.1::60001/udp",
            IMAGE,
        ]);
        let mut computer = Self {
            name,
            port: 0,
            key: String::new(),
        };
        let said = computer.run(&[
            "mosh-server",
            "new",
            "-c",
            "256",
            "-p",
            "60001",
            "--",
            "sh",
            "-c",
            program,
        ]);
        let line = said
            .lines()
            .find_map(|l| l.strip_prefix("MOSH CONNECT 60001 "))
            .unwrap();
        computer.key = line.trim().to_owned();
        let port = ok(&["port", &computer.name, "60001/udp"]);
        computer.port = port.trim().rsplit(':').next().unwrap().parse().unwrap();
        computer
    }

    /// A session inside tmux, which can be asked what it shows.
    fn with_tmux() -> Self {
        Self::start(&format!("{WIDTH_PROBE}exec tmux -u new -s t"))
    }

    fn run(&self, command: &[&str]) -> String {
        let mut args = vec!["exec", &self.name];
        args.extend_from_slice(command);
        ok(&args)
    }

    fn tmux(&self, args: &[&str]) -> String {
        let mut all = vec!["tmux", "-u"];
        all.extend_from_slice(args);
        self.run(&all)
    }

    fn server_runs(&self) -> bool {
        docker(&["exec", &self.name, "pgrep", "mosh-server"])
            .status
            .success()
    }

    /// What tmux shows, drawn by the other terminal, colors included.
    fn screen(&self, size: Size) -> vt100::Parser {
        let text = self.tmux(&["capture-pane", "-e", "-p", "-t", "t"]);
        let mut terminal = terminal(size);
        let rows: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
        terminal.process(rows.join("\x1b[K\r\n").as_bytes());
        let at = self.tmux(&["display", "-p", "-t", "t", "#{cursor_y} #{cursor_x}"]);
        let (row, column) = at.trim().split_once(' ').unwrap();
        let (row, column): (u16, u16) = (row.parse().unwrap(), column.parse().unwrap());
        terminal.process(format!("\x1b[{};{}H", row + 1, column + 1).as_bytes());
        terminal
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = docker(&["rm", "-f", &self.name]);
    }
}

fn terminal(size: Size) -> vt100::Parser {
    vt100::Parser::new(
        size.rows.try_into().unwrap(),
        size.columns.try_into().unwrap(),
        0,
    )
}

/// What the line does to datagrams.
#[derive(Clone, Copy, Default)]
struct Line {
    lost: u64,
    doubled: u64,
    delay: u64,
    jitter: u64,
}

const BAD: Line = Line {
    lost: 25,
    doubled: 15,
    delay: 30,
    jitter: 90,
};

struct Relay {
    address: SocketAddr,
    line: Mutex<Line>,
    cut: AtomicBool,
    dice: AtomicU64,
    /// Towards the server; replaced to change the address it sees.
    out: Mutex<Arc<UdpSocket>>,
    hop: Notify,
    client: Mutex<Option<SocketAddr>>,
    from_client: AtomicUsize,
}

impl Relay {
    async fn start(server: u16, line: Line) -> Arc<Self> {
        let inside = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let relay = Arc::new(Self {
            address: inside.local_addr().unwrap(),
            line: Mutex::new(line),
            cut: AtomicBool::new(false),
            dice: AtomicU64::new(0x9E37_79B9_7F4A_7C15),
            out: Mutex::new(Self::socket(server).await),
            hop: Notify::new(),
            client: Mutex::new(None),
            from_client: AtomicUsize::new(0),
        });
        let (r, i) = (Arc::clone(&relay), Arc::clone(&inside));
        tokio::spawn(async move {
            let mut buffer = [0; 2048];
            loop {
                let Ok((n, from)) = i.recv_from(&mut buffer).await else {
                    continue;
                };
                *r.client.lock().unwrap() = Some(from);
                r.from_client.fetch_add(1, Ordering::Relaxed);
                let out = Arc::clone(&r.out.lock().unwrap());
                r.pass(buffer[..n].to_vec(), out, None);
            }
        });
        let r = Arc::clone(&relay);
        tokio::spawn(async move {
            let mut buffer = [0; 2048];
            loop {
                let out = Arc::clone(&r.out.lock().unwrap());
                let n = tokio::select! {
                    n = out.recv(&mut buffer) => n,
                    () = r.hop.notified() => continue,
                };
                let client = *r.client.lock().unwrap();
                if let (Ok(n), Some(client)) = (n, client) {
                    r.pass(buffer[..n].to_vec(), Arc::clone(&inside), Some(client));
                }
            }
        });
        relay
    }

    async fn socket(server: u16) -> Arc<UdpSocket> {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        socket.connect(("127.0.0.1", server)).await.unwrap();
        Arc::new(socket)
    }

    /// From now on the server sees another address, and what it still sends
    /// to the old one is lost.
    async fn move_client(&self, server: u16) {
        *self.out.lock().unwrap() = Self::socket(server).await;
        self.hop.notify_one();
    }

    fn roll(&self, sides: u64) -> u64 {
        let next = |x: u64| {
            Some(
                x.wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407),
            )
        };
        let old = self
            .dice
            .try_update(Ordering::Relaxed, Ordering::Relaxed, next)
            .unwrap();
        (old >> 33) % sides
    }

    fn pass(&self, datagram: Vec<u8>, socket: Arc<UdpSocket>, to: Option<SocketAddr>) {
        let line = *self.line.lock().unwrap();
        for _ in 0..1 + u64::from(self.roll(100) < line.doubled) {
            if self.cut.load(Ordering::Relaxed) || self.roll(100) < line.lost {
                continue;
            }
            let wait = ms(line.delay + self.roll(line.jitter + 1));
            let (datagram, socket) = (datagram.clone(), Arc::clone(&socket));
            tokio::spawn(async move {
                sleep(wait).await;
                let _ = match to {
                    Some(to) => socket.send_to(&datagram, to).await,
                    None => socket.send(&datagram).await,
                };
            });
        }
    }
}

/// An app's side: a client, and a terminal written by somebody else that
/// takes its bytes.
struct App {
    client: Arc<Client>,
    terminal: Arc<Mutex<vt100::Parser>>,
    bytes: Arc<Mutex<Vec<u8>>>,
    clips: Arc<Mutex<Vec<String>>>,
    size: Size,
}

impl App {
    fn start(server: SocketAddr, key: &str, predict: Predict, sockets: impl Sockets) -> Self {
        let options = Options {
            server,
            key: Key::parse(key).unwrap(),
            size: SIZE,
            predict,
        };
        let client = Arc::new(Client::start(options, sockets).unwrap());
        let app = Self {
            client: Arc::clone(&client),
            terminal: Arc::new(Mutex::new(terminal(SIZE))),
            bytes: Arc::default(),
            clips: Arc::default(),
            size: SIZE,
        };
        let (t, b, c) = (
            Arc::clone(&app.terminal),
            Arc::clone(&app.bytes),
            Arc::clone(&app.clips),
        );
        tokio::spawn(async move {
            while let Some(output) = client.next_output().await {
                match output {
                    Output::Bytes(bytes) => {
                        t.lock().unwrap().process(&bytes);
                        b.lock().unwrap().extend_from_slice(&bytes);
                    }
                    Output::Clipboard(text) => c.lock().unwrap().push(text),
                }
            }
        });
        app
    }

    fn text(&self) -> String {
        let terminal = self.terminal.lock().unwrap();
        terminal
            .screen()
            .rows(0, self.size.columns)
            .map(|r| r.trim_end().to_owned() + "\n")
            .collect()
    }

    fn type_text(&self, text: &str) {
        self.client.send(text.as_bytes()).unwrap();
    }

    async fn wait(&self, what: &str, within: Duration, mut until: impl FnMut(&Self) -> bool) {
        let end = Instant::now() + within;
        while !until(self) {
            assert!(
                Instant::now() < end,
                "{what}: not in {within:?}; shown:\n{}",
                self.text()
            );
            sleep(ms(20)).await;
        }
    }

    async fn wait_for(&self, text: &str) {
        self.wait(text, ms(20_000), |app| app.text().contains(text))
            .await;
    }

    /// Waits until the app shows, cell by cell, what the computer shows.
    async fn agrees(&self, computer: &Computer, what: &str) {
        let end = Instant::now() + ms(15_000);
        loop {
            let theirs = computer.screen(self.size);
            let difference = difference(self.terminal.lock().unwrap().screen(), theirs.screen());
            match difference {
                None => return,
                Some(d) if Instant::now() > end => {
                    panic!(
                        "{what}: {d}; shown:\n{}\nthere:\n{}",
                        self.text(),
                        theirs.screen().contents()
                    )
                }
                Some(_) => sleep(ms(150)).await,
            }
        }
    }
}

fn difference(a: &vt100::Screen, b: &vt100::Screen) -> Option<String> {
    let (rows, columns) = a.size();
    for row in 0..u16::from(rows) {
        for column in 0..u16::from(columns) {
            let (x, y) = (a.cell(row, column)?, b.cell(row, column)?);
            let text = |c: &vt100::Cell| {
                if c.has_contents() {
                    c.contents().to_owned()
                } else {
                    " ".to_owned()
                }
            };
            let look = |c: &vt100::Cell| {
                // The color of a blank's text shows nowhere.
                let fg = if text(c) == " " {
                    vt100::Color::Default
                } else {
                    c.fgcolor()
                };
                (fg, c.bgcolor(), c.bold(), c.underline(), c.inverse())
            };
            if text(x) != text(y) || look(x) != look(y) {
                return Some(format!(
                    "row {row} column {column}: {:?} {:?} and {:?} {:?}",
                    text(x),
                    look(x),
                    text(y),
                    look(y)
                ));
            }
        }
    }
    (a.cursor_position() != b.cursor_position()).then(|| {
        format!(
            "cursor {:?} and {:?}",
            a.cursor_position(),
            b.cursor_position()
        )
    })
}

async fn begin(computer: &Computer, line: Line, predict: Predict) -> (Arc<Relay>, App) {
    let relay = Relay::start(computer.port, line).await;
    let app = App::start(relay.address, &computer.key, predict, SystemSockets);
    (relay, app)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn full_screen_programs_over_a_bad_line() {
    let computer = Computer::with_tmux();
    let (_relay, app) = begin(&computer, BAD, Predict::Slow).await;
    app.wait_for("$").await;
    app.type_text(
        "for i in $(seq 1 300); do echo \"row $i of a long file $((i * i))\"; done > f\r",
    );
    app.type_text("vim -u NONE -N +'syntax on' +'set number' f\r");
    app.wait_for("row 20 of a long file 400").await;
    app.agrees(&computer, "vim").await;
    for keys in [
        "\x1bOB\x1bOB\x1bOC\x1bOC",
        "ddp",
        "\x06",
        "ohello 日本 wörld\x1b",
        "G",
        "gg",
        ":%s/long/short/g\r",
    ] {
        app.type_text(keys);
        sleep(ms(200)).await;
    }
    app.agrees(&computer, "vim after changes").await;
    app.type_text(":q!\r");
    // vim drops what is typed while it leaves, however long that takes: only
    // the shell's next prompt says that it is gone.
    app.wait("the prompt", ms(20_000), |app| {
        app.text().trim_end().ends_with('$')
    })
    .await;
    app.type_text("less f\r");
    app.wait_for("row 1 of").await;
    app.type_text("   b/27\r");
    app.agrees(&computer, "less").await;
    app.type_text("q");
    app.type_text("clear; top -d 1 -n 3; clear\r");
    sleep(ms(5000)).await;
    app.agrees(&computer, "after top").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn colors_and_wide_characters() {
    let computer = Computer::with_tmux();
    let (_relay, app) = begin(&computer, BAD, Predict::Slow).await;
    app.wait_for("$").await;
    // No colored blank in the last column: tmux and the terminal inside mosh-server
    // do not agree about it, and mosh-client shows what the server has, as we do.
    app.type_text("clear; for i in $(seq 0 255); do printf '\\e[38;5;%dm%3d\\e[48;5;%dm \\e[m' $i $i $((255 - i)); [ $((i % 24)) = 23 ] && echo; done; printf '\\e[1;4;7;38;2;10;200;30mstyled\\e[m\\n'\r");
    app.wait_for("255").await;
    app.agrees(&computer, "256 colors").await;
    app.type_text("printf '日本語 한국어 é e\\xcc\\x81 👍 │─┐ ±→ x\\n%.0s' 1 2 3 4 5; printf '%099d日本\\n' 0\r");
    app.wait_for("한국어").await;
    app.agrees(&computer, "wide characters").await;
    // Parts of rows, over and over, at places of their own.
    // Nothing wide: a program that cuts a wide character in half gets another
    // screen from tmux than from mosh-server, and mosh-client shows the latter too.
    app.type_text("clear; for i in $(seq 1 400); do printf '\\e[%d;%dH\\e[3%dm%s' $((i * 7 % 28 + 1)) $((i * 13 % 90 + 1)) $((i % 8)) \"$i-é\"; done; printf '\\e[29;1H\\e[mdone\\n'\r");
    app.wait_for("done").await;
    app.agrees(&computer, "scattered").await;
}

/// The characters whose width the server's table and today's disagree about.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn a_row_stays_in_step_when_tables_of_widths_differ() {
    // U+1FAE8 is narrow for Alpine 3.22, U+1F600 wide for both. Z goes over the
    // third column: after the one it is b, after the other a.
    let program = "stty -echo; clear; printf '\\360\\237\\253\\250abc\\033[1;3HZ\\n\\360\\237\\230\\200abc\\033[2;3HZ\\n'; sleep 1; printf '\\033[1;5Hend'; sleep 20";
    let computer = Computer::start(&format!("{WIDTH_PROBE}{program}"));
    let (_relay, app) = begin(&computer, BAD, Predict::Slow).await;
    app.wait_for("end").await;
    // The app's terminal counts two columns, as most do; each character is at
    // the server's place all the same.
    let bytes = app.bytes.lock().unwrap().clone();
    let bytes = String::from_utf8_lossy(&bytes);
    assert!(
        bytes.contains("\u{1FAE8}\x1b[1;2Ha") || bytes.contains("\u{1FAE8}\x1b[1;2HaZ"),
        "{bytes:?}"
    );
    assert!(
        app.text().starts_with("aZcend\n\u{1F600}Zbc\n") || app.text().contains("aZcend"),
        "{}",
        app.text()
    );
    assert!(app.text().contains("\u{1F600}Zbc"), "{}", app.text());
    assert!(
        app.clips.lock().unwrap().is_empty(),
        "the probe's answer is nobody's clipboard"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn a_flood_is_stopped_at_once() {
    let computer = Computer::with_tmux();
    let line = Line {
        lost: 5,
        doubled: 5,
        delay: 50,
        jitter: 30,
    };
    let (relay, app) = begin(&computer, line, Predict::Slow).await;
    app.wait_for("$").await;
    app.type_text("seq 1 200000\r");
    app.wait("the end of the flood", ms(60_000), |app| {
        app.text().contains("200000\n")
    })
    .await;
    app.agrees(&computer, "after a flood").await;
    app.type_text("yes 'a line without end'\r");
    app.wait_for("a line without end").await;
    sleep(ms(1500)).await;
    let asked = Instant::now();
    app.type_text("\x03");
    app.wait("^C", ms(5000), |app| app.text().contains("^C"))
        .await;
    println!("a flood stopped after {:?}", asked.elapsed());
    app.agrees(&computer, "after ^C").await;
    println!(
        "datagrams sent: {}",
        relay.from_client.load(Ordering::Relaxed)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn every_key_arrives_once_while_the_address_changes() {
    let computer = Computer::with_tmux();
    let (relay, app) = begin(&computer, BAD, Predict::Always).await;
    app.wait_for("$").await;
    app.type_text("clear; cat > typed\r");
    let mut want = String::new();
    for i in 0..120u32 {
        let word = format!("{}{}", i * 7919 % 1000, if i % 6 == 5 { "\r" } else { " " });
        app.type_text(&word);
        want.push_str(&word.replace('\r', "\n"));
        sleep(ms(40)).await;
        if i % 10 == 9 {
            relay.move_client(computer.port).await;
        }
        if i % 25 == 24 {
            app.client.network_changed();
        }
    }
    app.type_text("\x04");
    app.agrees(&computer, "typing on the move").await;
    assert_eq!(computer.run(&["cat", "typed"]), want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn a_new_size_reaches_the_program() {
    let computer = Computer::with_tmux();
    let (_relay, mut app) = begin(&computer, BAD, Predict::Slow).await;
    app.wait_for("$").await;
    for (columns, rows) in [(60, 20), (140, 45), (41, 9), (100, 30)] {
        let size = Size { columns, rows };
        // As an app's terminal does: its size changes, then the client hears of it.
        *app.terminal.lock().unwrap() = terminal(size);
        app.size = size;
        app.client.resize(size);
        sleep(ms(600)).await;
        app.type_text("clear; stty size\r");
        app.wait_for(&format!("{rows} {columns}")).await;
        app.agrees(&computer, "a new size").await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn the_end_from_either_side() {
    let computer = Computer::start("echo hello; read x; echo bye; exit");
    let (_relay, app) = begin(&computer, BAD, Predict::Slow).await;
    app.wait_for("hello").await;
    app.type_text("\r");
    app.wait("the end", ms(10_000), |app| {
        app.client.state() == State::Ended(Ended::ByServer)
    })
    .await;
    app.wait_for("bye").await;
    app.wait("the server to go", ms(6000), |_| !computer.server_runs())
        .await;

    let computer = Computer::start("echo hello; cat > typed");
    let (_relay, app) = begin(&computer, BAD, Predict::Slow).await;
    app.wait_for("hello").await;
    app.type_text("last\r");
    app.client.close();
    app.wait("the end", ms(6000), |app| {
        matches!(app.client.state(), State::Ended(_))
    })
    .await;
    assert_eq!(app.client.state(), State::Ended(Ended::Closed));
    app.wait("the server to go", ms(6000), |_| !computer.server_runs())
        .await;
    assert_eq!(
        computer.run(&["cat", "typed"]),
        "last\n",
        "what was typed went first"
    );

    // A client that is dropped leaves nothing running.
    let computer = Computer::start("echo hello; cat");
    let relay = Relay::start(computer.port, Line::default()).await;
    let key = Key::parse(&computer.key).unwrap();
    let options = Options {
        server: relay.address,
        key,
        size: SIZE,
        predict: Predict::Slow,
    };
    let client = Client::start(options, SystemSockets).unwrap();
    assert!(client.next_output().await.is_some());
    drop(client);
    app.wait("the server to go", ms(6000), |_| !computer.server_runs())
        .await;
}

/// The first socket leads nowhere, as one does after a change of network.
struct FirstIsDeaf(AtomicUsize);

impl Sockets for FirstIsDeaf {
    fn open(&self, server: SocketAddr) -> MakingSocket {
        if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
            // The port for "discard", where nobody listens.
            return SystemSockets.open(([127, 0, 0, 1], 9).into());
        }
        SystemSockets.open(server)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn a_socket_that_stopped_working_is_replaced_by_itself() {
    let computer = Computer::with_tmux();
    let relay = Relay::start(computer.port, Line::default()).await;
    let app = App::start(
        relay.address,
        &computer.key,
        Predict::Slow,
        FirstIsDeaf(AtomicUsize::new(0)),
    );
    sleep(ms(3000)).await;
    assert!(matches!(app.client.state(), State::Connecting { .. }));
    app.wait_for("$").await;
    assert_eq!(app.client.state(), State::Open);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: a mosh-server in a container"]
async fn a_password_never_reaches_the_terminal() {
    let computer = Computer::with_tmux();
    let slow = Line {
        delay: 150,
        ..Line::default()
    };
    let (_relay, app) = begin(&computer, slow, Predict::Always).await;
    app.wait_for("$").await;
    for c in "read -s -p Password: x; echo; echo ${#x}".chars() {
        app.type_text(&c.to_string());
        sleep(ms(60)).await;
    }
    app.wait_for("${#x}").await;
    app.type_text("\r");
    for c in "qjvyqjvy".chars() {
        sleep(ms(110)).await;
        app.type_text(&c.to_string());
    }
    sleep(ms(1000)).await;
    app.type_text("\r");
    app.wait_for("\n8\n").await;
    let bytes = app.bytes.lock().unwrap().clone();
    assert!(
        !bytes.iter().any(|b| b"qjvy".contains(b)),
        "a letter of the password was shown"
    );
    app.agrees(&computer, "after a password").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker, and five minutes"]
async fn five_minutes_of_silence_end_nothing() {
    let computer = Computer::with_tmux();
    let (relay, app) = begin(
        &computer,
        Line {
            delay: 20,
            ..Line::default()
        },
        Predict::Slow,
    )
    .await;
    app.wait_for("$").await;
    app.type_text("clear; (sleep 100; echo from the background) &\r");
    sleep(ms(1000)).await;
    relay.cut.store(true, Ordering::Relaxed);
    let before = relay.from_client.load(Ordering::Relaxed);
    sleep(ms(10_000)).await;
    assert!(matches!(app.client.state(), State::Waiting { .. }));
    app.type_text("echo typed in the dark\r");
    sleep(ms(290_000)).await;
    let State::Waiting { since } = app.client.state() else {
        panic!("it waits")
    };
    let silent = since.elapsed().unwrap();
    assert!(silent > ms(295_000) && silent < ms(306_000), "{silent:?}");
    println!(
        "sent in five minutes of silence: {}",
        relay.from_client.load(Ordering::Relaxed) - before
    );
    relay.move_client(computer.port).await;
    relay.cut.store(false, Ordering::Relaxed);
    let back = Instant::now();
    app.client.network_changed();
    app.wait_for("\ntyped in the dark").await;
    println!("back after {:?}", back.elapsed());
    assert!(app.text().contains("from the background"));
    assert_eq!(app.client.state(), State::Open);
    app.agrees(&computer, "after five minutes").await;
}

//! `ferry connection`: the servers and services ferry signs in to.

use std::sync::Arc;

use ferry_config::Kind;
use ferry_ffi::{
    ConnectionDraft, ConnectionKind, ConnectionRecord, ConnectionReport, ConnectionSettings,
    ConnectionState, DriveSettings, ErrorKind, S3Settings, SmbSettings, SmbSignIn, SshFiles,
    SshSettings, SshSignIn, SshTerminal, WebDavSettings, ssh_files_code, ssh_fingerprint,
    ssh_host_key, ssh_read_key,
};
use serde::Serialize;

use crate::app::{App, ENV_CONNECTION_SECRET};
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::prompt::{self, Source};
use crate::{Command, action, out};

const ADD: &[Flag] = &[
    Flag::value("kind", "KIND", "smb, s3, webdav, drive or ssh"),
    Flag::value("host", "HOST", "smb, ssh: the server's name or address"),
    Flag::value(
        "away-host",
        "HOST",
        "smb, ssh: its address away from home, a Tailscale name for one",
    ),
    Flag::value(
        "port",
        "PORT",
        "smb, ssh: the port, when it is not 445 or 22",
    ),
    Flag::value(
        "share",
        "SHARE",
        "smb: one share only; without it, all the shares you can open",
    ),
    Flag::value("user", "USER", "smb, webdav, ssh: who to sign in as"),
    Flag::value("domain", "DOMAIN", "smb: the domain or workgroup"),
    Flag::switch("guest", "smb: sign in as a guest, with no password"),
    Flag::switch("anonymous", "smb: sign in as nobody at all"),
    Flag::value(
        "host-key",
        "SHA256",
        "ssh: the fingerprint of the computer's key, once you have checked it",
    ),
    Flag::value(
        "identity",
        "FILE",
        "ssh: sign in with this private key, not a password",
    ),
    Flag::value(
        "folder",
        "FOLDER",
        "ssh: where paths begin; the home folder without it, / for all",
    ),
    Flag::value(
        "terminal",
        "WAY",
        "ssh: what carries a terminal in the apps: automatic, mosh, tmux or plain",
    ),
    Flag::value("bucket", "BUCKET", "s3: the bucket"),
    Flag::value(
        "access-key",
        "ID",
        "s3: the access key ID (the secret key is asked for)",
    ),
    Flag::value("endpoint", "URL", "s3: the endpoint, for anything but AWS"),
    Flag::value("region", "REGION", "s3: the region"),
    Flag::value("prefix", "PREFIX", "s3: keep to keys under this prefix"),
    Flag::switch(
        "virtual-host",
        "s3: put the bucket in the host name, not the path",
    ),
    Flag::value("url", "URL", "webdav: the address of the folder"),
    Flag::value(
        "pin",
        "SHA256",
        "webdav: accept only the certificate with this fingerprint",
    ),
    Flag::value("account", "ID", "drive: the signed-in account to use"),
    Flag::value("root-folder", "ID", "drive: keep to this folder's ID"),
    Flag::switch("no-secret", "keep no password with it"),
    Flag::switch("no-test", "do not try the connection before saving it"),
];

const TRUST: &[Flag] = &[Flag::value(
    "host-key",
    "SHA256",
    "the fingerprint, once you have checked it",
)];

const FILES: &[Flag] = &[Flag::switch(
    "other-way",
    "the files may be reached in another way than before, which may show other folders",
)];

pub(crate) const COMMAND: Command = Command {
    name: "connection",
    summary: "add, list, test and remove connections",
    about: "A connection is how ferry reaches a server: where it is and who to sign in as.\n\
            Locations are folders on it.\n  \
            ferry connection add nas --kind smb --host nas.local --user me\n  \
            ferry connection add films --kind smb --host nas.local --share media --user me\n  \
            ferry connection add b2 --kind s3 --bucket photos --access-key 004a… \\\n      \
            --endpoint https://s3.us-west-004.backblazeb2.com --region us-west-004\n  \
            ferry connection add pi --kind ssh --host pi.local --user me\n\n\
            The password or secret key is asked for on the terminal, or read from\n\
            FERRY_CONNECTION_SECRET, or from standard input with --password-stdin. It goes\n\
            to the secret store and nowhere else: not the database, not a log.\n\n\
            An SMB connection is to all of a server's shares unless --share names one.\n\
            With all shares, 'ferry ls' at the top of a location on it lists the shares\n\
            you can open, and a path begins with a share: nas:media/films. With one\n\
            share, that share is the top: films:films. A sync's folder is always inside\n\
            a share. 'ferry connection shares' lists what the server offers.\n\n\
            A computer over SSH shows its key first. Without --host-key nothing is sent to\n\
            it and nothing saved: ferry says the key's fingerprint, and you give it back\n\
            when it is the right one. With --identity the key's passphrase, if it has one,\n\
            takes the password's place above.",
    actions: &[
        action!(
            "add",
            "<name> --kind <kind> …",
            "add a connection, trying it first",
            ADD,
            add
        ),
        action!("list", "", "list the connections", &[], list),
        action!("show", "<connection>", "show one connection", &[], show),
        action!(
            "test",
            "<connection>",
            "try a connection and say, step by step, what happened",
            &[],
            test
        ),
        action!(
            "shares",
            "<connection>",
            "list the shares an SMB server offers",
            &[],
            shares
        ),
        action!(
            "trust",
            "<connection>",
            "ssh: say the fingerprint of the computer's key, or with --host-key accept it",
            TRUST,
            trust
        ),
        action!(
            "files",
            "<connection>",
            "ssh: how its files are reached, or with --other-way accept another way than before",
            FILES,
            files
        ),
        action!(
            "remove",
            "<connection>",
            "remove a connection and its stored secret",
            &[],
            remove
        ),
    ],
};

const fn kind_name(kind: ConnectionKind) -> &'static str {
    match kind {
        ConnectionKind::Smb => "smb",
        ConnectionKind::S3 => "s3",
        ConnectionKind::GoogleDrive => "drive",
        ConnectionKind::WebDav => "webdav",
        ConnectionKind::Ssh => "ssh",
    }
}

const fn state_name(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Unknown => "not used yet",
        ConnectionState::Ok => "ok",
        ConnectionState::Unreachable => "unreachable",
        ConnectionState::NeedsSignIn => "needs sign-in",
    }
}

fn where_it_is(settings: &ConnectionSettings) -> String {
    match settings {
        ConnectionSettings::Smb { smb } => {
            let user = smb
                .user
                .as_deref()
                .map(|user| format!("{user}@"))
                .unwrap_or_default();
            if smb.share.trim().is_empty() {
                format!("smb://{user}{} (all shares)", smb.host)
            } else {
                format!("smb://{user}{}/{}", smb.host, smb.share)
            }
        }
        ConnectionSettings::S3 { s3 } => match &s3.endpoint {
            Some(endpoint) => format!("{}/{}", endpoint.trim_end_matches('/'), s3.bucket),
            None => format!("s3://{}", s3.bucket),
        },
        ConnectionSettings::WebDav { webdav } => webdav.url.clone(),
        ConnectionSettings::GoogleDrive { drive } => match &drive.root_folder_id {
            Some(folder) => format!("Google Drive, folder {folder}"),
            None => "Google Drive".to_owned(),
        },
        ConnectionSettings::Ssh { ssh } => format!("ssh://{}@{}:{}", ssh.user, ssh.host, ssh.port),
    }
}

/// The accepted key of a computer over SSH, as its fingerprint.
fn host_key_of(settings: &ConnectionSettings) -> Option<String> {
    match settings {
        ConnectionSettings::Ssh { ssh } => ssh_fingerprint(ssh.host_key.clone()?),
        _ => None,
    }
}

fn describe(connection: &ConnectionRecord) -> String {
    let mut text = format!(
        "connection  {} (#{})\nkind        {}\nwhere       {}\nstate       {}",
        connection.name,
        connection.id,
        kind_name(connection.kind),
        where_it_is(&connection.settings),
        state_name(connection.state),
    );
    if let Some(code) = &connection.state_code {
        text.push_str(&format!(" [{code}]"));
    }
    text.push('\n');
    text.push_str(&format!(
        "secret      {}\n",
        if connection.has_secret {
            "in the secret store"
        } else {
            "none"
        }
    ));
    if let Some(fingerprint) = host_key_of(&connection.settings) {
        text.push_str(&format!("its key     {fingerprint}\n"));
    }
    if let ConnectionSettings::Ssh { ssh } = &connection.settings {
        if let Some(way) = ssh.files {
            text.push_str(&format!("its files   {}\n", way_words(way)));
        }
        text.push_str(&format!(
            "terminal    {}\n",
            match ssh.terminal {
                SshTerminal::Automatic => "automatic",
                SshTerminal::Mosh => "mosh",
                SshTerminal::Tmux => "tmux",
                SshTerminal::Plain => "plain",
            }
        ));
    }
    if let Some(last) = connection.last_success_ms {
        text.push_str(&format!("last worked {} UTC\n", out::time(last)));
    }
    if !connection.backend_built {
        text.push_str("note        this build of ferry cannot open this kind of connection\n");
    }
    text
}

fn describe_report(report: &ConnectionReport) -> String {
    let mut text = String::new();
    for line in &report.lines {
        text.push_str(&format!(
            "{}  {:<14} {}\n",
            if line.ok { "ok  " } else { "FAIL" },
            line.label,
            line.value
        ));
    }
    if !report.shares.is_empty() {
        let names: Vec<&str> = report
            .shares
            .iter()
            .map(|share| share.name.as_str())
            .collect();
        text.push_str(&format!("shares: {}\n", names.join(", ")));
    }
    text.push_str(&format!("{} ({} ms)\n", report.summary, report.millis));
    text
}

fn settings_from(args: &Args) -> Result<(ConnectionSettings, bool), Failure> {
    let text = |name: &str| args.value(name).map(str::to_owned);
    let kind = args.required("kind")?;
    Ok(match kind {
        "smb" => {
            let sign_in = match (args.has("guest"), args.has("anonymous")) {
                (true, true) => {
                    return Err(Failure::usage(
                        "--guest and --anonymous cannot both be given",
                    ));
                }
                (true, false) => SmbSignIn::Guest,
                (false, true) => SmbSignIn::Anonymous,
                (false, false) => SmbSignIn::Account,
            };
            if sign_in == SmbSignIn::Account && !args.has("user") {
                return Err(Failure::usage(
                    "--user is needed, or --guest, or --anonymous",
                ));
            }
            let smb = SmbSettings {
                host: args.required("host")?.to_owned(),
                away_host: text("away-host"),
                port: args.number::<u16>("port")?.unwrap_or(445),
                // No share: all of the server's (SPEC §8.11).
                share: text("share").unwrap_or_default(),
                user: text("user"),
                domain: text("domain"),
                sign_in,
            };
            (
                ConnectionSettings::Smb { smb },
                sign_in == SmbSignIn::Account,
            )
        }
        "s3" => {
            let s3 = S3Settings {
                endpoint: text("endpoint"),
                region: text("region"),
                bucket: args.required("bucket")?.to_owned(),
                prefix: text("prefix"),
                access_key_id: args.required("access-key")?.to_owned(),
                virtual_host_style: args.has("virtual-host"),
            };
            (ConnectionSettings::S3 { s3 }, true)
        }
        "webdav" => {
            let webdav = WebDavSettings {
                url: args.required("url")?.to_owned(),
                user: text("user"),
                pinned_certificate: text("pin"),
            };
            let needs = webdav.user.is_some();
            (ConnectionSettings::WebDav { webdav }, needs)
        }
        "drive" => {
            let drive = DriveSettings {
                root_folder_id: text("root-folder"),
            };
            (ConnectionSettings::GoogleDrive { drive }, false)
        }
        "ssh" => {
            let ssh = SshSettings {
                host: args.required("host")?.to_owned(),
                away_host: text("away-host"),
                port: args.number::<u16>("port")?.unwrap_or(22),
                user: args.required("user")?.to_owned(),
                sign_in: if args.has("identity") {
                    SshSignIn::Key
                } else {
                    SshSignIn::Password
                },
                public_key: None,
                host_key: None,
                folder: text("folder"),
                terminal: match args.value("terminal") {
                    None | Some("automatic") => SshTerminal::Automatic,
                    Some("mosh") => SshTerminal::Mosh,
                    Some("tmux") => SshTerminal::Tmux,
                    Some("plain") => SshTerminal::Plain,
                    Some(other) => {
                        return Err(Failure::usage(format!(
                            "--terminal {other}: automatic, mosh, tmux or plain"
                        )));
                    }
                },
                files: None,
            };
            // The key it signs in with is read from its file.
            let needs = ssh.sign_in == SshSignIn::Password;
            (ConnectionSettings::Ssh { ssh }, needs)
        }
        other => {
            return Err(Failure::usage(format!(
                "--kind {other}: smb, s3, webdav, drive or ssh"
            )));
        }
    })
}

/// Puts the computer's key into the settings when its fingerprint is the one
/// the person gave.
async fn accept_host_key(ssh: &mut SshSettings, given: Option<&str>) -> Result<(), Failure> {
    let shown = ssh_host_key(ssh.host.clone(), ssh.port).await?;
    let fingerprint = &shown.fingerprint;
    match given {
        Some(given) if given == fingerprint => {
            ssh.host_key = Some(shown.key);
            Ok(())
        }
        Some(_) => Err(Failure::new(
            ErrorKind::Auth,
            "store.ssh.host-key.changed",
            format!(
                "{} has another key than the one given: {} {fingerprint}",
                ssh.host, shown.kind
            ),
        )),
        None => Err(Failure::new(
            ErrorKind::Auth,
            "store.ssh.host-key.unknown",
            format!(
                "{} shows the key {} {fingerprint}. If that is the right computer, add it \
                 with --host-key {fingerprint}",
                ssh.host, shown.kind
            ),
        )),
    }
}

/// Reads the private key a person names, asking for its passphrase when it
/// has one.
pub(crate) fn read_identity(app: &App, file: &str) -> Result<ferry_ffi::SshKey, Failure> {
    let text = std::fs::read_to_string(app.at(file)?)
        .map_err(|error| Failure::usage(format!("--identity {file}: {error}")))?;
    let text = zeroize::Zeroizing::new(text);
    match ssh_read_key(text.as_str().to_owned(), None) {
        Err(error) if error.detail().code == "connection.ssh.key.passphrase" => {
            let passphrase = prompt::secret(
                app,
                Source {
                    env: ENV_CONNECTION_SECRET,
                    question: &format!("Passphrase of {file}"),
                    confirm: false,
                },
            )?;
            Ok(ssh_read_key(
                text.as_str().to_owned(),
                Some(passphrase.as_str().to_owned()),
            )?)
        }
        read => Ok(read?),
    }
}

async fn add(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<name>")?;
    args.done()?;
    let (mut settings, wants_secret) = settings_from(&args)?;
    app.is_free(Kind::Connection, &name).await?;
    let written = ferry_config::Connection {
        settings: settings.clone(),
        account: None,
    };
    if let Some(secret) = written.secret_within() {
        return Err(Failure::usage(format!(
            "the settings hold {secret}: leave it out, and give it when you are asked"
        )));
    }
    let mut identity = None;
    if let ConnectionSettings::Ssh { ssh } = &mut settings {
        accept_host_key(ssh, args.value("host-key")).await?;
        if let Some(file) = args.value("identity") {
            let key = read_identity(&app, file)?;
            ssh.public_key = Some(key.public_key);
            identity = Some(key.private_key);
        }
    }
    let secret = if identity.is_some() {
        identity
    } else if wants_secret && !args.has("no-secret") {
        let secret = prompt::secret(
            &app,
            Source {
                env: ENV_CONNECTION_SECRET,
                question: &format!("Password or secret key for \"{name}\""),
                confirm: false,
            },
        )?;
        Some(secret.as_str().to_owned())
    } else {
        None
    };
    let draft = ConnectionDraft {
        name,
        settings,
        secret,
        account_id: args.number::<i64>("account")?,
    };
    let core = app.core().await?;
    if !args.has("no-test") {
        let report = app
            .ended(core.test_connection_draft(draft.clone())?)
            .await?;
        if !report.ok {
            app.out.note(describe_report(&report).trim_end());
            app.out.note("not saved: --no-test saves it anyway");
            return Err(match report.failure {
                Some(error) => error.into(),
                None => Failure::usage(report.summary),
            });
        }
    }
    let change = app.changes_setup().await?;
    let added = core.add_connection(draft).await?;
    app.record(change).await?;
    app.out
        .result(&added, |added| format!("added\n{}", describe(added)));
    Ok(())
}

/// What `files` prints.
#[derive(Serialize)]
struct Files {
    connection: String,
    /// `sftp`, `sftp-program` or `commands`.
    way: String,
    /// The way is another one than before, and somebody has said so.
    changed: bool,
}

const fn way_words(way: SshFiles) -> &'static str {
    match way {
        SshFiles::Sftp => "over SFTP",
        SshFiles::SftpProgram => "over SFTP, which Ferry starts on the computer",
        SshFiles::Commands => "with the computer's own commands, as it has no SFTP",
        SshFiles::Unknown => "in a way that this version of Ferry does not know",
    }
}

/// How the files of a computer over SSH are reached. When that is no longer
/// the way it was, the same path may be another folder (SPEC §8.12), so a
/// person says yes to it here, and no run ever does.
async fn files(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let connection = app.connection(&args.next("<connection>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let before = match &connection.settings {
        ConnectionSettings::Ssh { ssh } => ssh.files,
        _ => {
            return Err(Failure::usage(format!(
                "\"{}\" is not a computer over SSH",
                connection.name
            )));
        }
    };
    let way = if args.has("other-way") {
        let way = core.accept_ssh_files(connection.id).await?;
        // What is known of the connection is from before. Trying it says
        // how it is now; whether that works is another matter.
        let _ = app.ended(core.test_connection(connection.id).await?).await;
        way
    } else {
        core.ssh_files(connection.id).await?
    };
    let is_sftp = |way| matches!(way, Some(SshFiles::Sftp | SshFiles::SftpProgram));
    let now = Some(way);
    let files = Files {
        connection: connection.name,
        way: ssh_files_code(way),
        changed: args.has("other-way") && is_sftp(before) != is_sftp(now),
    };
    app.out.result(&files, |files| {
        let mut text = format!(
            "{}: its files are reached {}",
            files.connection,
            way_words(way)
        );
        if files.changed {
            text.push_str(
                "\nSyncs there start again with a first run, which deletes nothing. 'ferry \
                 status' says when one waits for you.",
            );
        }
        text
    });
    Ok(())
}

/// Writes down the key of a computer over SSH whose settings came from a
/// setup file without one.
async fn trust(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let connection = app.connection(&args.next("<connection>")?).await?;
    args.done()?;
    let mut settings = connection.settings.clone();
    let ConnectionSettings::Ssh { ssh } = &mut settings else {
        return Err(Failure::usage(format!(
            "\"{}\" is not a computer over SSH",
            connection.name
        )));
    };
    accept_host_key(ssh, args.value("host-key")).await?;
    let core = app.core().await?;
    let change = app.changes_setup().await?;
    let draft = ConnectionDraft {
        name: connection.name.clone(),
        settings,
        secret: None,
        account_id: connection.account_id,
    };
    let updated = core.update_connection(connection.id, draft).await?;
    app.record(change).await?;
    app.out.result(&updated, describe);
    Ok(())
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let connections = core.connections().await?;
    app.out.result(&connections, |connections| {
        if connections.is_empty() {
            return "no connections yet: 'ferry help connection'".to_owned();
        }
        let rows: Vec<Vec<String>> = connections
            .iter()
            .map(|connection| {
                vec![
                    connection.id.to_string(),
                    connection.name.clone(),
                    kind_name(connection.kind).to_owned(),
                    state_name(connection.state).to_owned(),
                    where_it_is(&connection.settings),
                ]
            })
            .collect();
        out::table(&["ID>", "NAME", "KIND", "STATE", "WHERE"], &rows)
    });
    Ok(())
}

async fn show(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let connection = app.connection(&args.next("<connection>")?).await?;
    args.done()?;
    app.out.result(&connection, describe);
    Ok(())
}

async fn test(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let connection = app.connection(&args.next("<connection>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let report = app
        .ended(core.test_connection(connection.id).await?)
        .await?;
    app.out.result(&report, describe_report);
    // The report is the result either way; the status says which it was.
    match (report.ok, report.failure) {
        (true, _) => Ok(()),
        (false, Some(error)) => Err(Failure::Quiet(crate::fail::exit_for(error.kind()))),
        (false, None) => Err(Failure::Quiet(1)),
    }
}

async fn shares(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let connection = app.connection(&args.next("<connection>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let shares = core.connection_shares(connection.id).await?;
    app.out.result(&shares, |shares| {
        let rows: Vec<Vec<String>> = shares
            .iter()
            .map(|share| vec![share.name.clone(), share.comment.clone()])
            .collect();
        out::table(&["SHARE", "COMMENT"], &rows)
    });
    Ok(())
}

async fn remove(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<connection>")?;
    args.done()?;
    if app.removes_waiting(Kind::Connection, &name).await? {
        return Ok(());
    }
    let connection = app.connection(&name).await?;
    let core = app.core().await?;
    let change = app.changes_setup().await?;
    change.may_remove(Kind::Connection, &connection.name)?;
    core.remove_connection(connection.id).await?;
    app.record(change).await?;
    app.out.result(&connection, |connection| {
        format!("removed \"{}\" and its stored secret", connection.name)
    });
    Ok(())
}

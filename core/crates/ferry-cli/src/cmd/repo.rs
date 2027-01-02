//! `ferry repo`: git repositories (SPEC §11).

use std::sync::Arc;

use ferry_ffi::{
    CompareStatus, DiffLineKind, ErrorKind, Event, EventListener, RepoChangeKind, RepoCloneRequest,
    RepoCloneRun, RepoDiffHunk, RepoDiffScope, RepoHistoryRequest, RepoPhase, RepoProgress,
    RepoPullMode, RepoRecord, RepoRun, RepoRunKind, RepoRunReport, RepoRunResult, RepoSettings,
    RepoSignIn, SyncTrigger,
};
use serde::Serialize;

use ferry_config::{Kind, Place};

use crate::app::{App, ENV_ACCOUNT_TOKEN};
use crate::args::{Args, Flag};
use crate::fail::{EXIT_SYNC_ISSUES, Failure};
use crate::out::{self, Out};
use crate::prompt;
use crate::{Command, action};

const SIGN_IN: [Flag; 2] = [
    Flag::value(
        "account",
        "ACCOUNT",
        "sign in with a GitHub account, by its name or number",
    ),
    Flag::value(
        "user",
        "NAME",
        "sign in with this user name and a token (see below)",
    ),
];

const CLONE: &[Flag] = &[
    SIGN_IN[0],
    SIGN_IN[1],
    Flag::value(
        "into",
        "FOLDER",
        "the folder to put it in, as ~/folder or LOCATION[:PATH]; without it, Ferry's own Repositories",
    ),
    Flag::value("name", "NAME", "what to call its folder"),
    Flag::value("branch", "BRANCH", "check this branch out"),
    Flag::value("depth", "N", "fetch only the last N commits of each branch"),
    PIN,
    Flag::value(
        "restored",
        "NAME",
        "one that came with 'ferry config import', with its address and sign-in; no <url> then",
    ),
];

const PIN: Flag = Flag::value(
    "pin",
    "SHA256",
    "trust the server's own certificate with this fingerprint",
);

const SET: &[Flag] = &[
    SIGN_IN[0],
    SIGN_IN[1],
    Flag::switch("signed-out", "use no sign-in"),
    PIN,
    Flag::switch("no-pin", "trust only certificates the device trusts"),
    Flag::value("url", "URL", "the address it syncs with"),
    Flag::value("name", "NAME", "what to call it"),
    Flag::value(
        "when",
        "WHEN",
        "sync by itself, as in the setup file: 'change after 30 seconds, every hour', '02:00', 'by hand'",
    ),
    Flag::value(
        "author",
        "NAME",
        "commit under this name; empty for the default",
    ),
    Flag::value(
        "email",
        "ADDRESS",
        "commit with this address; empty for the default",
    ),
    Flag::value(
        "commit-message",
        "TEXT",
        "the Sync button's message: {device}, {count}, {date}, {branch}; empty for the default",
    ),
];

const COMMIT: &[Flag] = &[Flag::value("message", "TEXT", "what was done").short('m')];
const SYNC: &[Flag] = &[Flag::value("message", "TEXT", "the commit's message").short('m')];
const PULL: &[Flag] = &[Flag::switch(
    "rebase",
    "put your own commits after the server's; without it only what needs no rebase",
)];
const BRANCH: &[Flag] = &[
    Flag::value("from", "BRANCH", "begin where this branch or commit is"),
    Flag::switch("no-switch", "stay on the branch that is checked out"),
];
const AWAY: &[Flag] = &[Flag::value("name", "BRANCH", "the new branch's name")];
const DEEPEN: &[Flag] = &[Flag::value(
    "by",
    "N",
    "this many more commits; without it all of them",
)];
const LOG: &[Flag] = &[
    Flag::value("branch", "BRANCH", "of this branch or commit"),
    Flag::value(
        "path",
        "PATH",
        "only commits that changed this file or folder",
    ),
    Flag::value("after", "COMMIT", "go on after this one"),
    Flag::value("limit", "N", "at most this many (50)"),
];
const DIFF: &[Flag] = &[
    Flag::value("commit", "COMMIT", "what this commit did"),
    Flag::switch("staged", "only what is staged"),
    Flag::switch("unstaged", "only what is not staged"),
];
const DISCARD: &[Flag] = &[Flag::switch("yes", "do it; without this it is only shown")];

pub(crate) const COMMAND: Command = Command {
    name: "repo",
    summary: "git repositories: clone, sync, commit, branches, history",
    about: "'sync' is the Sync button: commit what changed, fetch, put your commits after\n\
            the server's if they do not touch the same files' lines, push. It never\n\
            overwrites the server's history. On a conflict nothing is changed and nothing\n\
            pushed, and the exit status is that of a sync that needs a look;\n\
            'push-to-new-branch' is the way out.\n\n\
            With the daemon running it does that by itself: 'repo set NAME --when\n\
            \"change after 30 seconds, every 15 minutes\"'.\n\n\
            With --user, the token is read from FERRY_ACCOUNT_TOKEN, from standard input\n\
            with --password-stdin, or asked for. It is kept in the secret store, never in\n\
            the repository.",
    actions: &[
        action!("list", "", "list the repositories", &[], list),
        action!(
            "clone",
            "<url>|--restored <name>",
            "make a working copy",
            CLONE,
            clone
        ),
        action!(
            "find",
            "<location>[:<path>]",
            "look for working copies in a folder",
            &[],
            find
        ),
        action!(
            "add",
            "<~/folder|location:path>",
            "look after a working copy that is there already",
            &SIGN_IN,
            add
        ),
        action!("set", "<repo>", "change settings and the sign-in", SET, set),
        action!(
            "remove",
            "<repo>",
            "stop looking after it; no file is touched",
            &[],
            remove
        ),
        action!(
            "status",
            "<repo>",
            "the branch and what changed",
            &[],
            status
        ),
        action!("sync", "<repo>", "commit, fetch, rebase, push", SYNC, sync),
        action!("fetch", "<repo>", "learn what the server has", &[], fetch),
        action!(
            "pull",
            "<repo>",
            "bring in the server's commits",
            PULL,
            pull
        ),
        action!("push", "<repo>", "send commits; never forced", &[], push),
        action!(
            "push-to-new-branch",
            "<repo>",
            "put your commits on a new branch and go back to the server's state",
            AWAY,
            away
        ),
        action!("deepen", "<repo>", "fetch older commits", DEEPEN, deepen),
        action!(
            "stage",
            "<repo> [<path>…]",
            "stage files, or everything",
            &[],
            stage
        ),
        action!(
            "unstage",
            "<repo> [<path>…]",
            "unstage files, or everything",
            &[],
            unstage
        ),
        action!(
            "commit",
            "<repo> -m <text>",
            "commit what is staged",
            COMMIT,
            commit
        ),
        action!(
            "discard",
            "<repo> <path>…",
            "show what would be lost, and with --yes put files back",
            DISCARD,
            discard
        ),
        action!(
            "discarded",
            "<repo>",
            "what can be brought back",
            &[],
            discarded
        ),
        action!(
            "restore",
            "<repo> <id>",
            "bring back what was discarded",
            &[],
            restore
        ),
        action!("branches", "<repo>", "list the branches", &[], branches),
        action!(
            "branch",
            "<repo> <name>",
            "make a branch and switch to it",
            BRANCH,
            branch
        ),
        action!(
            "switch",
            "<repo> <branch>",
            "switch to a branch",
            &[],
            switch
        ),
        action!("log", "<repo>", "the commits, newest first", LOG, log),
        action!("diff", "<repo> [<path>]", "what changed", DIFF, diff),
    ],
};

impl App {
    /// The repository called `text`: its name, or its number.
    pub(crate) async fn repo(&self, text: &str) -> Result<RepoRecord, Failure> {
        let all = self.core().await?.repos().await?;
        crate::app::pick("repository", text, all, |r| (r.id, r.name.as_str()))
    }

    /// A GitHub account, by name, login or number.
    pub(crate) async fn github_account(&self, text: Option<&str>) -> Result<i64, Failure> {
        let mut all = self.core().await?.accounts().await?;
        all.retain(|account| account.kind == ferry_ffi::AccountKind::GitHub);
        if text.is_none()
            && let [only] = all.as_slice()
        {
            return Ok(only.id);
        }
        let Some(text) = text else {
            return Err(Failure::usage(if all.is_empty() {
                "there is no GitHub account yet: 'ferry github login'"
            } else {
                "there are several GitHub accounts: name one with --account"
            }));
        };
        if let Some(found) = all.iter().find(|a| a.login.as_deref() == Some(text)) {
            return Ok(found.id);
        }
        crate::app::pick("account", text, all, |a| (a.id, a.display_name.as_str())).map(|a| a.id)
    }
}

/// A token for a repository or for GitHub, never from an argument.
pub(crate) fn token(app: &App) -> Result<String, Failure> {
    let token = prompt::secret(
        app,
        prompt::Source {
            env: ENV_ACCOUNT_TOKEN,
            question: "Token",
            confirm: false,
        },
    )?;
    Ok(token.as_str().to_owned())
}

async fn sign_in(app: &App, args: &Args) -> Result<Option<RepoSignIn>, Failure> {
    match (args.value("account"), args.value("user")) {
        (Some(_), Some(_)) => Err(Failure::usage("give --account or --user, not both")),
        (Some(account), None) => Ok(Some(RepoSignIn::Account {
            account_id: app.github_account(Some(account)).await?,
        })),
        (None, Some(user)) => Ok(Some(RepoSignIn::Token {
            user_name: user.to_owned(),
            token: token(app)?,
        })),
        (None, None) => Ok(None),
    }
}

/// The repository named first on the line, with nothing after it.
async fn only_repo(app: &App, args: &mut Args) -> Result<RepoRecord, Failure> {
    let text = args.next("<repo>")?;
    args.done()?;
    app.repo(&text).await
}

struct Watch {
    out: Out,
    job: u64,
}

fn phase(progress: &RepoProgress) -> String {
    let what = match progress.phase {
        RepoPhase::Waiting => "waiting for another run",
        RepoPhase::Connecting => "connecting",
        RepoPhase::Receiving => "receiving",
        RepoPhase::Resolving => "putting together",
        RepoPhase::Committing => "committing",
        RepoPhase::Rebasing => "moving your commits",
        RepoPhase::WritingFiles => "writing files",
        RepoPhase::Sending => "sending",
    };
    let mut text = what.to_owned();
    if progress.total > 0 {
        text.push_str(&format!("  {}/{}", progress.done, progress.total));
    }
    if progress.bytes > 0 {
        text.push_str(&format!("  {}", out::size(progress.bytes)));
    }
    text
}

impl EventListener for Watch {
    fn on_event(&self, event: Event) {
        if let Event::RepoProgress { job, progress, .. } = event
            && job == self.job
        {
            self.out.progress(&phase(&progress));
        }
    }
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let mut repos = Vec::new();
    for repo in core.repos().await? {
        let when = core.repo_when(repo.id)?;
        let when = if when.is_empty() {
            vec![SyncTrigger::Manual]
        } else {
            when
        };
        repos.push(Listed {
            repo,
            when: ferry_config::words_of(&when),
        });
    }
    app.out.result(&repos, |repos| {
        if repos.is_empty() {
            return "no repositories".to_owned();
        }
        let rows: Vec<Vec<String>> = repos
            .iter()
            .map(|Listed { repo, when }| {
                vec![
                    repo.id.to_string(),
                    repo.name.clone(),
                    repo.branch.clone(),
                    match (&repo.attention, repo.last_sync_ms) {
                        (Some(code), _) => format!("needs a look: {}", words(code)),
                        (None, Some(at)) => format!("synced {}", out::time(at)),
                        (None, None) => "never synced".to_owned(),
                    },
                    when.join(", "),
                    repo.remote_url.clone().unwrap_or_default(),
                    repo.path.clone(),
                ]
            })
            .collect();
        out::table(
            &[
                "ID>", "NAME", "BRANCH", "STATE", "SYNCS", "ADDRESS", "FOLDER",
            ],
            &rows,
        )
    });
    Ok(())
}

/// A folder for a repository: one of this computer by its path, or
/// `<location>[:<path>]`.
async fn place_of(app: &App, text: &str, create: bool) -> Result<(i64, String), Failure> {
    if app.folder_here(text)?.is_some()
        && let Some(location) = super::sync::folder_side(app, text, create).await?
    {
        return Ok((location.id, String::new()));
    }
    let place = app.address(text).await?;
    Ok((place.location.id, place.path))
}

/// Clones a repository that came with a backup: where its setup file had it,
/// or where the command says.
async fn clone_restored(app: Arc<App>, args: Args, name: &str) -> Result<(), Failure> {
    let core = app.core().await?;
    args.done()?;
    let refused = ["account", "user", "name", "branch", "depth", "pin"];
    if let Some(flag) = refused.iter().find(|flag| args.has(flag)) {
        return Err(Failure::usage(format!(
            "--{flag} does not go with --restored: it has its own"
        )));
    }
    let all = core.restored_repositories().await?;
    let Some(repository) = all.into_iter().find(|repository| repository.name == name) else {
        return Err(Failure::new(
            ErrorKind::NotFound,
            "backup.repository.unknown",
            format!("no repository called \"{name}\" came with a backup and waits to be cloned"),
        ));
    };
    let setup = app.setup.used().unwrap_or_default();
    let in_file = setup.repositories.values().find_map(|entry| {
        let Place::Here(path) = &entry.folder else {
            return None;
        };
        let path = std::path::Path::new(path);
        (path.file_name()? == repository.name.as_str())
            .then(|| path.parent()?.to_str().map(str::to_owned))
            .flatten()
    });
    let (location_id, parent_path) = match args.value("into").or(in_file.as_deref()) {
        Some(into) => {
            let (location_id, path) = place_of(&app, into, true).await?;
            (Some(location_id), path)
        }
        None => (None, String::new()),
    };
    let run = core.clone_restored_repository(repository.id, location_id, parent_path)?;
    let repo = cloned(&app, run).await?;
    // An entry of the setup file that waited for it says what it is called
    // and when it syncs.
    app.setup.apply(&core, &[]).await?;
    finish_clone(&app, repo).await
}

async fn cloned(app: &App, run: Arc<RepoCloneRun>) -> Result<RepoRecord, Failure> {
    let core = app.core().await?;
    let watching = core.subscribe(Arc::new(Watch {
        out: app.out.clone(),
        job: run.id(),
    }))?;
    let repo = app.ended(run).await;
    watching.cancel();
    app.out.progress_done();
    Ok(repo?)
}

async fn finish_clone(app: &App, repo: RepoRecord) -> Result<(), Failure> {
    let repo = write_down(app, repo).await?;
    app.out.result(&repo, |repo| {
        format!("cloned \"{}\" (#{}) into {}", repo.name, repo.id, repo.path)
    });
    Ok(())
}

async fn clone(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    if let Some(name) = args.value("restored").map(str::to_owned) {
        return clone_restored(app, args, &name).await;
    }
    let url = args.next("<url>")?;
    args.done()?;
    let (location_id, parent_path) = match args.value("into") {
        Some(into) => {
            let (location_id, path) = place_of(&app, into, true).await?;
            (Some(location_id), path)
        }
        None => (None, String::new()),
    };
    let request = RepoCloneRequest {
        url,
        sign_in: sign_in(&app, &args).await?.unwrap_or(RepoSignIn::None),
        name: args.value("name").map(str::to_owned),
        location_id,
        parent_path,
        branch: args.value("branch").map(str::to_owned),
        depth: args.number("depth")?,
        pinned_certificate: args.value("pin").map(str::to_owned),
    };
    let run = app.core().await?.clone_repo(request)?;
    let repo = cloned(&app, run).await?;
    finish_clone(&app, repo).await
}

async fn find(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let place = args.next("<location>")?;
    args.done()?;
    let place = app.address(&place).await?;
    let core = app.core().await?;
    let found = core.find_repos(place.location.id, place.path).await?;
    app.out.result(&found, |found| {
        if found.is_empty() {
            return "no working copies there".to_owned();
        }
        let rows: Vec<Vec<String>> = found
            .iter()
            .map(|repo| {
                vec![
                    repo.path.clone(),
                    repo.branch.clone().unwrap_or_default(),
                    match (&repo.repo_id, &repo.blocked) {
                        (Some(id), _) => format!("added (#{id})"),
                        (None, Some(code)) => format!("cannot be added: {}", words(code)),
                        (None, None) => "not added".to_owned(),
                    },
                    repo.remote_url.clone().unwrap_or_default(),
                ]
            })
            .collect();
        out::table(&["PATH", "BRANCH", "STATE", "ADDRESS"], &rows)
    });
    Ok(())
}

async fn add(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let place = args.next("<location>:<path>")?;
    args.done()?;
    let (location_id, path) = place_of(&app, &place, false).await?;
    let sign_in = sign_in(&app, &args).await?.unwrap_or(RepoSignIn::None);
    let core = app.core().await?;
    let repo = core.add_repo(location_id, path, sign_in).await?;
    let repo = name_after_folder(&app, repo).await?;
    let repo = write_down(&app, repo).await?;
    app.out.result(&repo, |repo| {
        format!(
            "added \"{0}\" (#{1})\nIt syncs when you say so. By itself: 'ferry repo set \"{0}\" \
             --when \"change after 30 seconds, every 15 minutes\"'",
            repo.name, repo.id
        )
    });
    Ok(())
}

/// The times at which a repository syncs, as the setup file writes them.
fn times(text: &str) -> Result<Vec<SyncTrigger>, Failure> {
    let line = ferry_config::line_typed(&format!("when={text}")).map_err(Failure::usage)?;
    let Some(ferry_config::Value::List(times)) = line.1 else {
        return Err(Failure::usage("--when needs a time, or 'by hand'"));
    };
    times
        .iter()
        .map(|time| ferry_config::trigger_of(time).map_err(Failure::usage))
        .collect()
}

/// A repository with the times at which it syncs by itself.
#[derive(Serialize)]
struct Listed {
    #[serde(flatten)]
    repo: RepoRecord,
    when: Vec<String>,
}

/// Writes a repository that is new into the setup file, under a name that
/// fits there. It syncs when somebody says so, until it is given a time.
async fn write_down(app: &App, repo: RepoRecord) -> Result<RepoRecord, Failure> {
    let core = app.core().await?;
    let change = app.changes_setup().await?;
    app.record(change).await?;
    Ok(core.repo(repo.id).await?)
}

/// Gives a repository that is called after its whole path its folder's name.
async fn name_after_folder(app: &App, repo: RepoRecord) -> Result<RepoRecord, Failure> {
    if !repo.name.starts_with(['/', '~']) {
        return Ok(repo);
    }
    let folder = std::path::Path::new(&repo.path).file_name();
    let folder = folder.map_or("repository".into(), |name| name.to_string_lossy());
    let core = app.core().await?;
    let settings = RepoSettings {
        name: folder.into_owned(),
        auto_sync: repo.auto_sync.clone(),
        author_name: repo.author_name.clone(),
        author_email: repo.author_email.clone(),
        commit_message: repo.commit_message.clone(),
    };
    Ok(core.update_repo(repo.id, settings).await?)
}

async fn set(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let mut repo = only_repo(&app, &mut args).await?;
    let core = app.core().await?;
    if args.has("pin") && args.has("no-pin") {
        return Err(Failure::usage("give --pin or --no-pin, not both"));
    }
    let when = args.value("when").map(times).transpose()?;
    if let Some(name) = args.value("name").filter(|name| *name != repo.name) {
        app.is_free(Kind::Repository, name).await?;
    }
    let sign_in = match sign_in(&app, &args).await? {
        Some(_) if args.has("signed-out") => {
            return Err(Failure::usage("--signed-out does not go with a sign-in"));
        }
        None if args.has("signed-out") => Some(RepoSignIn::None),
        given => given,
    };
    let change = app.changes_setup().await?;
    if when.is_some() {
        change.may_enable(Kind::Repository, &repo.name)?;
    }
    // Settings know one time only.
    let when = match when {
        Some(when) => when,
        None => core.repo_when(repo.id)?,
    };
    // The address first: another server drops the sign-in and the pin.
    if let Some(url) = args.value("url") {
        repo = core.set_repo_remote(repo.id, url.to_owned()).await?;
    }
    if args.has("pin") || args.has("no-pin") {
        let pin = args.value("pin").filter(|_| args.has("pin"));
        repo = core
            .set_repo_certificate(repo.id, pin.map(str::to_owned))
            .await?;
    }
    if let Some(sign_in) = sign_in {
        repo = core.set_repo_sign_in(repo.id, sign_in).await?;
    }
    let given = |name: &str, now: Option<String>| args.value(name).map(str::to_owned).or(now);
    let settings = RepoSettings {
        name: given("name", Some(repo.name.clone())).unwrap_or_default(),
        auto_sync: repo.auto_sync.clone(),
        author_name: given("author", repo.author_name.clone()),
        author_email: given("email", repo.author_email.clone()),
        commit_message: given("commit-message", repo.commit_message.clone()),
    };
    let repo = core.update_repo(repo.id, settings).await?;
    core.set_repo_when(repo.id, when)?;
    app.record(change).await?;
    app.out
        .result(&repo, |repo| format!("changed \"{}\"", repo.name));
    Ok(())
}

async fn remove(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let text = args.next("<repo>")?;
    args.done()?;
    let core = app.core().await?;
    let restored = core.restored_repositories().await?;
    let there = core.repos().await?.iter().any(|repo| repo.name == text);
    let restored = restored.into_iter().find(|one| !there && one.name == text);
    if let Some(repository) = &restored {
        core.forget_restored_repository(repository.id.clone())
            .await?;
    }
    if app.removes_waiting(Kind::Repository, &text).await? || restored.is_some() {
        return Ok(());
    }
    let repo = app.repo(&text).await?;
    let change = app.changes_setup().await?;
    app.core().await?.remove_repo(repo.id).await?;
    app.record(change).await?;
    app.out.result(&repo, |repo| {
        format!(
            "Ferry no longer looks after \"{}\"; its files are still in {}",
            repo.name, repo.path
        )
    });
    Ok(())
}

const fn letter(kind: RepoChangeKind) -> char {
    match kind {
        RepoChangeKind::Added => 'A',
        RepoChangeKind::Modified => 'M',
        RepoChangeKind::Deleted => 'D',
        RepoChangeKind::Renamed => 'R',
        RepoChangeKind::TypeChanged => 'T',
        RepoChangeKind::Conflicted => 'U',
    }
}

async fn status(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let core = app.core().await?;
    let status = core.repo_status(repo.id).await?;
    let changes = core.repo_changes(repo.id, 0, 1000).await?;
    let whole = serde_json::json!({ "repo": repo, "status": status, "changes": changes });
    app.out.result(&whole, |_| {
        let mut text = match &status.branch {
            Some(branch) => format!("on {branch}"),
            None => "on no branch".to_owned(),
        };
        match &status.upstream {
            Some(upstream) => text.push_str(&format!(
                ", {} ahead of and {} behind {upstream}",
                status.ahead, status.behind
            )),
            None => text.push_str(", not on the server yet"),
        }
        text.push('\n');
        if let Some(code) = &status.blocked {
            text.push_str(&format!("cannot be synced as it is: {}\n", words(code)));
        }
        if changes.total == 0 {
            text.push_str("nothing changed\n");
        }
        for change in &changes.changes {
            let mark = |kind: Option<RepoChangeKind>| kind.map_or(' ', letter);
            let marks = if change.untracked {
                "??".to_owned()
            } else {
                format!("{}{}", mark(change.staged), mark(change.unstaged))
            };
            let from = change
                .old_path
                .as_ref()
                .map(|old| format!("{old} -> "))
                .unwrap_or_default();
            text.push_str(&format!("{marks} {from}{}\n", change.path));
        }
        let shown = u32::try_from(changes.changes.len()).unwrap_or(u32::MAX);
        if shown < changes.total {
            text.push_str(&format!("and {} more\n", changes.total - shown));
        }
        text
    });
    Ok(())
}

/// A code's sentence, or the code itself.
fn words(code: &str) -> String {
    ferry_ffi::error_words(code.to_owned()).unwrap_or_else(|| code.to_owned())
}

fn commits(n: u32) -> String {
    format!("{n} commit{}", if n == 1 { "" } else { "s" })
}

fn told(report: &RepoRunReport) -> String {
    let mut text = String::new();
    if report.result == RepoRunResult::Conflict {
        text.push_str(&format!(
            "stopped, with nothing changed and nothing pushed: {}\n",
            words(report.conflict_reason.as_deref().unwrap_or("git.conflict"))
        ));
        for file in &report.conflict_files {
            text.push_str(&format!("  {file}\n"));
        }
        text.push_str(
            "'ferry repo push-to-new-branch' puts your commits on a branch of their own\n",
        );
        return text;
    }
    let mut parts = Vec::new();
    if report.committed.is_some() {
        parts.push(format!("committed {} files", report.committed_files));
    }
    if report.pulled > 0 {
        parts.push(format!(
            "{} {}",
            if report.kind == RepoRunKind::Fetch {
                "the server is ahead by"
            } else {
                "brought in"
            },
            commits(report.pulled)
        ));
    }
    if report.rebased {
        parts.push("put yours after them".to_owned());
    }
    if report.pushed > 0 {
        parts.push(format!("pushed {}", commits(report.pushed)));
    }
    if parts.is_empty() {
        parts.push(
            match report.result {
                RepoRunResult::UpToDate => "up to date",
                _ => "done",
            }
            .to_owned(),
        );
    }
    text.push_str(&format!("{} (on {})\n", parts.join(", "), report.branch));
    if let Some(url) = &report.web_url {
        text.push_str(&format!("{url}\n"));
    }
    if report.kind == RepoRunKind::PushToNewBranch && report.can_open_pull_request {
        text.push_str("'ferry pr open' asks for it to be taken in\n");
    }
    text
}

async fn finish(app: &App, run: Arc<RepoRun>) -> Result<(), Failure> {
    let core = app.core().await?;
    let watching = core.subscribe(Arc::new(Watch {
        out: app.out.clone(),
        job: run.id(),
    }))?;
    let report = app.ended(run).await;
    watching.cancel();
    app.out.progress_done();
    let report = report?;
    app.out.result(&report, told);
    if report.result == RepoRunResult::Conflict {
        return Err(Failure::Quiet(EXIT_SYNC_ISSUES));
    }
    Ok(())
}

async fn sync(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let message = args.value("message").map(str::to_owned);
    let run = app.core().await?.repo_sync(repo.id, message)?;
    finish(&app, run).await
}

async fn fetch(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let run = app.core().await?.repo_fetch(repo.id)?;
    finish(&app, run).await
}

async fn pull(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let mode = if args.has("rebase") {
        RepoPullMode::Rebase
    } else {
        RepoPullMode::FastForward
    };
    let run = app.core().await?.repo_pull(repo.id, mode)?;
    finish(&app, run).await
}

async fn push(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let run = app.core().await?.repo_push(repo.id)?;
    finish(&app, run).await
}

async fn away(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let name = args.value("name").map(str::to_owned);
    let run = app.core().await?.repo_push_to_new_branch(repo.id, name)?;
    finish(&app, run).await
}

async fn deepen(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let run = app.core().await?.repo_deepen(repo.id, args.number("by")?)?;
    finish(&app, run).await
}

async fn stage(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let core = app.core().await?;
    core.repo_stage(repo.id, args.rest()).await?;
    let status = core.repo_status(repo.id).await?;
    app.out
        .result(&status, |status| format!("{} staged", status.staged));
    Ok(())
}

async fn unstage(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let core = app.core().await?;
    core.repo_unstage(repo.id, args.rest()).await?;
    let status = core.repo_status(repo.id).await?;
    app.out
        .result(&status, |status| format!("{} staged", status.staged));
    Ok(())
}

async fn commit(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let message = args.required("message")?.to_owned();
    let commit = app.core().await?.repo_commit(repo.id, message).await?;
    app.out.result(&commit, |commit| {
        format!("{}  {}", short(&commit.id), commit.summary)
    });
    Ok(())
}

async fn discard(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let paths = args.rest();
    let core = app.core().await?;
    if !args.has("yes") {
        let preview = core.repo_discard_preview(repo.id, paths).await?;
        app.out.result(&preview, |preview| {
            let mut text = String::new();
            for (what, files) in [
                ("edits lost", &preview.changed),
                ("removed", &preview.new_files),
                ("comes back", &preview.restored),
            ] {
                for file in files {
                    text.push_str(&format!("{what:<11} {file}\n"));
                }
            }
            if text.is_empty() {
                return "nothing to discard".to_owned();
            }
            text.push_str(&format!(
                "nothing was done: --yes does it, and 'ferry repo restore' brings it back for {} days\n",
                preview.kept_days
            ));
            text
        });
        return Ok(());
    }
    let kept = core.repo_discard(repo.id, paths).await?;
    app.out.result(&kept, |kept| match kept {
        Some(kept) => format!("discarded; 'ferry repo restore' {} brings it back", kept.id),
        None => "done; nothing was lost".to_owned(),
    });
    Ok(())
}

async fn discarded(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let kept = app.core().await?.repo_discarded(repo.id).await?;
    app.out.result(&kept, |kept| {
        if kept.is_empty() {
            return "nothing is kept".to_owned();
        }
        let rows: Vec<Vec<String>> = kept
            .iter()
            .map(|kept| {
                vec![
                    kept.id.clone(),
                    out::time(kept.discarded_ms),
                    kept.files.join(", "),
                ]
            })
            .collect();
        out::table(&["ID", "WHEN", "FILES"], &rows)
    });
    Ok(())
}

async fn restore(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let id = args.next("<id>")?;
    args.done()?;
    let files = app
        .core()
        .await?
        .repo_restore_discarded(repo.id, id)
        .await?;
    app.out.result(&files, |files| {
        files
            .iter()
            .map(|file| format!("brought back {file}\n"))
            .collect()
    });
    Ok(())
}

async fn branches(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let page = app.core().await?.repo_branches(repo.id, 0, 500).await?;
    app.out.result(&page, |page| {
        let rows: Vec<Vec<String>> = page
            .branches
            .iter()
            .map(|branch| {
                vec![
                    if branch.is_current { "*" } else { "" }.to_owned(),
                    branch.name.clone(),
                    match (&branch.upstream, branch.is_remote) {
                        (_, true) => "only on the server".to_owned(),
                        (Some(_), _) => format!("{} ahead, {} behind", branch.ahead, branch.behind),
                        (None, _) => "only here".to_owned(),
                    },
                    out::time(branch.committed_ms),
                    branch.summary.clone(),
                ]
            })
            .collect();
        out::table(&["", "NAME", "STATE", "LAST COMMIT", ""], &rows)
    });
    Ok(())
}

async fn branch(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let name = args.next("<name>")?;
    args.done()?;
    let from = args.value("from").map(str::to_owned);
    let core = app.core().await?;
    core.repo_create_branch(repo.id, name.clone(), from, !args.has("no-switch"))
        .await?;
    app.out.result(&name, |name| format!("made {name}"));
    Ok(())
}

async fn switch(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let name = args.next("<branch>")?;
    args.done()?;
    app.core()
        .await?
        .repo_switch_branch(repo.id, name.clone())
        .await?;
    app.out.result(&name, |name| format!("on {name}"));
    Ok(())
}

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

async fn log(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = only_repo(&app, &mut args).await?;
    let request = RepoHistoryRequest {
        start: args.value("branch").map(str::to_owned),
        path: args.value("path").map(str::to_owned),
        after: args.value("after").map(str::to_owned),
        limit: args.number("limit")?.unwrap_or(50),
    };
    let page = app.core().await?.repo_history(repo.id, request).await?;
    app.out.result(&page, |page| {
        let mut text = String::new();
        for commit in &page.commits {
            text.push_str(&format!(
                "{}  {}  {}{}  {}\n",
                short(&commit.id),
                out::time(commit.committed_ms),
                commit.author_name,
                if commit.pushed { "" } else { " (not pushed)" },
                commit.summary
            ));
        }
        if let Some(next) = &page.next {
            text.push_str(&format!("older ones: --after {}\n", short(next)));
        } else if page.cut_off {
            text.push_str("older ones are only on the server: 'ferry repo deepen'\n");
        }
        text
    });
    Ok(())
}

/// A diff as `diff -u` writes one.
pub(crate) fn hunks(hunks: &[RepoDiffHunk]) -> String {
    let mut text = String::new();
    for hunk in hunks {
        text.push_str(&format!(
            "@@ -{},{} +{},{} @@ {}",
            hunk.left_start,
            hunk.left_count,
            hunk.right_start,
            hunk.right_count,
            hunk.heading.as_deref().unwrap_or_default()
        ));
        text.truncate(text.trim_end().len());
        text.push('\n');
        for line in &hunk.lines {
            text.push(match line.kind {
                DiffLineKind::Unchanged => ' ',
                DiffLineKind::Removed => '-',
                DiffLineKind::Added => '+',
            });
            text.push_str(&line.text);
            text.push('\n');
        }
    }
    text
}

async fn diff(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let path = args.maybe();
    args.done()?;
    let scope = match (
        args.value("commit"),
        args.has("staged"),
        args.has("unstaged"),
    ) {
        (Some(id), false, false) => RepoDiffScope::Commit { id: id.to_owned() },
        (None, true, false) => RepoDiffScope::Staged,
        (None, false, true) => RepoDiffScope::Unstaged,
        (None, false, false) => RepoDiffScope::WorkingCopy,
        _ => return Err(Failure::usage("give one of --commit, --staged, --unstaged")),
    };
    let core = app.core().await?;
    if let Some(path) = path {
        let diff = core.repo_file_diff(repo.id, scope, path, 3).await?;
        app.out.result(&diff, |diff| match diff.status {
            CompareStatus::Same => "the same".to_owned(),
            CompareStatus::TooLarge => "too large to show".to_owned(),
            CompareStatus::NotText => "changed; not text".to_owned(),
            CompareStatus::Different => {
                let mut text = hunks(&diff.hunks);
                if diff.truncated {
                    text.push_str("and more, which is not shown\n");
                }
                text
            }
        });
        return Ok(());
    }
    let files = core.repo_diff_files(repo.id, scope).await?;
    app.out.result(&files, |files| {
        let rows: Vec<Vec<String>> = files
            .files
            .iter()
            .map(|file| {
                let n = |n: Option<u32>| n.map_or_else(|| "-".to_owned(), |n| n.to_string());
                vec![
                    letter(file.kind).to_string(),
                    n(file.added),
                    n(file.removed),
                    file.path.clone(),
                ]
            })
            .collect();
        if rows.is_empty() {
            return "nothing changed".to_owned();
        }
        out::table(&["", "ADDED>", "REMOVED>", "FILE"], &rows)
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_to_sync_is_read() {
        assert_eq!(times("by hand").unwrap(), [SyncTrigger::Manual]);
        assert_eq!(
            times("change, every 30 minutes").unwrap(),
            [
                SyncTrigger::OnChange { delay_secs: 5 },
                SyncTrigger::Every { minutes: 30 }
            ]
        );
        for wrong in ["on", "every", "every x minutes", "25:00", "change, soon"] {
            assert!(times(wrong).is_err(), "{wrong}");
        }
    }
}

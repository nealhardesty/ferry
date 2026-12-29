//! `ferry pr`: pull requests of a repository on GitHub (SPEC §11.4).

use std::sync::Arc;

use ferry_ffi::{PullRequest, PullRequestCheckState, PullRequestFilter, PullRequestState};

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const LIST: &[Flag] = &[
    Flag::switch("closed", "closed and merged ones"),
    Flag::switch("all", "all of them"),
    Flag::value("page", "N", "which page (1)"),
];
const PAGE: &[Flag] = &[Flag::value("page", "N", "which page (1)")];
const OPEN: &[Flag] = &[
    Flag::value("title", "TEXT", "its title; without it the last commit's"),
    Flag::value("body", "TEXT", "its description"),
    Flag::value(
        "into",
        "BRANCH",
        "the branch it is for; without it the default one",
    ),
    Flag::switch("draft", "not ready to be taken in yet"),
];

pub(crate) const COMMAND: Command = Command {
    name: "pr",
    summary: "pull requests on GitHub: list, read, open",
    about: "The repository is one of 'ferry repo list'. 'open' asks for the branch that is\n\
            checked out, which has to have been pushed.",
    actions: &[
        action!("list", "<repo>", "list pull requests", LIST, list),
        action!(
            "show",
            "<repo> <number>",
            "the description, checks and comments",
            &[],
            show
        ),
        action!("files", "<repo> <number>", "what it changes", PAGE, files),
        action!("open", "<repo>", "open one", OPEN, open),
    ],
};

const fn state(state: PullRequestState) -> &'static str {
    match state {
        PullRequestState::Open => "open",
        PullRequestState::Draft => "draft",
        PullRequestState::Merged => "merged",
        PullRequestState::Closed => "closed",
    }
}

async fn named(app: &App, args: &mut Args) -> Result<(i64, i64), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    let number = args.next("<number>")?;
    args.done()?;
    let number = number
        .trim_start_matches('#')
        .parse()
        .map_err(|_| Failure::usage(format!("{number} is not a pull request's number")))?;
    Ok((repo.id, number))
}

async fn list(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    args.done()?;
    let filter = match (args.has("closed"), args.has("all")) {
        (false, false) => PullRequestFilter::Open,
        (true, false) => PullRequestFilter::Closed,
        (_, true) => PullRequestFilter::All,
    };
    let page = args.number("page")?.unwrap_or(1);
    let found = app
        .core()
        .await?
        .repo_pull_requests(repo.id, filter, page)
        .await?;
    app.out.result(&found, |found| {
        if found.pull_requests.is_empty() {
            return "no pull requests".to_owned();
        }
        let rows: Vec<Vec<String>> = found
            .pull_requests
            .iter()
            .map(|pr| {
                vec![
                    pr.number.to_string(),
                    state(pr.state).to_owned(),
                    pr.author.clone(),
                    format!("{} -> {}", pr.head, pr.base),
                    pr.title.clone(),
                ]
            })
            .collect();
        let mut text = out::table(&["NUMBER>", "STATE", "BY", "BRANCHES", "TITLE"], &rows);
        if let Some(next) = found.next_page {
            text.push_str(&format!("more: --page {next}\n"));
        }
        text
    });
    Ok(())
}

fn heading(pr: &PullRequest) -> String {
    format!(
        "#{} {}\n{} by {}, {} -> {}\n{}\n",
        pr.number,
        pr.title,
        state(pr.state),
        pr.author,
        pr.head,
        pr.base,
        pr.web_url
    )
}

async fn show(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let (repo, number) = named(&app, &mut args).await?;
    let core = app.core().await?;
    let detail = core.repo_pull_request(repo, number).await?;
    let comments = core.repo_pull_request_comments(repo, number).await?;
    let whole = serde_json::json!({ "detail": detail, "comments": comments });
    app.out.result(&whole, |_| {
        let mut text = heading(&detail.pull_request);
        text.push_str(&format!(
            "{} commits, {} files, +{} -{}\n",
            detail.commits, detail.changed_files, detail.added, detail.removed
        ));
        if !detail.body.is_empty() {
            text.push_str(&format!("\n{}\n", detail.body.trim_end()));
        }
        if detail.checks_unavailable {
            text.push_str("\nthis sign-in may not read checks\n");
        } else if !detail.checks.is_empty() {
            text.push('\n');
        }
        for check in &detail.checks {
            let state = match check.state {
                PullRequestCheckState::Running => "running",
                PullRequestCheckState::Passed => "passed",
                PullRequestCheckState::Failed => "FAILED",
                PullRequestCheckState::Skipped => "skipped",
            };
            text.push_str(&format!("{state:<8} {}\n", check.name));
        }
        for comment in &comments.comments {
            let at = match (&comment.path, comment.line) {
                (Some(path), Some(line)) => format!(" on {path}:{line}"),
                (Some(path), None) => format!(" on {path}"),
                _ => String::new(),
            };
            text.push_str(&format!(
                "\n{}, {}{at}\n{}\n",
                comment.author,
                out::time(comment.created_ms),
                comment.body.trim_end()
            ));
        }
        if comments.truncated {
            text.push_str("\nthere are more comments on GitHub\n");
        }
        text
    });
    Ok(())
}

async fn files(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let (repo, number) = named(&app, &mut args).await?;
    let page = args.number("page")?.unwrap_or(1);
    let found = app
        .core()
        .await?
        .repo_pull_request_files(repo, number, page)
        .await?;
    app.out.result(&found, |found| {
        let mut text = String::new();
        for file in &found.files {
            text.push_str(&format!(
                "{}  +{} -{}\n",
                file.path, file.added, file.removed
            ));
            if file.without_text {
                text.push_str("(not shown by GitHub)\n");
            } else {
                text.push_str(&super::repo::hunks(&file.hunks));
            }
        }
        if let Some(next) = found.next_page {
            text.push_str(&format!("more: --page {next}\n"));
        }
        text
    });
    Ok(())
}

async fn open(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let repo = app.repo(&args.next("<repo>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let mut draft = core.repo_pull_request_draft(repo.id).await?;
    for (name, into) in [
        ("title", &mut draft.title),
        ("body", &mut draft.body),
        ("into", &mut draft.base),
    ] {
        if let Some(given) = args.value(name) {
            given.clone_into(into);
        }
    }
    draft.draft = args.has("draft");
    let opened = core.repo_open_pull_request(repo.id, draft).await?;
    app.out.result(&opened, heading);
    Ok(())
}

//! `ferry github`: signing in, and the repositories an account can reach
//! (SPEC §11.4).

use std::sync::Arc;

use ferry_ffi::GitHubSignIn;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const LOGIN: &[Flag] = &[Flag::switch(
    "token",
    "with a token made on GitHub instead of a code",
)];
const REPOS: &[Flag] = &[
    Flag::value("account", "ACCOUNT", "whose; needed when there are several"),
    Flag::value(
        "search",
        "TEXT",
        "only names and descriptions with this in them",
    ),
    Flag::value("page", "N", "which page (1)"),
];

pub(crate) const COMMAND: Command = Command {
    name: "github",
    summary: "sign in to GitHub, list repositories",
    about: "'login' shows a code to type on GitHub's page. With --token it takes a\n\
            fine-grained token instead, which can be limited to single repositories: from\n\
            FERRY_ACCOUNT_TOKEN, from standard input with --password-stdin, or asked for.",
    actions: &[
        action!("login", "", "sign in", LOGIN, login),
        action!("about", "", "what a sign-in may do, and why", &[], about),
        action!(
            "repos",
            "",
            "the repositories an account can reach",
            REPOS,
            repos
        ),
    ],
};

async fn about(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let info = app.core().await?.github_sign_in_info();
    app.out.result(&info, |info| {
        let mut text = String::new();
        if info.code_available {
            text.push_str("Signing in with a code asks for:\n");
            for scope in &info.scopes {
                text.push_str(&format!("  {}: {}\n", scope.name, scope.reason));
            }
        } else {
            text.push_str("This build cannot sign in with a code; use --token.\n");
        }
        text.push_str("A token needs these permissions:\n");
        for permission in &info.token_permissions {
            text.push_str(&format!("  {}: {}\n", permission.name, permission.reason));
        }
        text.push_str(&format!(
            "Make one: {}\nTake access back: {}\n",
            info.token_url, info.revoke_url
        ));
        text
    });
    Ok(())
}

/// Ends a sign-in that the command does not wait for any more. One that has
/// ended is not touched by it.
struct Stops(Arc<GitHubSignIn>);

impl Drop for Stops {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

async fn login(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let account = if args.has("token") {
        core.github_sign_in_with_token(super::repo::token(&app)?)
            .await?
    } else {
        for scope in core.github_sign_in_info().scopes {
            app.out.note(&format!("{}: {}", scope.name, scope.reason));
        }
        let sign_in = core.github_begin_sign_in().await?;
        app.out.note(&format!(
            "Open {} and type {}",
            sign_in.url(),
            sign_in.user_code()
        ));
        let _stops = Stops(Arc::clone(&sign_in));
        sign_in.wait().await?
    };
    app.out.result(&account, |account| {
        format!(
            "signed in as {} (#{})",
            account.login.as_deref().unwrap_or(&account.display_name),
            account.id
        )
    });
    Ok(())
}

async fn repos(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let account = app.github_account(args.value("account")).await?;
    let search = args.value("search").map(str::to_owned);
    let page = args.number("page")?.unwrap_or(1);
    let found = app
        .core()
        .await?
        .github_repositories(account, search, page)
        .await?;
    app.out.result(&found, |found| {
        let rows: Vec<Vec<String>> = found
            .repositories
            .iter()
            .map(|repo| {
                vec![
                    repo.full_name.clone(),
                    if repo.is_private { "private" } else { "public" }.to_owned(),
                    if repo.can_push { "" } else { "read only" }.to_owned(),
                    out::size(repo.size_bytes),
                    repo.clone_url.clone(),
                ]
            })
            .collect();
        let mut text = out::table(&["NAME", "", "", "SIZE>", "ADDRESS"], &rows);
        if let Some(next) = found.next_page {
            text.push_str(&format!("more: --page {next}\n"));
        }
        text
    });
    Ok(())
}

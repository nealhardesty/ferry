//! What Ferry is to GitHub, and what it asks for (SPEC §11.4, §25).

use super::github_types::{GitHubScope, GitHubSignInInfo};

/// The client ID of Ferry's GitHub OAuth app.
///
/// **Public by design** (SPEC §25): it only names the app on the page
/// where the user approves the code. The device flow uses no client
/// secret, there is none in this repository, and Ferry must never want
/// one.
const DEFAULT_CLIENT_ID: &str = "Ov23li4npKtsm5kouj9h";

/// The client ID of this build: `FERRY_GITHUB_CLIENT_ID` when it was set
/// at build time, otherwise Ferry's own. Set to nothing it is empty, and
/// signing in with a code is not offered.
pub(super) fn built_in() -> &'static str {
    option_env!("FERRY_GITHUB_CLIENT_ID")
        .unwrap_or(DEFAULT_CLIENT_ID)
        .trim()
}

/// What the device flow asks for. One scope:
///
/// * `repo`. GitHub has no narrower one that reads and writes a private
///   repository and its pull requests; `public_repo` leaves out private
///   ones, and there is no read-only form. It is broad, and the sign-in
///   screen says so ([`GitHubScope::reason`]). Somebody who wants less
///   pastes a fine-grained token for the repositories they choose.
///
/// Not asked for, and why nothing breaks without it:
///
/// * `user:email`: the no-reply address is made of the public account ID
///   and login.
/// * `read:user`: the name and login are public.
/// * `workflow`: only a push that changes `.github/workflows` needs it.
///   GitHub refuses that push, and Ferry says so
///   (`git.push.workflow`).
/// * `delete_repo`, `admin:*`: Ferry does none of it.
pub(super) const SCOPES: &[&str] = &["repo"];

pub(super) fn sign_in_info(client_id: &str) -> GitHubSignInInfo {
    let scope = |name: &str, reason: &str| GitHubScope {
        name: name.to_owned(),
        reason: reason.to_owned(),
    };
    GitHubSignInInfo {
        code_available: !client_id.is_empty(),
        scopes: vec![scope(
            "repo",
            "Read and write access to all your repositories, public and private. Ferry needs it \
             to clone and push, and to list and open pull requests. This is broad, and GitHub \
             offers nothing narrower for signing in with a code. To allow only some \
             repositories, use a fine-grained token.",
        )],
        token_permissions: vec![
            scope(
                "Contents: Read and write",
                "To clone, and to push your commits.",
            ),
            scope(
                "Pull requests: Read and write",
                "To list, read and open pull requests.",
            ),
            scope(
                "Commit statuses: Read-only",
                "To show the checks on a pull request. Ferry works without it.",
            ),
        ],
        token_url: "https://github.com/settings/personal-access-tokens/new".to_owned(),
        revoke_url: "https://github.com/settings/applications".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_without_a_client_id_offers_only_a_token() {
        let without = sign_in_info("");
        assert!(!without.code_available);
        assert!(!without.token_permissions.is_empty());
        assert!(sign_in_info("some-client").code_available);
    }

    #[test]
    fn every_scope_asked_for_has_its_reason() {
        let info = sign_in_info("some-client");
        let named: Vec<&str> = info
            .scopes
            .iter()
            .map(|scope| scope.name.as_str())
            .collect();
        assert_eq!(named, SCOPES);
        assert!(info.scopes.iter().all(|scope| scope.reason.len() > 20));
    }
}

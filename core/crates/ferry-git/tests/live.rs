//! One look at the real GitHub: a small public repository, read without
//! signing in. `make test-git-live`; nothing is ever sent there.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use ferry_git::{Address, CloneOptions, Net};
use tokio_util::sync::CancellationToken;

#[test]
#[ignore = "needs the internet: make test-git-live"]
fn a_public_repository_is_cloned_from_github() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let address = Address::parse("https://github.com/octocat/Hello-World").unwrap();
    let net = Net::new(
        address.address,
        None,
        None,
        runtime.handle().clone(),
        CancellationToken::new(),
        Arc::new(|_| {}),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let options = CloneOptions {
        depth: Some(1),
        ..CloneOptions::default()
    };
    let repo = ferry_git::clone(&net, &dir.path().join("hello"), &options).unwrap();
    assert!(dir.path().join("hello/README").exists());
    assert!(repo.changes().unwrap().is_empty());
    assert!(repo.status().unwrap().shallow);
    assert_eq!(repo.history(None, None, None, 10).unwrap().commits.len(), 1);
}

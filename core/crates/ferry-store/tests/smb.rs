//! The SMB backend against a real server (ARCHITECTURE §13.2).
#![cfg(feature = "smb")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    missing_docs
)]

use ferry_store::Store;
use ferry_store::backend::smb::{SmbConfig, SmbCredentials, SmbStore};
use ferry_store::testing::conformance;

fn config() -> SmbConfig {
    let var = |n: &str| std::env::var(n).unwrap();
    SmbConfig::new(var("FERRY_TEST_SMB_HOST"), var("FERRY_TEST_SMB_SHARE"))
        .with_port(var("FERRY_TEST_SMB_PORT").parse().unwrap())
        .with_credentials(SmbCredentials::account(
            var("FERRY_TEST_SMB_USER"),
            var("FERRY_TEST_SMB_PASSWORD"),
        ))
}

#[tokio::test(flavor = "multi_thread")]
async fn conformance_suite() {
    let store = SmbStore::connect(config()).await.unwrap();
    eprintln!("{:?}", store.session().await.unwrap());
    let report = store.probe().await.unwrap();
    for check in &report.checks {
        eprintln!("{check:?}");
    }
    eprintln!("{:?}", report.notes);
    let store = store.with_abilities(report.abilities);
    let result = conformance::run(&store).await;
    eprintln!("{result}");
    result.assert_passed();
}

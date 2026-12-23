//! Unit tests of the shared HTTP setup: fingerprints, how transport
//! failures are read, and the certificate hooks of ARCHITECTURE §7.8 against
//! a real TLS server on this machine.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

use super::mock::{Mock, Reply, closed_port};
use super::*;
use crate::error::ErrorKind;

#[test]
fn a_fingerprint_reads_and_writes_the_forms_people_paste() {
    let print = CertFingerprint::of_der(b"not really a certificate");
    let hex = print.to_hex();
    assert_eq!(hex.len(), 64);
    assert_eq!(CertFingerprint::from_hex(&hex).unwrap(), print);
    let shown = print.to_string();
    assert_eq!(shown.len(), 32 * 3 - 1, "AB:CD:…");
    assert_eq!(CertFingerprint::from_hex(&shown).unwrap(), print);
    assert_eq!(
        CertFingerprint::from_hex(&shown.to_lowercase()).unwrap(),
        print
    );
    assert_eq!(
        CertFingerprint::from_hex(&shown.replace(':', " ")).unwrap(),
        print
    );
    assert_eq!(CertFingerprint::from_bytes(*print.as_bytes()), print);
    assert!(format!("{print:?}").starts_with("sha256:"));
    for bad in [
        "",
        "abcd",
        &hex[1..],
        &format!("{hex}00"),
        &hex.replace(&hex[..1], "g"),
    ] {
        let error = CertFingerprint::from_hex(bad).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported, "{bad}");
    }
}

#[test]
fn a_root_that_is_not_a_certificate_is_refused_when_the_client_is_built() {
    for bad in [
        "not a certificate",
        "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
    ] {
        let options = TlsOptions::new().with_extra_root_pem(bad);
        let error = http_client(&options, Redirects::Follow).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
    }
    assert!(http_client(&TlsOptions::new(), Redirects::Refuse).is_ok());
}

#[tokio::test]
async fn transport_failures_are_unreachable_and_say_so() {
    let client = http_client(&TlsOptions::new(), Redirects::Follow).unwrap();

    let refused = client.get(closed_port().await).send().await.unwrap_err();
    let error = from_reqwest(&refused);
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert!(error.is_retryable());

    let unresolved = client
        .get("http://ferry-no-such-host.invalid/")
        .send()
        .await
        .unwrap_err();
    assert_eq!(from_reqwest(&unresolved).kind(), ErrorKind::Unreachable);

    let mock = Mock::start(|_| Reply::Close).await;
    let dropped = client.get(mock.url()).send().await.unwrap_err();
    assert_eq!(from_reqwest(&dropped).kind(), ErrorKind::Unreachable);

    let mock = Mock::start(|_| Reply::Hang).await;
    let slow = client
        .get(mock.url())
        .timeout(std::time::Duration::from_millis(100))
        .send()
        .await
        .unwrap_err();
    let error = from_reqwest(&slow);
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert_eq!(error.reason(), Some(Reason::Timeout));
}

#[test]
fn a_certificate_nobody_trusts_has_a_reason_of_its_own() {
    // SPEC §8.7: the app offers the fingerprint when it sees this, and
    // must not have to read the message to know it.
    let refused = rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer);
    let wrapped = std::io::Error::other(refused);
    let read = from_transport(&wrapped);
    assert_eq!(read.kind(), ErrorKind::Permission);
    assert_eq!(read.reason(), Some(Reason::UntrustedCertificate));
    assert_eq!(
        read.reason().map(Reason::code),
        Some("untrusted_certificate")
    );
    assert!(!read.is_retryable(), "waiting does not make it trusted");

    // Any other TLS failure is still a failure to reach the server.
    let other = std::io::Error::other(rustls::Error::HandshakeNotComplete);
    let read = from_transport(&other);
    assert_eq!(read.kind(), ErrorKind::Unreachable);
    assert_ne!(read.reason(), Some(Reason::UntrustedCertificate));
}

#[test]
fn an_error_of_ferrys_own_inside_a_transport_failure_is_passed_on() {
    // What a failed upload looks like when the body, not the network, was
    // at fault: the body's error wrapped by the HTTP client.
    let own = Error::corrupt("the source file changed while it was read");
    let wrapped = std::io::Error::other(own.clone());
    let read = from_transport(&wrapped);
    assert_eq!(read.kind(), ErrorKind::Corrupt);
    assert_eq!(read.to_string(), own.to_string());

    let timed_out = std::io::Error::new(std::io::ErrorKind::TimedOut, "slow");
    let read = from_transport(&timed_out);
    assert_eq!(read.kind(), ErrorKind::Unreachable);
    assert_eq!(read.reason(), Some(Reason::Timeout));
}

#[tokio::test]
async fn redirects_are_followed_or_handed_back_as_asked() {
    let mock = Mock::start(|request| match request.path() {
        "/old" => Reply::status(302).header("Location", "/new"),
        _ => Reply::body(200, "arrived"),
    })
    .await;
    let follow = http_client(&TlsOptions::new(), Redirects::Follow).unwrap();
    let reply = follow
        .get(format!("{}/old", mock.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.text().await.unwrap(), "arrived");
    let refuse = http_client(&TlsOptions::new(), Redirects::Refuse).unwrap();
    let reply = refuse
        .get(format!("{}/old", mock.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 302);
}

/// A certificate authority and a server certificate it signed for
/// `localhost` and `127.0.0.1`, made on the spot with the `openssl` command
/// so that no key is ever in the repository (SPEC §25).
struct TestPki {
    _dir: tempfile::TempDir,
    ca_pem: String,
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
}

fn openssl(dir: &std::path::Path, args: &[&str]) -> bool {
    Command::new("openssl")
        .args(args)
        .current_dir(dir)
        .output()
        .is_ok_and(|output| output.status.success())
}

fn test_pki() -> Option<TestPki> {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(
        at.join("leaf.ext"),
        "subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\n",
    )
    .unwrap();
    std::fs::write(
        at.join("ca.cnf"),
        "[req]\ndistinguished_name=dn\nx509_extensions=v3\nprompt=no\n[dn]\nCN=Ferry Test CA\n\
         [v3]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n",
    )
    .unwrap();
    let ec = [
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
    ];
    let made = openssl(
        at,
        &[
            &["req", "-x509", "-config", "ca.cnf", "-days", "2"][..],
            &ec[..],
            &["-keyout", "ca.key", "-out", "ca.pem"],
        ]
        .concat(),
    ) && openssl(
        at,
        &[
            &["req", "-subj", "/CN=localhost"][..],
            &ec[..],
            &["-keyout", "leaf.key", "-out", "leaf.csr"],
        ]
        .concat(),
    ) && openssl(
        at,
        &[
            "x509",
            "-req",
            "-in",
            "leaf.csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca.key",
            "-CAcreateserial",
            "-days",
            "2",
            "-extfile",
            "leaf.ext",
            "-out",
            "leaf.pem",
        ],
    );
    if !made {
        return None;
    }
    let chain = CertificateDer::pem_file_iter(at.join("leaf.pem"))
        .unwrap()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    let key = PrivateKeyDer::from_pem_file(at.join("leaf.key")).unwrap();
    let ca_pem = std::fs::read_to_string(at.join("ca.pem")).unwrap();
    Some(TestPki {
        _dir: dir,
        ca_pem,
        chain,
        key,
    })
}

/// A TLS server on a thread that answers every request with `hello`.
fn tls_server(pki: &TestPki) -> String {
    let config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(pki.chain.clone(), pki.key.clone_key())
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut socket) = socket else { return };
            let config = Arc::clone(&config);
            std::thread::spawn(move || {
                let Ok(mut session) = rustls::ServerConnection::new(config) else {
                    return;
                };
                let mut tls = rustls::Stream::new(&mut session, &mut socket);
                let mut request = [0_u8; 2048];
                if tls.read(&mut request).is_ok() {
                    let _ = tls.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
                    );
                    let _ = tls.flush();
                }
                session.send_close_notify();
                let _ = session.complete_io(&mut socket);
            });
        }
    });
    format!("https://localhost:{port}/")
}

/// ARCHITECTURE §7.8, on a live handshake: a private authority is not
/// trusted until the user adds it; a pin accepts exactly one certificate;
/// and the certificate can be fetched to show before either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_private_authority_and_a_pinned_certificate() {
    let Some(pki) = test_pki() else {
        eprintln!(
            "SKIPPED: a_private_authority_and_a_pinned_certificate needs the `openssl` command \
             to make a throwaway certificate, and it is missing or failed."
        );
        return;
    };
    let url = tls_server(&pki);
    let get = |options: TlsOptions| {
        let url = url.clone();
        async move {
            let client = http_client(&options, Redirects::Follow)?;
            match client.get(&url).send().await {
                Ok(reply) => reply.text().await.map_err(|error| from_reqwest(&error)),
                Err(error) => Err(from_reqwest(&error)),
            }
        }
    };

    // The public roots do not know this authority. Waiting will not help,
    // so this is not Unreachable.
    let error = get(TlsOptions::new()).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission, "{error}");
    assert!(!error.is_retryable());

    // With the authority added, the same server is trusted.
    let trusted = TlsOptions::new().with_extra_root_pem(pki.ca_pem.clone());
    assert_eq!(get(trusted).await.unwrap(), "hello");

    // Trust on first use: fetch the certificate, show it, pin it.
    let shown = fetch_certificate(&url).await.unwrap();
    assert_eq!(shown.der, pki.chain[0].as_ref());
    assert_eq!(
        shown.fingerprint,
        CertFingerprint::of_der(pki.chain[0].as_ref())
    );
    let pinned = TlsOptions::new().with_pinned(shown.fingerprint);
    assert_eq!(get(pinned).await.unwrap(), "hello");

    // A pin is of the certificate, not the name: the same server by its
    // address, which a pin accepts.
    let by_address = url.replace("localhost", "127.0.0.1");
    let client = http_client(
        &TlsOptions::new().with_pinned(shown.fingerprint),
        Redirects::Follow,
    )
    .unwrap();
    assert_eq!(
        client
            .get(&by_address)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "hello"
    );

    // Any other certificate is refused, even with the authority trusted.
    let other = CertFingerprint::of_der(b"some other certificate");
    let wrong = TlsOptions::new()
        .with_extra_root_pem(pki.ca_pem.clone())
        .with_pinned(other);
    let error = get(wrong).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission, "{error}");

    // What has no certificate to show.
    let error = fetch_certificate("http://localhost/").await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    let nobody = closed_port().await.replace("http://", "https://");
    let error = fetch_certificate(&nobody).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
}

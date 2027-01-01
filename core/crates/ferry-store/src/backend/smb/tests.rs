//! Tests that need no SMB server: the error table, names, entries,
//! settings, and what happens when nothing, or the wrong thing, answers.
//!
//! The tests that need a server are in `tests/smb.rs` and run under
//! `make test-stores`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use smb2::ErrorKind as SmbKind;
use smb2::types::Command;
use smb2::types::status::NtStatus;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use super::error::{self, status};
use super::session::dialect_name;
use super::*;
use crate::error::NameViolation;
use crate::store::StoreExt;

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn protocol(code: u32) -> smb2::Error {
    smb2::Error::Protocol {
        status: NtStatus(code),
        command: Command::Create,
    }
}

// --- errors (ARCHITECTURE §5.1) --------------------------------------------

#[test]
fn every_status_maps_to_the_kind_the_engine_needs() {
    use ErrorKind as K;
    let table: &[(u32, K, Option<Reason>)] = &[
        // The sign-in was refused: stop, and ask for credentials.
        (status::LOGON_FAILURE, K::Auth, None),
        (status::ACCOUNT_RESTRICTION, K::Auth, None),
        (status::INVALID_LOGON_HOURS, K::Auth, None),
        (status::INVALID_WORKSTATION, K::Auth, None),
        (status::PASSWORD_EXPIRED, K::Auth, None),
        (status::ACCOUNT_DISABLED, K::Auth, None),
        (status::ACCOUNT_EXPIRED, K::Auth, None),
        (status::PASSWORD_MUST_CHANGE, K::Auth, None),
        (status::ACCOUNT_LOCKED_OUT, K::Auth, None),
        // Signed in, refused this.
        (status::ACCESS_DENIED, K::Permission, None),
        (status::NETWORK_ACCESS_DENIED, K::Permission, None),
        (status::CANNOT_DELETE, K::Permission, None),
        (status::MEDIA_WRITE_PROTECTED, K::Permission, None),
        // Nothing there.
        (status::NO_SUCH_FILE, K::NotFound, None),
        (status::NO_SUCH_DEVICE, K::NotFound, None),
        (status::OBJECT_NAME_NOT_FOUND, K::NotFound, None),
        (status::OBJECT_PATH_NOT_FOUND, K::NotFound, None),
        (status::OBJECT_PATH_INVALID, K::NotFound, None),
        (status::BAD_NETWORK_NAME, K::NotFound, None),
        (status::FILE_DELETED, K::NotFound, None),
        // Not what the caller expected.
        (
            status::OBJECT_NAME_COLLISION,
            K::Conflict,
            Some(Reason::AlreadyExists),
        ),
        (
            status::FILE_IS_A_DIRECTORY,
            K::Conflict,
            Some(Reason::IsAFolder),
        ),
        (
            status::NOT_A_DIRECTORY,
            K::Conflict,
            Some(Reason::NotAFolder),
        ),
        (
            status::DIRECTORY_NOT_EMPTY,
            K::Conflict,
            Some(Reason::FolderNotEmpty),
        ),
        (status::SHARING_VIOLATION, K::Conflict, None),
        (status::FILE_LOCK_CONFLICT, K::Conflict, None),
        (status::DELETE_PENDING, K::Conflict, None),
        // Full, or busy.
        (status::DISK_FULL, K::Quota, None),
        (status::QUOTA_EXCEEDED, K::Quota, None),
        (status::INSUFFICIENT_RESOURCES, K::Quota, None),
        (status::INSUFF_SERVER_RESOURCES, K::Quota, None),
        (status::REQUEST_NOT_ACCEPTED, K::Quota, None),
        // The link or the session is gone: waiting, not failed.
        (status::NETWORK_NAME_DELETED, K::Unreachable, None),
        (status::USER_SESSION_DELETED, K::Unreachable, None),
        (status::NETWORK_SESSION_EXPIRED, K::Unreachable, None),
        (status::BAD_NETWORK_PATH, K::Unreachable, None),
        (status::CONNECTION_DISCONNECTED, K::Unreachable, None),
        (status::CONNECTION_RESET, K::Unreachable, None),
        (status::VOLUME_DISMOUNTED, K::Unreachable, None),
        (status::FILE_CLOSED, K::Unreachable, None),
        (status::IO_TIMEOUT, K::Unreachable, Some(Reason::Timeout)),
        // The server cannot.
        (
            status::OBJECT_NAME_INVALID,
            K::Unsupported,
            Some(Reason::Name(NameViolation::ForbiddenCharacter)),
        ),
        (
            status::NAME_TOO_LONG,
            K::Unsupported,
            Some(Reason::Name(NameViolation::NameTooLong)),
        ),
        (
            status::OBJECT_PATH_SYNTAX_BAD,
            K::Unsupported,
            Some(Reason::InvalidPath),
        ),
        (status::NOT_SUPPORTED, K::Unsupported, None),
        (status::NOT_IMPLEMENTED, K::Unsupported, None),
        (status::INVALID_DEVICE_REQUEST, K::Unsupported, None),
        (status::INVALID_PARAMETER, K::Unsupported, None),
        (
            status::NOT_SAME_DEVICE,
            K::Unsupported,
            Some(Reason::AnotherDisk),
        ),
        (status::FILE_SYSTEM_LIMITATION, K::Unsupported, None),
        (status::PATH_NOT_COVERED, K::Unsupported, None),
        (status::CANCELLED, K::Cancelled, None),
    ];
    for &(code, kind, reason) in table {
        let mapped = error::map(protocol(code));
        assert_eq!(mapped.kind(), kind, "status {code:#010x}");
        assert_eq!(mapped.reason(), reason, "status {code:#010x}");
        // The table and the function agree on which codes are known.
        assert!(error::for_status(code).is_some(), "status {code:#010x}");
    }
}

#[test]
fn an_unknown_status_is_a_bug_to_look_at_not_a_guess() {
    // STATUS_UNSUCCESSFUL: nobody can say what it means.
    let mapped = error::map(protocol(0xC000_0001));
    assert_eq!(mapped.kind(), ErrorKind::Internal);
    assert!(!mapped.is_retryable());
    assert!(mapped.message().contains("STATUS_UNSUCCESSFUL"));
}

#[test]
fn retrying_follows_what_can_change_by_itself() {
    // A file someone has open, or that is being deleted, frees itself.
    for code in [
        status::SHARING_VIOLATION,
        status::FILE_LOCK_CONFLICT,
        status::DELETE_PENDING,
    ] {
        assert!(error::map(protocol(code)).is_retryable(), "{code:#x}");
    }
    // A busy server recovers; a full disk does not.
    assert!(error::map(protocol(status::INSUFF_SERVER_RESOURCES)).is_retryable());
    assert!(!error::map(protocol(status::DISK_FULL)).is_retryable());
    assert!(!error::map(protocol(status::QUOTA_EXCEEDED)).is_retryable());
    // The network comes back.
    assert!(error::map(protocol(status::NETWORK_NAME_DELETED)).is_retryable());
    assert!(error::map(smb2::Error::Timeout).is_retryable());
    // A wrong password does not fix itself.
    assert!(!error::map(protocol(status::LOGON_FAILURE)).is_retryable());
    assert!(!error::map(protocol(status::ACCESS_DENIED)).is_retryable());
}

#[test]
fn failures_that_never_reached_a_server_are_unreachable() {
    let lost = [
        smb2::Error::Disconnected,
        smb2::Error::Timeout,
        smb2::Error::SessionExpired,
        smb2::Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
        smb2::Error::Io(std::io::Error::from(std::io::ErrorKind::BrokenPipe)),
        smb2::Error::Io(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)),
    ];
    for failure in lost {
        let text = failure.to_string();
        assert!(error::ends_the_connection(&failure), "{text}");
        assert!(error::is_unreachable(&failure), "{text}");
        let mapped = error::map(failure);
        assert_eq!(mapped.kind(), ErrorKind::Unreachable, "{text}");
        assert!(mapped.kind().is_waiting(), "{text}");
        assert!(mapped.is_retryable(), "{text}");
    }
    assert_eq!(
        error::map(smb2::Error::Timeout).reason(),
        Some(Reason::Timeout)
    );
    // The same deadline, reached on a connection that answered nothing.
    let silent = smb2::Error::ServerUnresponsive {
        silent_for: Duration::from_secs(30),
    };
    assert!(error::ends_the_connection(&silent));
    let silent = error::map(silent);
    assert_eq!(silent.kind(), ErrorKind::Unreachable);
    assert_eq!(silent.reason(), Some(Reason::Timeout));
    assert!(silent.is_retryable());
    assert_eq!(
        error::map(smb2::Error::Io(std::io::Error::from(
            std::io::ErrorKind::TimedOut
        )))
        .reason(),
        Some(Reason::Timeout)
    );
}

#[test]
fn the_librarys_own_kinds_have_a_home() {
    use ErrorKind as K;
    let table = [
        (SmbKind::AuthRequired, K::Auth),
        // A wrong password on a server that maps failed sign-ins to guest.
        (SmbKind::GuestSessionRefused, K::Auth),
        (SmbKind::SigningRequired, K::Auth),
        (SmbKind::AccessDenied, K::Permission),
        (SmbKind::NotFound, K::NotFound),
        (SmbKind::AlreadyExists, K::Conflict),
        (SmbKind::IsADirectory, K::Conflict),
        (SmbKind::NotADirectory, K::Conflict),
        (SmbKind::SharingViolation, K::Conflict),
        (SmbKind::FileChanged, K::Conflict),
        (SmbKind::ResumeRefused, K::Conflict),
        (SmbKind::DiskFull, K::Quota),
        (SmbKind::ConnectionLost, K::Unreachable),
        (SmbKind::TimedOut, K::Unreachable),
        (SmbKind::SessionExpired, K::Unreachable),
        (SmbKind::HostLookupFailed, K::Unreachable),
        (SmbKind::DfsTargetUnreachable, K::Unreachable),
        (SmbKind::Io, K::Unreachable),
        (SmbKind::Cancelled, K::Cancelled),
        // Data that failed verification is never retried silently.
        (SmbKind::SignatureInvalid, K::Corrupt),
        (SmbKind::NegotiateValidationFailed, K::Corrupt),
        (SmbKind::InvalidData, K::Corrupt),
        (SmbKind::InvalidName, K::Unsupported),
        (SmbKind::Unsupported, K::Unsupported),
        (SmbKind::DfsReferral, K::Unsupported),
        (SmbKind::DfsTargetNotAllowed, K::Unsupported),
        (SmbKind::TooLarge, K::Unsupported),
        (SmbKind::Other, K::Internal),
    ];
    for (theirs, ours) in table {
        assert_eq!(error::for_kind(theirs).kind, ours, "{theirs:?}");
    }
}

#[test]
fn a_server_error_does_not_end_the_connection_but_a_lost_session_does() {
    for code in [
        status::OBJECT_NAME_NOT_FOUND,
        status::ACCESS_DENIED,
        status::SHARING_VIOLATION,
        status::DISK_FULL,
    ] {
        assert!(!error::ends_the_connection(&protocol(code)), "{code:#x}");
    }
    for code in [
        status::USER_SESSION_DELETED,
        status::NETWORK_SESSION_EXPIRED,
    ] {
        assert!(error::ends_the_connection(&protocol(code)), "{code:#x}");
        assert!(!error::ends_the_share(&protocol(code)), "{code:#x}");
    }
    // A share the server closed is opened again by itself: the connection
    // and the other shares on it are not disturbed (SPEC §8.11).
    let closed = protocol(status::NETWORK_NAME_DELETED);
    assert!(error::ends_the_share(&closed));
    assert!(!error::ends_the_connection(&closed));
    assert!(!error::ends_the_connection(&smb2::Error::Cancelled));
}

#[test]
fn a_refused_name_says_which_rule_it_breaks() {
    let refused = || protocol(status::OBJECT_NAME_INVALID);
    let reserved = error::map_at(refused(), &p("docs/CON.txt"));
    assert_eq!(
        reserved.reason(),
        Some(Reason::Name(NameViolation::ReservedName))
    );
    assert_eq!(reserved.path(), Some(&p("docs/CON.txt")));
    let long = error::map_at(refused(), &p(&"x".repeat(300)));
    assert_eq!(
        long.reason(),
        Some(Reason::Name(NameViolation::NameTooLong))
    );
    // Nothing in the name explains it: the server's own reason stands.
    let plain = error::map_at(refused(), &p("fine.txt"));
    assert_eq!(
        plain.reason(),
        Some(Reason::Name(NameViolation::ForbiddenCharacter))
    );
    assert_eq!(plain.kind(), ErrorKind::Unsupported);
}

#[test]
fn only_missing_encryption_is_taken_for_missing_encryption() {
    assert!(error::is_no_encryption(&smb2::Error::EncryptionRequired));
    assert!(!error::is_no_encryption(&protocol(status::ACCESS_DENIED)));
    assert!(!error::is_no_encryption(&smb2::Error::Disconnected));
    assert_eq!(
        error::map(smb2::Error::EncryptionRequired).kind(),
        ErrorKind::Unsupported
    );
}

// --- names (SPEC §6.5) -------------------------------------------------------

#[test]
fn a_name_smb_cannot_carry_is_refused_not_rewritten() {
    use NameViolation as V;
    let cases = [
        ("what?.txt", V::ForbiddenCharacter),
        ("a:b", V::ForbiddenCharacter),
        ("star*", V::ForbiddenCharacter),
        ("quote\".txt", V::ForbiddenCharacter),
        ("less<", V::ForbiddenCharacter),
        ("more>", V::ForbiddenCharacter),
        ("pipe|", V::ForbiddenCharacter),
        ("back\\slash", V::ForbiddenCharacter),
        ("dir/tab\there", V::ControlCharacter),
        ("ends-with-dot.", V::TrailingDot),
        ("folder ./file", V::TrailingDot),
        ("ends-with-space ", V::TrailingSpace),
    ];
    for (path, violation) in cases {
        let refused = wire::check(&p(path)).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Unsupported, "{path:?}");
        assert_eq!(refused.reason(), Some(Reason::Name(violation)), "{path:?}");
        assert_eq!(refused.path(), Some(&p(path)), "{path:?}");
    }
    for fine in [
        "",
        "plain.txt",
        ".hidden",
        "sp ace/in.side",
        "ünï/çødé/日本語.txt",
        "a\u{F025}b",
        "..two-dots-first",
    ] {
        wire::check(&p(fine)).unwrap();
    }
}

#[test]
fn a_listed_name_is_the_name_on_the_server() {
    // The library hands a Mac's "What?.txt" over with a real question
    // mark; the server stores U+F025. The entry carries what is stored.
    assert_eq!(wire::literal("What?.txt"), "What\u{F025}.txt");
    assert_eq!(wire::literal("trailing."), "trailing\u{F029}");
    assert_eq!(wire::literal("trailing "), "trailing\u{F028}");
    assert_eq!(wire::literal("a:b|c"), "a\u{F022}b\u{F027}c");
    // Every literal name is one the store will accept back.
    for name in ["What?.txt", "trailing.", "a:b|c", "tab\there"] {
        let literal = wire::literal(name);
        wire::check(&p(&literal)).unwrap();
        // And the library sends it as it is.
        assert_eq!(smb2::encode_name(&literal), literal);
    }
    // An ordinary name is untouched, whatever its script or form.
    for name in ["plain.txt", "日本語", "e\u{301}", "\u{e9}", ".dot", "a.b.c"] {
        assert_eq!(wire::literal(name), name);
    }
}

#[tokio::test]
async fn a_bad_name_is_refused_before_anything_is_dialled() {
    // Nothing listens here; a call that reached the network would fail as
    // unreachable instead.
    let store = SmbStore::new(SmbConfig::new("127.0.0.1", "share").with_port(1));
    let bad = p("folder/what?.txt");
    let name = Some(Reason::Name(NameViolation::ForbiddenCharacter));
    assert_eq!(store.stat(&bad).await.unwrap_err().reason(), name);
    assert_eq!(store.read(&bad, None).await.err().unwrap().reason(), name);
    assert_eq!(store.list(&bad).await.err().unwrap().reason(), name);
    assert_eq!(store.delete(&bad).await.unwrap_err().reason(), name);
    assert_eq!(store.create_dir(&bad).await.unwrap_err().reason(), name);
    assert_eq!(
        store
            .write_bytes(&bad, Bytes::from_static(b"x"))
            .await
            .unwrap_err()
            .reason(),
        name
    );
    assert_eq!(
        store.rename(&p("fine"), &bad).await.unwrap_err().reason(),
        name
    );
    assert_eq!(
        store.copy(&p("fine"), &bad).await.unwrap_err().reason(),
        name
    );
    assert_eq!(
        store
            .set_modified(&bad, Timestamp::EPOCH)
            .await
            .unwrap_err()
            .reason(),
        name
    );
    assert_eq!(store.connections_made(), 0);
}

// --- entries (ARCHITECTURE §6.2) ---------------------------------------------

fn raw() -> convert::Raw {
    convert::Raw {
        is_directory: false,
        is_link: false,
        size: 42,
        modified: 132_444_736_001_230_000,
        attributes: FileAttributes::ARCHIVE,
        index_number: Some(0x1234),
    }
}

#[test]
fn file_times_become_milliseconds_since_1970() {
    assert_eq!(convert::timestamp(0), None, "zero means not known");
    assert_eq!(
        convert::timestamp(116_444_736_000_000_000),
        Some(Timestamp::EPOCH)
    );
    assert_eq!(
        convert::timestamp(132_444_736_001_230_000),
        Some(Timestamp::from_millis(1_600_000_000_123))
    );
    // Before 1970, and the first representable moment.
    assert_eq!(
        convert::timestamp(116_444_736_000_000_000 - 10_000_000),
        Some(Timestamp::from_secs(-1))
    );
    assert_eq!(
        convert::timestamp(1),
        Some(Timestamp::from_millis(-11_644_473_600_000))
    );
    // Sub-millisecond parts are cut, never rounded up into the future.
    assert_eq!(
        convert::timestamp(116_444_736_000_009_999),
        Some(Timestamp::EPOCH)
    );
    assert!(convert::timestamp(u64::MAX).is_some());
}

#[test]
fn a_stable_id_is_the_volume_serial_and_the_index_number() {
    assert_eq!(
        convert::store_id(0xB6B6_F00E, Some(3)).unwrap().as_str(),
        "b6b6f00e-0000000000000003"
    );
    // Another volume, the same index: another identity.
    assert_ne!(convert::store_id(1, Some(3)), convert::store_id(2, Some(3)));
    // A server with no index numbers has no IDs, rather than one ID for
    // every file.
    assert_eq!(convert::store_id(7, Some(0)), None);
    assert_eq!(convert::store_id(7, None), None);
    // A server that will not give a serial still tells files apart.
    assert!(convert::store_id(0, Some(9)).is_some());
}

#[test]
fn an_entry_says_what_the_server_said() {
    let file = convert::entry(p("a/b.txt"), &raw(), 7);
    assert_eq!(file.kind, EntryKind::File);
    assert_eq!(file.size, Some(42));
    assert_eq!(
        file.modified,
        Some(Timestamp::from_millis(1_600_000_000_123))
    );
    assert_eq!(file.store_id.unwrap().as_str(), "00000007-0000000000001234");
    assert_eq!(file.version, None, "SMB has no version tag");
    assert_eq!(file.hash, None, "SMB has no content hash");
    assert!(!file.hidden && !file.read_only);

    let folder = convert::entry(
        p("a"),
        &convert::Raw {
            is_directory: true,
            size: 4096,
            attributes: FileAttributes::DIRECTORY,
            ..raw()
        },
        7,
    );
    assert_eq!(folder.kind, EntryKind::Folder);
    assert_eq!(folder.size, None, "a folder has no size");

    // A junction is a folder to the server and a link to Ferry.
    let link = convert::entry(
        p("j"),
        &convert::Raw {
            is_directory: true,
            is_link: true,
            ..raw()
        },
        7,
    );
    assert_eq!(link.kind, EntryKind::Link);
    assert_eq!(link.size, None);
}

#[test]
fn hidden_is_a_dot_or_a_flag_and_read_only_is_a_flag() {
    let with = |attributes: u32, path: &str| {
        convert::entry(
            p(path),
            &convert::Raw {
                attributes,
                ..raw()
            },
            7,
        )
    };
    assert!(with(FileAttributes::ARCHIVE, ".profile").hidden);
    assert!(with(FileAttributes::HIDDEN, "desktop.ini").hidden);
    assert!(with(FileAttributes::SYSTEM, "pagefile.sys").hidden);
    assert!(!with(FileAttributes::ARCHIVE, "plain").hidden);
    assert!(!with(FileAttributes::ARCHIVE, "dir/.d/plain").hidden);
    assert!(with(FileAttributes::READONLY, "locked").read_only);
    assert!(!with(FileAttributes::HIDDEN, "x").read_only);
}

#[test]
fn a_listing_leaves_out_what_is_not_an_entry() {
    let line = |name: &str| {
        let mut entry = DirectoryEntry::default();
        entry.name = name.to_owned();
        entry.size = 5;
        entry.index_number = Some(11);
        entry
    };
    let dir = p("photos");
    assert!(convert::listed(&dir, &line("."), 1).is_none());
    assert!(convert::listed(&dir, &line(".."), 1).is_none());
    // A name that cannot be a path segment is left out, not mangled.
    assert!(convert::listed(&dir, &line(""), 1).is_none());
    assert!(convert::listed(&dir, &line("nul\0inside"), 1).is_none());

    let plain = convert::listed(&dir, &line("cat.jpg"), 1).unwrap();
    assert_eq!(plain.path, p("photos/cat.jpg"));
    assert_eq!(plain.size, Some(5));
    assert_eq!(
        plain.store_id.unwrap().as_str(),
        "00000001-000000000000000b"
    );

    // What the library decoded is put back the way the server has it.
    let mapped = convert::listed(&dir, &line("What?.txt"), 1).unwrap();
    assert_eq!(mapped.name(), "What\u{F025}.txt");
    // A server without index numbers gives entries without IDs.
    let mut bare = line("x");
    bare.index_number = None;
    assert_eq!(convert::listed(&dir, &bare, 1).unwrap().store_id, None);
}

// --- settings (SPEC §8.3, §8.8) ----------------------------------------------

#[test]
fn tailnet_hosts_are_recognised() {
    for host in [
        "100.64.0.1",
        "100.100.100.100",
        "100.127.255.254",
        "fd7a:115c:a1e0::1",
        "[fd7a:115c:a1e0:ab12:4843:cd96:6258:b240]",
        "nas.tail1234.ts.net",
        "NAS.Example.TS.NET",
        "nas.example.ts.net.",
    ] {
        assert!(is_tailnet_host(host), "{host}");
    }
    for host in [
        "100.63.255.255",
        "100.128.0.0",
        "192.168.1.10",
        "10.0.0.2",
        "fd7a:115c:a1e1::1",
        "fe80::1",
        "nas.local",
        "nas",
        "ts.net.example.com",
        "notts.net",
        "",
    ] {
        assert!(!is_tailnet_host(host), "{host}");
    }
}

#[test]
fn tailnet_hosts_get_more_patience() {
    let config = SmbConfig::new("192.168.1.10", "media").with_away_host("nas.example.ts.net");
    let addresses = config.addresses();
    assert_eq!(addresses.len(), 2);
    let (home, away) = (addresses[0].clone(), addresses[1].clone());
    // ARCHITECTURE §6.4: 30 seconds, and 60 over Tailscale.
    assert_eq!(config.response_timeout_for(&home), Duration::from_secs(30));
    assert_eq!(config.response_timeout_for(&away), Duration::from_secs(60));
    assert!(config.connect_timeout_for(&away) > config.connect_timeout_for(&home));
    // An explicit setting wins everywhere.
    let config = config
        .with_response_timeout(Duration::from_secs(5))
        .with_connect_timeout(Duration::from_secs(2));
    assert_eq!(config.response_timeout_for(&away), Duration::from_secs(5));
    assert_eq!(config.connect_timeout_for(&home), Duration::from_secs(2));
}

#[test]
fn addresses_are_written_as_sockets() {
    assert_eq!(SmbAddress::new("nas.local").socket_text(), "nas.local:445");
    assert_eq!(
        SmbAddress::new("10.0.0.2").with_port(11445).to_string(),
        "10.0.0.2:11445"
    );
    assert_eq!(
        SmbAddress::new("fd7a:115c:a1e0::1").socket_text(),
        "[fd7a:115c:a1e0::1]:445"
    );
    assert_eq!(SmbAddress::new("[::1]").socket_text(), "[::1]:445");
    assert_eq!(DEFAULT_PORT, 445);
}

#[test]
fn settings_have_the_defaults_the_specification_gives() {
    let config = SmbConfig::new("nas", "media");
    assert_eq!(config.share(), "media");
    assert!(config.root().is_root());
    assert!(config.credentials().is_guest());
    assert_eq!(config.addresses().len(), 1);
    assert_eq!(config.addresses()[0].port, 445);
    assert_eq!(config.encryption, SmbEncryption::WhenOffered);
    assert!(!config.compression);

    let config = config
        .with_port(4455)
        .with_share("other")
        .with_root(p("backups/phone"))
        .with_away_address(SmbAddress::new("100.64.0.9").with_port(445));
    assert_eq!(config.addresses()[0].port, 4455);
    assert_eq!(config.share(), "other");
    assert_eq!(config.root(), &p("backups/phone"));
    assert!(config.addresses()[1].is_tailnet());
}

#[test]
fn a_password_is_never_printed() {
    let secret = "correct horse battery staple";
    let credentials = SmbCredentials::account_in("HOME", "alice", secret);
    let config = SmbConfig::new("nas", "media").with_credentials(credentials.clone());
    let store = SmbStore::new(config.clone());
    for text in [
        format!("{credentials:?}"),
        format!("{config:?}"),
        format!("{store:?}"),
        format!("{config:#?}"),
    ] {
        assert!(!text.contains(secret), "{text}");
        assert!(!text.contains("horse"), "{text}");
        assert!(
            text.contains("alice"),
            "the user name is not a secret: {text}"
        );
    }
    assert_eq!(credentials.parts(), ("alice", secret, "HOME"));
    assert_eq!(SmbCredentials::Guest.parts(), ("Guest", "", ""));
    assert_eq!(SmbCredentials::Anonymous.parts(), ("", "", ""));
    assert!(SmbCredentials::Guest.is_guest() && SmbCredentials::Anonymous.is_guest());
    assert!(!credentials.is_guest());
}

#[test]
fn dialects_are_named_the_way_people_write_them() {
    assert_eq!(dialect_name("Smb3_1_1"), "SMB 3.1.1");
    assert_eq!(dialect_name("Smb2_0_2"), "SMB 2.0.2");
    assert_eq!(dialect_name("Smb2_1"), "SMB 2.1");
    assert_eq!(dialect_name("Smb3_0"), "SMB 3.0");
    assert_eq!(dialect_name("Something"), "Something");
}

// --- abilities (ARCHITECTURE §6.3) -------------------------------------------

#[test]
fn the_declaration_matches_the_table_in_the_architecture() {
    let abilities = SmbStore::usual_abilities();
    assert!(abilities.is_coherent());
    for on in [
        Ability::Write,
        Ability::ModifiedTimes,
        Ability::SetModified,
        Ability::StableIds,
        Ability::Rename,
        Ability::AtomicRename,
        Ability::Copy,
        Ability::EmptyFolders,
        Ability::WriteIfAbsent,
        Ability::RangeReads,
        Ability::Usage,
    ] {
        assert!(abilities.has(on), "{on}");
    }
    for off in [
        // No ETag, no hash, no feed.
        Ability::VersionTags,
        Ability::ContentHash,
        Ability::ChangeFeed,
        Ability::WriteIfVersion,
        // A partial file is visible: the engine uses a temporary name.
        Ability::AtomicWrites,
        // Until a probe says otherwise, names are matched without case.
        Ability::CaseSensitive,
    ] {
        assert!(!abilities.has(off), "{off}");
    }
    assert_eq!(abilities.names, NameRules::portable());
    assert_eq!(abilities.modified_precision_ms, 1);
}

#[tokio::test]
async fn what_the_store_lacks_is_refused_without_asking_the_server() {
    let store = SmbStore::new(SmbConfig::new("127.0.0.1", "share").with_port(1));
    let missing = Some(Reason::MissingAbility);

    let feed = store.changes(None).await.unwrap_err();
    assert_eq!(
        (feed.kind(), feed.reason()),
        (ErrorKind::Unsupported, missing)
    );

    let versioned = store
        .write(
            &p("f"),
            Body::from("x"),
            WriteOptions::new().if_version(crate::Version::new("etag")),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (versioned.kind(), versioned.reason()),
        (ErrorKind::Unsupported, missing)
    );

    let no_copy = store.with_abilities(SmbStore::usual_abilities().without(Ability::Copy));
    let copy = no_copy.copy(&p("a"), &p("b")).await.unwrap_err();
    assert_eq!(
        (copy.kind(), copy.reason()),
        (ErrorKind::Unsupported, missing)
    );

    // The root is not a file, and cannot be deleted or renamed.
    let root = RelPath::root();
    assert_eq!(
        store.delete(&root).await.unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        store.rename(&root, &p("x")).await.unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        store
            .write_bytes(&root, Bytes::new())
            .await
            .unwrap_err()
            .reason(),
        Some(Reason::IsAFolder)
    );
    // A folder cannot be moved into itself; no server is asked.
    assert_eq!(
        store
            .rename(&p("outer"), &p("outer/inner/outer"))
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported
    );
    // Until probed, names are matched without case, so this is "into
    // itself" as well.
    assert_eq!(
        store
            .rename(&p("Outer"), &p("outer/inner"))
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(store.connections_made(), 0, "nothing was dialled");
}

// --- when nothing, or the wrong thing, answers (ARCHITECTURE §5.1) ------------

/// A port on this machine that nothing listens on.
async fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

fn quick(port: u16) -> SmbConfig {
    SmbConfig::new("127.0.0.1", "share")
        .with_port(port)
        .with_credentials(SmbCredentials::account("user", "password"))
        .with_connect_timeout(Duration::from_secs(2))
        .with_response_timeout(Duration::from_millis(400))
}

fn assert_waiting(error: &Error) {
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert!(error.kind().is_waiting(), "{error}");
    assert!(error.is_retryable(), "{error}");
}

#[tokio::test]
async fn a_closed_port_is_unreachable() {
    let port = closed_port().await;
    let refused = SmbStore::connect(quick(port)).await.unwrap_err();
    assert_waiting(&refused);
    // A lazy store reports the same at its first use, on every call.
    let store = SmbStore::new(quick(port));
    assert_waiting(&store.stat(&RelPath::root()).await.unwrap_err());
    assert_waiting(&store.list(&RelPath::root()).await.err().unwrap());
    assert_waiting(&store.usage().await.unwrap_err());
    assert_waiting(&store.probe().await.unwrap_err());
    assert_waiting(&list_shares(&quick(port)).await.unwrap_err());
    assert_eq!(store.connections_made(), 0);
}

#[tokio::test]
async fn a_host_that_does_not_resolve_is_unreachable() {
    // RFC 6761 reserves .invalid: it never resolves.
    let config = SmbConfig::new("no-such-host.invalid", "share")
        .with_connect_timeout(Duration::from_secs(2));
    assert_waiting(&SmbStore::connect(config).await.unwrap_err());
}

#[tokio::test]
async fn a_server_that_accepts_and_says_nothing_times_out_as_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            held.push(socket);
        }
    });
    let started = Instant::now();
    let silent = SmbStore::connect(quick(port)).await.unwrap_err();
    assert_waiting(&silent);
    assert_eq!(silent.reason(), Some(Reason::Timeout), "{silent}");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "gave up after {:?}",
        started.elapsed()
    );
    server.abort();
}

#[tokio::test]
async fn a_server_that_hangs_up_is_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            drop(socket);
        }
    });
    assert_waiting(&SmbStore::connect(quick(port)).await.unwrap_err());
    server.abort();
}

#[tokio::test]
async fn something_that_is_not_an_smb_server_is_never_a_sign_in_problem() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let _ = socket
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
            let _ = socket.shutdown().await;
        }
    });
    let wrong = SmbStore::connect(quick(port)).await.unwrap_err();
    // Either the bytes are nonsense (corrupt) or the link is no use
    // (unreachable). What it must not do is ask the user for a password,
    // or claim a file is missing.
    assert!(
        matches!(wrong.kind(), ErrorKind::Corrupt | ErrorKind::Unreachable),
        "{wrong}"
    );
    server.abort();
}

#[tokio::test]
async fn both_addresses_are_tried_before_giving_up() {
    let (home, away) = (closed_port().await, closed_port().await);
    let config = quick(home).with_away_address(SmbAddress::new("127.0.0.1").with_port(away));
    let refused = SmbStore::connect(config).await.unwrap_err();
    assert_waiting(&refused);
    // The failure named is the last one tried: the away address.
    assert!(
        refused.message().contains(&away.to_string()),
        "{}",
        refused.message()
    );
}

#[tokio::test]
async fn callers_queued_behind_a_failed_dial_share_its_answer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            held.push(socket);
        }
    });
    let store = SmbStore::new(quick(port).with_response_timeout(Duration::from_millis(600)));
    let started = Instant::now();
    let root = RelPath::root();
    let results = futures_util::future::join_all((0..6).map(|_| store.stat(&root))).await;
    for result in results {
        assert_waiting(&result.unwrap_err());
    }
    // Six callers, one timeout: not six in a row.
    assert!(
        started.elapsed() < Duration::from_millis(600 * 3),
        "six calls took {:?}",
        started.elapsed()
    );
    server.abort();
}

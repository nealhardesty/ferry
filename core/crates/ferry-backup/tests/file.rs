//! Writing and reading the file, and what a hostile one can do: nothing.

// A skipped test says so.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use ferry_backup::*;
use proptest::prelude::*;
use serde_json::{Value, json};

const COST: Cost = Cost::for_tests();

fn made_by() -> MadeBy {
    MadeBy {
        version: "0.0.0".to_owned(),
        device_name: Some("Test Phone".to_owned()),
        device_kind: DeviceKind::Ios,
    }
}

fn location(id: u32, kind: &str) -> Location {
    Location {
        id,
        kind: kind.to_owned(),
        name: format!("Folder {id}"),
        connection: None,
        vault: None,
        path: None,
        was: None,
        origin: None,
        parent: None,
        parent_path: None,
    }
}

/// One of everything.
fn full(with_secrets: bool) -> Setup {
    let secret = |text: &str| with_secrets.then(|| Secret::new(text.to_owned()));
    let mut setup = Setup::new(1_798_800_000_000, made_by(), with_secrets);
    setup
        .google_client_ids
        .insert("ios".to_owned(), "synthetic-ios-id".to_owned());
    setup
        .settings
        .insert("sync.trash_days".to_owned(), json!(7));
    setup.accounts.push(Account {
        id: 1,
        kind: "google".to_owned(),
        name: "Drive".to_owned(),
        login: Some("ann@example.com".to_owned()),
        scopes: vec!["drive".to_owned()],
        commit_email: None,
        token: secret("token-secret"),
        client: secret("client-secret"),
    });
    setup.connections.push(Connection {
        id: 1,
        kind: "ssh".to_owned(),
        name: "Server".to_owned(),
        settings: json!({ "host": "server.example" }),
        account: None,
        asks: Some(AskedKind::SshKey),
        secret: secret("private-key-secret"),
    });
    setup.locations = vec![
        Location {
            was: Some("Ferry/Photos".to_owned()),
            origin: Some("0123456789abcdef-1".to_owned()),
            ..location(1, "device")
        },
        Location {
            connection: Some(1),
            path: Some("home/photos".to_owned()),
            ..location(2, "remote")
        },
        Location {
            vault: Some(1),
            path: Some(String::new()),
            ..location(3, "vault")
        },
    ];
    setup.vaults.push(Vault {
        id: 1,
        name: "Papers".to_owned(),
        location: 2,
        lock_after_secs: None,
        keep_password: true,
        unattended: false,
        password: secret("vault-secret"),
    });
    setup.syncs.push(Sync {
        id: 1,
        name: "Photos".to_owned(),
        hub: 1,
        targets: vec![SyncTarget {
            location: 2,
            enabled: true,
        }],
        mode: "two_way".to_owned(),
        conflict_rule: "keep_both".to_owned(),
        triggers: json!(["manual"]),
        conditions: None,
        filter: "*.tmp\n".to_owned(),
        include_git: false,
        max_file_size: Some(5),
        oldest_modified_ms: None,
        mobile_max_size: None,
        guard_percent: 25,
        trash_days: 30,
        use_trash: true,
        review_first_run: false,
        was_on: true,
        exclusions: vec![Exclusion {
            path: "raw".to_owned(),
            kind: "folder".to_owned(),
            target: Some(2),
        }],
    });
    setup.favorites.push(Favorite {
        location: 2,
        path: "a".to_owned(),
        kind: "folder".to_owned(),
        name: "a".to_owned(),
    });
    setup.shares.push(Share {
        location: 1,
        path: "site".to_owned(),
        is_file: false,
        name: "site".to_owned(),
        kind: "site".to_owned(),
        access: "password".to_owned(),
        allow_upload: false,
        webdav: false,
        hidden_files: false,
        is_home: true,
        expires_at_ms: None,
        secret: secret("share-secret"),
    });
    setup.repositories.push(Repository {
        name: "notes".to_owned(),
        address: "https://git.example/ann/notes.git".to_owned(),
        branch: "main".to_owned(),
        account: None,
        user_name: Some("ann".to_owned()),
        own_token: true,
        token: secret("repo-secret"),
        pinned_certificate: None,
    });
    setup.will_be_asked_for = setup.asked_for();
    setup
}

#[test]
fn what_is_written_is_read_back() {
    for with_secrets in [false, true] {
        let setup = full(with_secrets);
        for passphrase in [None, Some("correct horse")] {
            let bytes = write(&setup, passphrase, COST).unwrap();
            assert_eq!(is_encrypted(&bytes), passphrase.is_some());
            let opened = read(&bytes, passphrase).unwrap();
            assert_eq!(opened.encrypted, passphrase.is_some());
            assert_eq!(opened.setup, setup);
        }
    }
}

#[test]
fn without_secrets_the_file_holds_none_and_names_each() {
    let bytes = write(&full(false), None, COST).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(!text.contains("-secret"), "{text}");
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        value["will_be_asked_for"],
        json!([
            { "kind": "sign_in", "name": "Drive" },
            { "kind": "ssh_key", "name": "Server" },
            { "kind": "vault_password", "name": "Papers" },
            { "kind": "share_password", "name": "site" },
            { "kind": "token", "name": "notes" },
        ])
    );
    assert!(full(true).asked_for().is_empty());
}

#[test]
fn secrets_are_never_printed() {
    let shown = format!("{:?}", full(true));
    assert!(!shown.contains("-secret"), "{shown}");
}

#[test]
fn an_encrypted_file_shows_nothing_and_needs_its_own_passphrase() {
    let bytes = write(&full(true), Some("correct horse"), COST).unwrap();
    for shown in ["-secret", "Photos", "server.example"] {
        assert!(!bytes.windows(shown.len()).any(|at| at == shown.as_bytes()));
    }
    let wrong = |passphrase| read(&bytes, passphrase).unwrap_err();
    assert_eq!(wrong(None), ReadError::PassphraseNeeded);
    assert_eq!(wrong(Some("")), ReadError::PassphraseNeeded);
    assert_eq!(wrong(Some("correct horse ")), ReadError::PassphraseWrong);
    assert_eq!(
        write(&full(true), Some(""), COST).unwrap_err(),
        WriteError::EmptyPassphrase
    );
}

#[test]
fn a_changed_or_shortened_encrypted_file_is_damaged() {
    let bytes = write(&full(true), Some("p"), COST).unwrap();
    let mut changed = bytes.to_vec();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    for broken in [&changed[..], &bytes[..last], &bytes[..bytes.len() / 2]] {
        assert!(matches!(
            read(broken, Some("p")).unwrap_err(),
            ReadError::Damaged(_)
        ));
    }
}

#[test]
fn a_file_may_not_ask_for_more_work_than_a_phone_can_do() {
    let bytes = write(&full(true), Some("p"), COST).unwrap();
    let end = bytes.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    let line = bytes[end..].iter().position(|byte| *byte == b'\n').unwrap() + end;
    let header = std::str::from_utf8(&bytes[..line]).unwrap();
    assert!(header.ends_with(" 2"), "{header}");
    for cost in ["19", "40", "63"] {
        let mut costly = bytes[..line - 1].to_vec();
        costly.extend_from_slice(cost.as_bytes());
        costly.extend_from_slice(&bytes[line..]);
        assert_eq!(
            read(&costly, Some("p")).unwrap_err(),
            ReadError::TooCostly,
            "{cost}"
        );
    }
}

fn changed(change: impl FnOnce(&mut Value)) -> Result<Opened, ReadError> {
    let mut value = serde_json::to_value(full(false)).unwrap();
    change(&mut value);
    read(&serde_json::to_vec(&value).unwrap(), None)
}

#[test]
fn a_newer_format_is_refused_whatever_else_is_in_it() {
    assert_eq!(
        changed(|value| value["format"] = json!(2)).unwrap_err(),
        ReadError::TooNew { format: 2 }
    );
    assert_eq!(
        read(br#"{"ferry":"configuration","format":99,"syncs":7}"#, None).unwrap_err(),
        ReadError::TooNew { format: 99 }
    );
    // And something added to this one is passed over.
    assert!(changed(|value| value["something_new"] = json!([1])).is_ok());
}

#[test]
fn what_is_no_backup_is_told_from_a_damaged_one() {
    for other in [
        &b""[..],
        b"hello",
        b"{}",
        b"[1,2]",
        b"\x89PNG\r\n",
        br#"{"ferry":"something","format":1}"#,
        br#"{"format":1}"#,
        b"age-encryption.org/v1\n-> X25519 abc\n",
    ] {
        let error = read(other, Some("p")).unwrap_err();
        assert!(
            matches!(error, ReadError::NotABackup | ReadError::Damaged(_)),
            "{error:?}"
        );
    }
    let text = write(&full(false), None, COST).unwrap();
    assert!(matches!(
        read(&text[..text.len() / 2], None).unwrap_err(),
        ReadError::Damaged(_)
    ));
    assert_eq!(
        read(&vec![b' '; MAX_BYTES + 1], None).unwrap_err(),
        ReadError::TooLarge
    );
}

#[test]
fn references_paths_and_lengths_are_checked() {
    let damaged = |what: &str, change: fn(&mut Value)| {
        let error = changed(change).unwrap_err();
        assert!(matches!(error, ReadError::Damaged(_)), "{what}: {error:?}");
    };
    damaged("dangling location", |v| v["syncs"][0]["hub"] = json!(9));
    damaged("dangling account", |v| {
        v["connections"][0]["account"] = json!(9)
    });
    damaged("one folder twice", |v| v["syncs"][0]["hub"] = json!(2));
    damaged("no target", |v| v["syncs"][0]["targets"] = json!([]));
    damaged("a way out", |v| v["locations"][1]["path"] = json!("../etc"));
    damaged("a whole path", |v| {
        v["locations"][1]["path"] = json!("/etc")
    });
    damaged("exclusion out", |v| {
        v["syncs"][0]["exclusions"][0]["path"] = json!("a/../../b");
    });
    damaged("number twice", |v| v["locations"][1]["id"] = json!(1));
    damaged("kind", |v| v["locations"][0]["kind"] = json!("moon"));
    damaged("kind mismatch", |v| {
        v["locations"][0]["connection"] = json!(1)
    });
    damaged("control character", |v| {
        v["syncs"][0]["name"] = json!("a\nb")
    });
    damaged("long name", |v| {
        v["vaults"][0]["name"] = json!("x".repeat(MAX_NAME + 1));
    });
    damaged("long value", |v| {
        v["connections"][0]["settings"] = json!({ "a": "x".repeat(MAX_TEXT + 1) });
    });
    // The vault is in its own inside.
    damaged("circle", |v| v["vaults"][0]["location"] = json!(3));
    damaged("parent of itself", |v| {
        v["locations"][0]["parent"] = json!(1);
        v["locations"][0]["parent_path"] = json!("a");
    });
}

#[test]
fn a_mistake_in_the_file_never_quotes_it() {
    let text = r#"{"ferry":"configuration","format":1,"made_at_ms":"hunter2-value"}"#;
    let error = read(text.as_bytes(), None).unwrap_err();
    assert!(!format!("{error} {error:?}").contains("hunter2"));
}

#[test]
fn names_of_copies_sort_by_time_and_only_own_old_ones_go() {
    let at = |day, hour| Stamp {
        year: 2027,
        month: 1,
        day,
        hour,
        minute: 5,
        second: 9,
    };
    let mark = "3fa9c1d2";
    let name = file_name(Some("Ann\u{2019}s iPhone (new)"), mark, at(1, 9), true);
    assert_eq!(
        name,
        "ferry-backup-anns-iphone-new-3fa9c1-20270101-090509.json.age"
    );
    assert_eq!(
        file_name(Some("\u{96fb}\u{8a71}"), mark, at(1, 9), false),
        "ferry-backup-device-3fa9c1-20270101-090509.json"
    );
    let mut names: Vec<String> = (1..=7)
        .map(|day| file_name(Some("Ann"), mark, at(day, 1), day % 2 == 0))
        .collect();
    // Renamed since, another device, and files that only look like it.
    names.push(file_name(Some("Ben"), mark, at(8, 1), false));
    let others = [
        file_name(Some("Ann"), "ffffff", at(1, 1), false),
        "ferry-backup-ann-3fa9c1-20270101.json".to_owned(),
        "ferry-backup-ann-3fa9c1-20270101-09050x.json".to_owned(),
        "holiday.json".to_owned(),
        "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}.json".to_owned(),
    ];
    names.extend(others.clone());
    let old = old_copies(&names, mark, 5);
    assert_eq!(old.len(), 3);
    for day in 1..=3 {
        assert!(
            old.iter()
                .any(|name| name.contains(&format!("2027010{day}")))
        );
    }
    assert!(others.iter().all(|other| !old.contains(other)));
    assert_eq!(old_copies(&names, mark, 0).len(), 7, "one always stays");
    assert!(old_copies(&names, "", 1).is_empty());
}

/// The standard `age` tool, if there is one: `FERRY_AGE` or on the path.
fn age_tool() -> Option<std::path::PathBuf> {
    let named = std::env::var_os("FERRY_AGE").map(std::path::PathBuf::from);
    let on_path = || {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|folder| folder.join("age"))
            .find(|file| file.is_file())
    };
    named.or_else(on_path)
}

/// Runs `age` on a terminal of its own, where it asks for the passphrase:
/// it takes one from nowhere else.
fn with_terminal(tool: &std::path::Path, args: &str, times: usize) -> std::process::Output {
    let script = format!(
        "set timeout 60\nspawn -noecho {} {args}\n{}expect eof\nlassign [wait] a b c status\nexit $status\n",
        tool.display(),
        "expect -re {(?i)passphrase.*: }\nsend \"correct horse\\r\"\n".repeat(times),
    );
    std::process::Command::new("expect")
        .args(["-c", &script])
        .output()
        .unwrap()
}

#[test]
fn the_standard_age_tool_opens_it_and_ferry_opens_what_the_tool_writes() {
    let has_expect = std::process::Command::new("expect")
        .arg("-v")
        .output()
        .is_ok();
    let (Some(tool), true) = (age_tool(), has_expect) else {
        eprintln!(
            "SKIPPED: needs the age tool (https://age-encryption.org, or FERRY_AGE=path) and expect"
        );
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let setup = full(true);
    let file = dir.path().join("backup.json.age");
    let plain = dir.path().join("plain.json");
    // As the apps write it, at its full cost.
    std::fs::write(
        &file,
        write(&setup, Some("correct horse"), Cost::USUAL).unwrap(),
    )
    .unwrap();
    let ran = with_terminal(
        &tool,
        &format!("-d -o {} {}", plain.display(), file.display()),
        1,
    );
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stdout)
    );
    let text = std::fs::read(&plain).unwrap();
    assert_eq!(read(&text, None).unwrap().setup, setup);

    let back = dir.path().join("back.age");
    let ran = with_terminal(
        &tool,
        &format!("-p -o {} {}", back.display(), plain.display()),
        2,
    );
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stdout)
    );
    let opened = read(&std::fs::read(&back).unwrap(), Some("correct horse")).unwrap();
    assert_eq!(opened.setup, setup);
}

/// Any JSON, a few levels deep.
fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        // Halves: what JSON keeps exactly.
        any::<i32>().prop_map(|number| Value::from(f64::from(number) / 2.0)),
        ".{0,12}".prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 24, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
            prop::collection::btree_map("[a-z_]{0,8}", inner, 0..5)
                .prop_map(|map| Value::Object(map.into_iter().collect())),
        ]
    })
}

/// Every place in a value, as a JSON pointer.
fn places(value: &Value, at: &str, into: &mut Vec<String>) {
    into.push(at.to_owned());
    match value {
        Value::Array(list) => {
            for (index, item) in list.iter().enumerate() {
                places(item, &format!("{at}/{index}"), into);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                let key = key.replace('~', "~0").replace('/', "~1");
                places(item, &format!("{at}/{key}"), into);
            }
        }
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_bytes_are_answered_without_a_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..400),
        encrypted in any::<bool>(),
    ) {
        let mut all = if encrypted { b"age-encryption.org/v1\n-> scrypt ".to_vec() } else { Vec::new() };
        all.extend(bytes);
        let _ = read(&all, Some("p"));
    }

    #[test]
    fn a_damaged_byte_is_answered_without_a_panic(
        at in any::<prop::sample::Index>(),
        byte in any::<u8>(),
        cut in any::<prop::sample::Index>(),
        sealed in any::<bool>(),
    ) {
        let mut bytes = write(&full(true), sealed.then_some("p"), COST).unwrap().to_vec();
        let at = at.index(bytes.len());
        bytes[at] = byte;
        let _ = read(&bytes, Some("p"));
        bytes.truncate(cut.index(bytes.len()));
        let _ = read(&bytes, Some("p"));
    }

    /// One place in a good file replaced by anything: it is refused, or it
    /// is a file that can be written and read again.
    #[test]
    fn a_file_with_anything_anywhere_is_refused_or_whole(
        place in any::<prop::sample::Index>(),
        new in any_json(),
    ) {
        let mut value = serde_json::to_value(full(true)).unwrap();
        let mut all = Vec::new();
        places(&value, "", &mut all);
        *value.pointer_mut(place.get(&all)).unwrap() = new;
        if let Ok(opened) = read(&serde_json::to_vec(&value).unwrap(), None) {
            let again = write(&opened.setup, None, COST).unwrap();
            prop_assert_eq!(read(&again, None).unwrap().setup, opened.setup);
        }
    }

    #[test]
    fn names_of_copies_are_safe_and_found_again(device in ".{0,60}", day in 1_u32..29) {
        let at = Stamp { year: 2027, month: 2, day, hour: 0, minute: 0, second: 0 };
        let name = file_name(Some(&device), "abcdef12", at, false);
        prop_assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'));
        let newer = file_name(Some(&device), "abcdef12", Stamp { day: 30, ..at }, true);
        let mine = vec![name.clone(), newer];
        prop_assert_eq!(old_copies(&mine, "abcdef12", 1), vec![name]);
    }
}

use ferry_ffi::{
    ConflictRule, ConnectionSettings, S3Settings, SmbSettings, SmbSignIn, SyncMode, SyncTrigger,
};
use proptest::collection::{btree_map, vec};
use proptest::prelude::*;

use super::*;
use crate::place::Place;
use crate::setup::{Connection, Sync, Vault};

fn home() -> Home {
    Home::new(Some("/home/sam"))
}

// ------------------------------------------------------ generated setups

fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        "[A-Z][a-z]{1,6}",
        "[a-z]{1,4} [a-z]{1,4}",
        Just("with \"quotes\" and \\".to_owned()),
        Just("Ferien, größer".to_owned()),
        Just("a.b".to_owned()),
        Just("#1".to_owned()),
    ]
}

fn word() -> impl Strategy<Value = String> {
    prop_oneof!["[a-z]{1,8}", Just("it's # \"this\"".to_owned())]
}

fn connection() -> impl Strategy<Value = Connection> {
    let smb = (word(), proptest::option::of(word()), 1..u16::MAX).prop_map(|(host, user, port)| {
        ConnectionSettings::Smb {
            smb: SmbSettings {
                host,
                away_host: None,
                port,
                share: String::new(),
                user,
                domain: None,
                sign_in: SmbSignIn::Account,
            },
        }
    });
    let s3 =
        (word(), word(), any::<bool>()).prop_map(|(bucket, id, style)| ConnectionSettings::S3 {
            s3: S3Settings {
                endpoint: None,
                region: None,
                bucket,
                prefix: None,
                access_key_id: id,
                virtual_host_style: style,
            },
        });
    prop_oneof![smb, s3].prop_map(|settings| Connection {
        settings,
        account: None,
    })
}

fn trigger() -> impl Strategy<Value = SyncTrigger> {
    prop_oneof![
        Just(SyncTrigger::Manual),
        Just(SyncTrigger::OnOpen),
        (1_u32..90).prop_map(|delay_secs| SyncTrigger::OnChange { delay_secs }),
        (15_u32..9000).prop_map(|minutes| SyncTrigger::Every { minutes }),
        (0_u8..24, 0_u8..60).prop_map(|(hour, minute)| SyncTrigger::Daily { hour, minute }),
        Just(SyncTrigger::Cron {
            expr: "0 3 * * 0".to_owned()
        }),
    ]
}

fn sync() -> impl Strategy<Value = (usize, Sync)> {
    (
        any::<usize>(),
        "[a-m]{1,6}",
        "[n-z]{1,6}",
        proptest::sample::select(vec![SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly]),
        vec(trigger(), 0..4),
        vec(word(), 0..4),
        (
            any::<bool>(),
            0_u8..=100,
            proptest::option::of(0_u64..1 << 40),
        ),
        proptest::option::of(vec(word(), 0..3)),
    )
        .prop_map(
            |(at, one, two, mode, when, skip, (on, guard, size), computers)| {
                let folders = vec![
                    Place::Here(format!("/home/sam/{one}")),
                    Place::Here(format!("/mnt/{two}")),
                ];
                let mut sync = Sync::new(folders, mode);
                sync.when = when;
                sync.skip = skip;
                sync.enabled = on;
                sync.guard_percent = guard;
                sync.max_file_size = size;
                sync.computers = computers;
                sync.conflicts = ConflictRule::NewestWins;
                (at, sync)
            },
        )
}

fn setup() -> impl Strategy<Value = Setup> {
    (
        btree_map(name(), connection(), 0..4),
        btree_map(name(), "[a-z]{1,6}", 0..3),
        btree_map(name(), any::<bool>(), 0..3),
        btree_map(name(), sync(), 0..5),
    )
        .prop_map(|(connections, locations, vaults, syncs)| {
            let mut setup = Setup {
                connections,
                ..Setup::default()
            };
            for (name, path) in locations {
                if !setup.connections.contains_key(&name) {
                    setup
                        .locations
                        .insert(name, Place::Here(format!("/srv/{path}")));
                }
            }
            let connections: Vec<String> = setup.connections.keys().cloned().collect();
            for (name, stored) in vaults {
                if !setup.connections.contains_key(&name) && !setup.locations.contains_key(&name) {
                    let within = match connections.first() {
                        Some(connection) => Place::In {
                            name: connection.clone(),
                            path: "deep/vault".to_owned(),
                        },
                        None => Place::Here("/home/sam/vault".to_owned()),
                    };
                    setup.vaults.insert(name, Vault { within, stored });
                }
            }
            for (name, (at, mut sync)) in syncs {
                let places: Vec<&String> = connections
                    .iter()
                    .chain(setup.locations.keys())
                    .chain(setup.vaults.keys())
                    .collect();
                if !places.is_empty() {
                    sync.folders[1] = Place::In {
                        name: places[at % places.len()].clone(),
                        path: if at % 3 == 0 {
                            String::new()
                        } else {
                            "in it".to_owned()
                        },
                    };
                }
                setup.syncs.insert(name, sync);
            }
            setup
        })
}

/// The setup as `ferry` writes it, with a person's comments and blank lines
/// put in. Each comment says which table it stands in, or belongs to.
fn written(setup: &Setup, marks: &[u8]) -> (String, Vec<(String, Option<String>)>) {
    let plain = change(
        "",
        &difference(&Setup::default(), setup, &BTreeMap::new(), &home()),
        &home(),
    )
    .unwrap();
    let mut text = String::new();
    let mut comments = Vec::new();
    let mut table: Option<String> = None;
    for (number, line) in plain.lines().enumerate() {
        let mark = marks[number % marks.len()];
        if line.starts_with('[') {
            // Apart from a table: nobody's. Directly above it: its own.
            if mark & 1 != 0 {
                let comment = format!("# alone {number}");
                text.push_str(&format!("\n\n{comment}\n\n"));
                comments.push((comment, None));
            }
            table = Some(line.to_owned());
            if mark & 2 != 0 {
                let comment = format!("#above {number}   ");
                text.push_str(&format!("{comment}\n"));
                comments.push((comment, table.clone()));
            }
        }
        text.push_str(line);
        if mark & 4 != 0 && !line.is_empty() && !line.starts_with('#') {
            let comment = format!("  # beside {number}");
            text.push_str(&comment);
            comments.push((comment, table.clone()));
        }
        text.push('\n');
    }
    text.push_str("# at the end, without a line end");
    comments.push(("# at the end, without a line end".to_owned(), None));
    (text, comments)
}

fn header_of(kind: Kind, name: &str) -> String {
    let mut document = DocumentMut::new();
    let mut parent = Table::new();
    parent.set_implicit(true);
    parent.insert(name, Item::Table(Table::new()));
    document.insert(kind.word(), Item::Table(parent));
    document.to_string().trim().to_owned()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// Whatever is changed into whatever: the file says it afterwards, and
    /// a comment goes only with what it was about.
    #[test]
    fn any_change_says_what_is_meant_and_keeps_the_comments(
        before in setup(),
        after in setup(),
        keep in any::<u8>(),
        marks in vec(any::<u8>(), 1..40),
        windows in any::<bool>(),
    ) {
        // Much of what was there stays, as in life.
        let mut after = after;
        for (at, (name, sync)) in before.syncs.iter().enumerate() {
            let places_stay = sync.folders.iter().all(|place| match place {
                Place::In { name, .. } => {
                    after.connections.contains_key(name)
                        || after.locations.contains_key(name)
                        || after.vaults.contains_key(name)
                }
                Place::Here(_) => true,
            });
            if keep >> (at % 8) & 1 == 1 && places_stay {
                let mut sync = sync.clone();
                if at % 2 == 0 {
                    sync.skip.insert(0, "new first".to_owned());
                    sync.enabled = !sync.enabled;
                }
                after.syncs.insert(name.clone(), sync);
            }
        }
        let (text, comments) = written(&before, &marks);
        let text = if windows { text.replace('\n', "\r\n") } else { text };
        prop_assert_eq!(&read(&text, &home()).unwrap(), &before);
        let edits = difference(&before, &after, &BTreeMap::new(), &home());
        let new = change(&text, &edits, &home()).unwrap();
        prop_assert_eq!(&read(&new, &home()).unwrap(), &after);
        if edits.is_empty() {
            prop_assert_eq!(&new, &text);
        }

        let gone: Vec<String> = edits
            .iter()
            .filter_map(|edit| match edit {
                Edit::Remove(kind, name) | Edit::Set(kind, name, _, None) => {
                    Some(header_of(*kind, name))
                }
                _ => None,
            })
            .collect();
        let mut from = 0;
        for (comment, of) in &comments {
            if of.as_ref().is_some_and(|of| gone.contains(of)) {
                continue;
            }
            let found = new[from..].find(comment.as_str());
            prop_assert!(found.is_some(), "{comment:?} is gone, or not in its place:\n{new}");
            from += found.unwrap() + comment.len();
        }
        // The line ends are all of one kind, as they were.
        prop_assert_eq!(new.matches('\n').count(), if windows { new.matches("\r\n").count() } else { new.matches('\n').count() });
    }

    /// Reading never panics, whatever it is given.
    #[test]
    fn any_damage_is_read_or_refused(
        before in setup(),
        cut in any::<prop::sample::Index>(),
        noise in vec(any::<u8>(), 0..6),
    ) {
        let (text, _) = written(&before, &[0]);
        let mut bytes = text.into_bytes();
        let at = cut.index(bytes.len());
        bytes.splice(at..(at + noise.len()).min(bytes.len()), noise);
        let _ = read(&String::from_utf8_lossy(&bytes), &home());
        bytes.truncate(at);
        let _ = read(&String::from_utf8_lossy(&bytes), &home());
    }
}

// ------------------------------------------------------------- by hand

const BY_HAND: &str = "\
version = 1

# The one in the cellar.
[connection.NAS] # old
kind = 'smb'
address = \"nas.local\"   # since March

# ---- pictures ----

# Mine and everybody's.
[sync.Photos]
folders = [
  \"~/Pictures\",   # the library
  \"NAS:photos\",
]
mode = \"two-way\"
# when = [\"02:00\"]

[sync.Papers]
folders = [\"~/Papers\", \"NAS:papers\"]
mode = \"mirror\"
# The end.
";

fn edited(edits: &[Edit]) -> String {
    change(BY_HAND, edits, &home()).unwrap()
}

#[test]
fn one_change_is_one_line() {
    let new = edited(&[Edit::Set(
        Kind::Connection,
        "NAS".into(),
        "address",
        Some("10.0.0.2".into()),
    )]);
    assert_eq!(
        new,
        BY_HAND.replace("\"nas.local\"   #", "\"10.0.0.2\"   #")
    );
    let new = edited(&[Edit::Set(
        Kind::Sync,
        "Photos".into(),
        "folders",
        Some(Value::List(vec![
            "~/Pictures".into(),
            "NAS:family".into(),
            "/mnt/usb".into(),
        ])),
    )]);
    assert_eq!(
        new,
        BY_HAND.replace(
            "  \"NAS:photos\",\n",
            "  \"NAS:family\",\n  \"/mnt/usb\",\n"
        )
    );
}

#[test]
fn a_list_keeps_what_stands_beside_its_entries() {
    let folders = |list: &[&str]| {
        edited(&[Edit::Set(
            Kind::Sync,
            "Photos".into(),
            "folders",
            Some(Value::List(
                list.iter().map(|one| (*one).to_owned()).collect(),
            )),
        )])
    };
    let new = folders(&["~/Pictures", "~/Other"]);
    assert_eq!(new, BY_HAND.replace("\"NAS:photos\"", "\"~/Other\""));
    let new = folders(&["/first", "~/Pictures", "NAS:photos"]);
    assert_eq!(
        new,
        BY_HAND.replace("  \"~/Pictures\"", "  \"/first\",\n  \"~/Pictures\"")
    );
    let mut document: DocumentMut = "a = [\n  \"x\", # x\n  \"y\", # y\n  \"z\" # z\n]\n"
        .parse()
        .unwrap();
    let array = document["a"].as_array_mut().unwrap();
    set_list(array, &["x".to_owned(), "z".to_owned()]);
    let text = document.to_string();
    assert!(
        text.contains("\"x\", # x") && text.contains("# y") && text.contains("\"z\" # z"),
        "{text}"
    );
}

#[test]
fn a_new_name_is_followed_everywhere() {
    let new = edited(&[Edit::Rename(
        Kind::Connection,
        "NAS".into(),
        "Cellar 1".into(),
    )]);
    assert_eq!(
        new,
        BY_HAND
            .replace("[connection.NAS]", "[connection.\"Cellar 1\"]")
            .replace("NAS:", "Cellar 1:")
    );
}

#[test]
fn what_goes_takes_only_its_own_comments() {
    let new = edited(&[Edit::Remove(Kind::Sync, "Photos".into())]);
    assert!(new.contains("# ---- pictures ----\n"), "{new}");
    assert!(
        !new.contains("Mine and") && !new.contains("the library"),
        "{new}"
    );
    assert!(
        new.contains("[sync.Papers]") && new.ends_with("# The end.\n"),
        "{new}"
    );
    let new = edited(&[Edit::Remove(Kind::Sync, "Papers".into())]);
    assert!(new.contains("# when = [\"02:00\"]\n"), "{new}");
    assert!(new.ends_with("# The end.\n"), "{new}");
}

#[test]
fn a_change_that_would_leave_a_mistake_is_not_written() {
    let result = change(
        BY_HAND,
        &[Edit::Remove(Kind::Connection, "NAS".into())],
        &home(),
    );
    assert_eq!(result, Err(NotWritten::Unclear));
}

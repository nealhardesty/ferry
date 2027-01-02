//! Tests of the handle itself: opening, migrating, the schema's shape, and
//! sharing between threads.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::Connection;

use crate::db::{APPLICATION_ID, Db, OpenOptions};
use crate::error::Error;
use crate::migrate::{self, MIGRATIONS, Migration, SCHEMA_VERSION};
use crate::snapshot::SnapshotChange;
use crate::syncs::tests::{entry, fixture};
use crate::testutil::TempDir;

/// Every table ARCHITECTURE §8 lists. Adding one there adds it here.
const TABLES: &[&str] = &[
    "account",
    "change_cursor",
    "conflict",
    "connection",
    "exclusion",
    "favourite",
    "folder_view",
    "listing_cache",
    "location",
    "meta",
    "notice",
    "reading_bookmark",
    "reading_place",
    "recent",
    "repo",
    "run",
    "run_item",
    "run_pair",
    "scan_entry",
    "scan_state",
    "server_log",
    "setting",
    "share",
    "skipped_folder",
    "snapshot_entry",
    "sync",
    "sync_issue",
    "sync_pair",
    "system_transfer",
    "thumb",
    "transfer",
    "trash_entry",
    "vault",
];

fn pragma_i64(db: &Db, name: &str) -> i64 {
    db.read(|c| Ok(c.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))?))
        .unwrap()
}

#[test]
fn a_new_file_is_created_in_write_ahead_mode_with_the_whole_schema() {
    let dir = TempDir::new("open");
    let path = dir.path().join("nested/folders/ferry.db");
    let db = Db::open(&path).unwrap();
    assert_eq!(db.path(), Some(path.as_path()));
    let report = db.open_report();
    assert!(report.created);
    assert_eq!(
        (report.schema_before, report.schema_now),
        (0, SCHEMA_VERSION)
    );
    assert!(
        report.backups.is_empty(),
        "a new file has nothing to copy aside"
    );

    let stats = db.stats().unwrap();
    assert_eq!(stats.schema_version, SCHEMA_VERSION);
    assert_eq!(stats.journal_mode, "wal");
    assert!(stats.sqlite_version.starts_with("3."));
    assert!(
        stats.file_bytes > 0 && stats.page_size >= 4096 && stats.data_bytes >= stats.file_bytes
    );
    let names: Vec<&str> = stats.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, TABLES, "exactly the tables of ARCHITECTURE §8");
    assert_eq!(stats.rows("meta"), 2);
    assert_eq!(stats.rows("no_such_table"), 0);

    assert_eq!(pragma_i64(&db, "application_id"), APPLICATION_ID);
    assert_eq!(pragma_i64(&db, "foreign_keys"), 1, "on for readers");
    assert_eq!(
        db.write(|tx| Ok(tx.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        1
    );
    assert_eq!(
        db.write(|tx| Ok(tx.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        1
    );
    assert!(db.integrity_check().unwrap().is_ok());
    assert!(db.quick_check().unwrap().is_ok());
    assert!(format!("{db:?}").contains("ferry.db"));
}

#[test]
fn what_was_written_is_there_when_the_file_is_opened_again() {
    let dir = TempDir::new("reopen");
    let path = dir.path().join("ferry.db");
    let (device, pair) = {
        let db = Db::open(&path).unwrap();
        let (_, pair) = fixture(&db);
        db.apply_snapshot_changes(pair.id, &[SnapshotChange::Put(entry("a", 1))])
            .unwrap();
        (db.device_id().unwrap(), pair.id)
    };
    let db = Db::open(&path).unwrap();
    let report = db.open_report();
    assert!(!report.created);
    assert_eq!(
        (report.schema_before, report.schema_now),
        (SCHEMA_VERSION, SCHEMA_VERSION)
    );
    assert_eq!(
        db.device_id().unwrap(),
        device,
        "the device ID is made once"
    );
    assert_eq!(db.load_snapshot(pair).unwrap(), vec![entry("a", 1)]);
}

#[test]
fn a_file_that_is_not_ferrys_is_refused_untouched() {
    let dir = TempDir::new("foreign");
    let path = dir.path().join("other.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE theirs (x); INSERT INTO theirs VALUES (1);")
            .unwrap();
    }
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        Db::open(&path),
        Err(Error::NotFerry { found: 0, .. })
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before, "not a byte changed");

    let text = dir.path().join("notes.txt");
    std::fs::write(
        &text,
        "this is not a database at all, but it is long enough to have a header",
    )
    .unwrap();
    assert!(matches!(Db::open(&text), Err(Error::Sqlite(_))));
}

#[test]
fn a_file_from_a_newer_build_is_refused_untouched() {
    let dir = TempDir::new("newer");
    let path = dir.path().join("ferry.db");
    drop(Db::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
    }
    match Db::open(&path) {
        Err(Error::SchemaTooNew { found, supported }) => {
            assert_eq!((found, supported), (SCHEMA_VERSION + 1, SCHEMA_VERSION));
        }
        other => panic!("expected SchemaTooNew, got {other:?}"),
    }
    let conn = Connection::open(&path).unwrap();
    let version: u32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION + 1);
}

fn with_later(extra: &[Migration]) -> Vec<Migration> {
    MIGRATIONS
        .iter()
        .copied()
        .chain(extra.iter().copied())
        .collect()
}

const ADD_COLUMN: Migration = Migration {
    version: SCHEMA_VERSION + 1,
    name: "test_add_column",
    sql: "ALTER TABLE sync ADD COLUMN colour TEXT; UPDATE sync SET colour = 'teal';",
    rebuilds_tables: false,
};

const REBUILD: Migration = Migration {
    version: SCHEMA_VERSION + 2,
    name: "test_rebuild",
    sql: "CREATE TABLE setting_new (key TEXT NOT NULL PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL, \
          note TEXT) STRICT, WITHOUT ROWID; \
          INSERT INTO setting_new (key, value, updated_at) SELECT key, value, updated_at FROM setting; \
          DROP TABLE setting; ALTER TABLE setting_new RENAME TO setting;",
    rebuilds_tables: true,
};

const BROKEN: Migration = Migration {
    version: SCHEMA_VERSION + 3,
    name: "test_broken",
    sql: "ALTER TABLE sync ADD COLUMN halfway TEXT; INSERT INTO no_such_table VALUES (1);",
    rebuilds_tables: false,
};

fn columns(path: &Path, table: &str) -> BTreeSet<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn migrations_run_forward_one_by_one_with_a_copy_before_each() {
    let dir = TempDir::new("migrate");
    let path = dir.path().join("ferry.db");
    let pair = {
        let db = Db::open(&path).unwrap();
        let (_, pair) = fixture(&db);
        db.apply_snapshot_changes(pair.id, &[SnapshotChange::Put(entry("kept", 9))])
            .unwrap();
        db.set_setting(&crate::keys::THEME, &"dark".to_owned(), 1)
            .unwrap();
        pair.id
    };

    let db = Db::open_migrating(
        &path,
        OpenOptions::default(),
        &with_later(&[ADD_COLUMN, REBUILD]),
    )
    .unwrap();
    let report = db.open_report().clone();
    assert!(!report.created);
    assert_eq!(
        (report.schema_before, report.schema_now),
        (SCHEMA_VERSION, SCHEMA_VERSION + 2)
    );
    let before_first = migrate::backup_path(&path, SCHEMA_VERSION + 1);
    let before_second = migrate::backup_path(&path, SCHEMA_VERSION + 2);
    assert_eq!(
        report.backups,
        [before_first.clone(), before_second.clone()]
    );
    assert!(
        before_first
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with(&format!(".db.before-v{}", SCHEMA_VERSION + 1))
    );

    // The data came through both migrations, foreign keys are back on, and
    // nothing dangles.
    assert_eq!(db.load_snapshot(pair).unwrap(), vec![entry("kept", 9)]);
    assert_eq!(db.setting(&crate::keys::THEME).unwrap(), "dark");
    assert_eq!(
        db.write(|tx| Ok(tx.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        1
    );
    assert!(db.integrity_check().unwrap().is_ok());
    drop(db);
    assert!(columns(&path, "sync").contains("colour"));
    assert!(columns(&path, "setting").contains("note"));

    // Each copy holds the schema from before its migration, whole and
    // readable by itself.
    assert!(!columns(&before_first, "sync").contains("colour"));
    assert!(columns(&before_second, "sync").contains("colour"));
    assert!(!columns(&before_second, "setting").contains("note"));
    let copy = Connection::open(&before_first).unwrap();
    assert_eq!(
        copy.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        SCHEMA_VERSION
    );
    assert_eq!(
        copy.query_row("SELECT count(*) FROM snapshot_entry", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        copy.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );

    // Opening again with the same list does nothing.
    let again = Db::open_migrating(
        &path,
        OpenOptions::default(),
        &with_later(&[ADD_COLUMN, REBUILD]),
    )
    .unwrap();
    assert!(again.open_report().backups.is_empty());
    assert_eq!(again.open_report().schema_before, SCHEMA_VERSION + 2);
}

#[test]
fn a_failed_migration_changes_nothing_and_leaves_its_copy() {
    let dir = TempDir::new("broken");
    let path = dir.path().join("ferry.db");
    drop(Db::open(&path).unwrap());

    let all = with_later(&[ADD_COLUMN, REBUILD, BROKEN]);
    match Db::open_migrating(&path, OpenOptions::default(), &all) {
        Err(Error::Migration { version, name, .. }) => {
            assert_eq!((version, name), (SCHEMA_VERSION + 3, "test_broken"));
        }
        other => panic!("expected a migration error, got {other:?}"),
    }
    // The two good migrations stand; the broken one left no trace: its
    // first statement was rolled back with its second.
    assert!(!columns(&path, "sync").contains("halfway"));
    assert!(
        migrate::backup_path(&path, SCHEMA_VERSION + 3).exists(),
        "the copy from before it is still there"
    );
    let db = Db::open_migrating(
        &path,
        OpenOptions::default(),
        &with_later(&[ADD_COLUMN, REBUILD]),
    )
    .unwrap();
    assert_eq!(db.open_report().schema_before, SCHEMA_VERSION + 2);
    assert!(db.integrity_check().unwrap().is_ok());
}

#[test]
fn only_the_newest_copies_are_kept_and_never_fewer_than_one_open_took() {
    let dir = TempDir::new("backups");
    let path = dir.path().join("ferry.db");
    drop(Db::open(&path).unwrap());
    let later: Vec<Migration> = (1..=4)
        .map(|i| Migration {
            version: SCHEMA_VERSION + i,
            name: "test_noop",
            sql: "SELECT 1;",
            rebuilds_tables: false,
        })
        .collect();
    let options = || OpenOptions {
        backups_kept: 2,
        ..OpenOptions::default()
    };
    let kept = |path: &std::path::Path| -> Vec<bool> {
        (1..=4)
            .map(|i| migrate::backup_path(path, SCHEMA_VERSION + i).exists())
            .collect()
    };
    // Two builds, two migrations each: the newest two copies stay.
    drop(Db::open_migrating(&path, options(), &with_later(&later[..2])).unwrap());
    assert_eq!(kept(&path), [true, true, false, false]);
    drop(Db::open_migrating(&path, options(), &with_later(&later)).unwrap());
    assert_eq!(kept(&path), [false, false, true, true]);

    // One build that brings a file up by four migrations at once keeps all
    // four: the first is the file as the last build left it, and dropping
    // it would leave only states that no build ever ran with.
    let path = dir.path().join("at-once.db");
    drop(Db::open(&path).unwrap());
    drop(Db::open_migrating(&path, options(), &with_later(&later)).unwrap());
    assert_eq!(kept(&path), [true, true, true, true]);
}

#[test]
fn migration_numbers_are_consecutive_from_one() {
    for (i, m) in MIGRATIONS.iter().enumerate() {
        assert_eq!(m.version as usize, i + 1, "{} is out of order", m.name);
        assert!(!m.name.is_empty() && !m.sql.trim().is_empty());
    }
    assert_eq!(SCHEMA_VERSION as usize, MIGRATIONS.len());
}

/// SPEC §14.2: the database holds the names of secrets and never a secret.
/// A column whose name suggests one must be a `secret_ref`.
#[test]
fn no_column_could_hold_a_secret() {
    let db = Db::open_in_memory().unwrap();
    let columns: Vec<(String, String, String)> = db
        .read(|c| {
            let mut stmt = c.prepare(
                "SELECT m.name, p.name, p.type FROM sqlite_schema m, pragma_table_info(m.name) p WHERE m.type = 'table'",
            )?;
            let rows =
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
        .unwrap();
    assert!(
        columns.len() > 150,
        "the whole schema was read: {}",
        columns.len()
    );
    for (table, column, kind) in &columns {
        let suspicious = [
            "password",
            "passwd",
            "token",
            "secret",
            "credential",
            "private_key",
            "passphrase",
        ]
        .iter()
        .any(|word| column.contains(word));
        // An INTEGER column is a switch ("keep the password"), not a secret.
        assert!(
            !suspicious || column == "secret_ref" || kind == "INTEGER",
            "{table}.{column} looks like it stores a secret"
        );
    }
    let refs = columns.iter().filter(|(_, c, _)| c == "secret_ref").count();
    assert_eq!(refs, 5, "account, connection, vault, repo, share");
}

/// Deleting a parent row makes SQLite look for children by the referring
/// column. Without an index that is a scan of the child table per parent
/// row, which is what makes deleting a sync with 100,000 files slow.
#[test]
fn every_foreign_key_has_an_index_that_starts_with_it() {
    let db = Db::open_in_memory().unwrap();
    db.read(|c| {
        for table in TABLES {
            let fks: Vec<String> = c
                .prepare(&format!("SELECT \"from\" FROM pragma_foreign_key_list('{table}')"))?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let leading: BTreeSet<String> = c
                .prepare(&format!(
                    "SELECT (SELECT name FROM pragma_index_info(l.name) WHERE seqno = 0) FROM pragma_index_list('{table}') l"
                ))?
                .query_map([], |r| r.get::<_, Option<String>>(0))?
                .filter_map(|r| r.transpose())
                .collect::<rusqlite::Result<_>>()?;
            // A rowid table's INTEGER PRIMARY KEY is its own index.
            for column in fks {
                assert!(leading.contains(&column), "{table}.{column} refers to another table and has no index");
            }
        }
        Ok(())
    })
    .unwrap();
}

/// The queries a sync of 100,000 files leans on must be answered from an
/// index (SPEC §23). `EXPLAIN QUERY PLAN` says how SQLite will run each.
#[test]
fn the_hot_queries_are_answered_from_indexes() {
    let db = Db::open_in_memory().unwrap();
    let plan = |sql: &str| -> String {
        db.read(|c| {
            let rows: Vec<String> = c
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map([], |r| r.get::<_, String>(3))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows.join(" | "))
        })
        .unwrap()
    };
    let searched = [
        // Loading a pair's snapshot: one range of the primary key, already in path order.
        "SELECT * FROM snapshot_entry WHERE pair_id = 1 ORDER BY path",
        "SELECT * FROM snapshot_entry WHERE pair_id = 1 AND path = 'a'",
        "SELECT * FROM snapshot_entry WHERE pair_id = 1 AND path >= 'a/' AND path < 'a0'",
        "DELETE FROM snapshot_entry WHERE pair_id = 1",
        // The journal.
        "SELECT * FROM run_item WHERE run_id = 1 AND seq > 0 ORDER BY seq LIMIT 100",
        "SELECT * FROM run_item WHERE run_id = 1 AND state IN ('planned', 'running', 'failed') ORDER BY seq",
        "SELECT * FROM run_item WHERE pair_id = 1 AND temp_name IS NOT NULL",
        "DELETE FROM run_item WHERE run_id = 1",
        // History and the inbox.
        "SELECT * FROM run WHERE sync_id = 1 ORDER BY id DESC LIMIT 50",
        "SELECT * FROM run WHERE ended_at IS NULL",
        "SELECT * FROM conflict WHERE pair_id = 1 AND path = 'a' AND state = 'open'",
        "SELECT count(*) FROM conflict WHERE state = 'open'",
        "DELETE FROM conflict WHERE state = 'resolved' AND resolved_at < 5",
        // Trash and caches.
        "SELECT * FROM trash_entry WHERE expires_at <= 5 ORDER BY expires_at LIMIT 10",
        "SELECT * FROM trash_entry WHERE pair_id = 1 AND side = 'hub' ORDER BY trashed_at LIMIT 10",
        "DELETE FROM listing_cache WHERE used_at < 5",
        "SELECT * FROM thumb WHERE location_id = 1 AND path = 'a' AND size_class = 256",
        "SELECT * FROM recent WHERE kind = 'file' ORDER BY opened_at DESC LIMIT 20",
        "SELECT * FROM sync_issue WHERE pair_id = 1 AND path = 'a' AND code = 'x'",
        "SELECT * FROM exclusion WHERE sync_id = 1 AND ifnull(pair_id, 0) = 0 AND path = 'a'",
    ];
    for sql in searched {
        let plan = plan(sql);
        // A walk of a partial index (the open runs, the open conflicts)
        // reads only the rows wanted and is as good as a search.
        let indexed = |step: &str| {
            step.starts_with("SEARCH") || step.contains("USING") || !step.starts_with("SCAN")
        };
        assert!(
            plan.split(" | ").all(indexed),
            "{sql}\n  scans a table: {plan}"
        );
        assert!(!plan.contains("TEMP B-TREE"), "{sql}\n  sorts: {plan}");
    }
}

#[test]
fn readers_do_not_wait_for_a_writer_and_see_one_moment() {
    let dir = TempDir::new("readers");
    let db = Db::open(dir.path().join("ferry.db")).unwrap();
    let (_, pair) = fixture(&db);
    db.apply_snapshot_changes(pair.id, &[SnapshotChange::Put(entry("a", 1))])
        .unwrap();

    // Inside one write transaction, another thread reads: it is not
    // blocked, and it sees the committed state, not the half-made one.
    let reader = db.clone();
    db.write(|tx| {
        tx.execute("DELETE FROM snapshot_entry", [])?;
        let seen = std::thread::spawn(move || reader.snapshot_count(pair.id).unwrap())
            .join()
            .unwrap();
        assert_eq!(seen, 1);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        db.snapshot_count(pair.id).unwrap(),
        0,
        "after the commit the next read sees it"
    );

    // A read is one moment: a write committed while it is in progress
    // does not show up halfway through it.
    let writer = db.clone();
    db.read(|c| {
        let before: i64 = c.query_row("SELECT count(*) FROM snapshot_entry", [], |r| r.get(0))?;
        std::thread::spawn(move || {
            writer
                .apply_snapshot_changes(pair.id, &[SnapshotChange::Put(entry("b", 2))])
                .unwrap();
        })
        .join()
        .unwrap();
        let after: i64 = c.query_row("SELECT count(*) FROM snapshot_entry", [], |r| r.get(0))?;
        assert_eq!((before, after), (0, 0));
        Ok(())
    })
    .unwrap();
    assert_eq!(db.snapshot_count(pair.id).unwrap(), 1);

    // Read connections cannot write, whatever is asked of them.
    let refused = db.read(|c| Ok(c.execute("DELETE FROM snapshot_entry", [])?));
    assert!(matches!(refused, Err(Error::Sqlite(_))));
}

#[test]
fn many_threads_share_one_handle() {
    let dir = TempDir::new("threads");
    let db = Db::open(dir.path().join("ferry.db")).unwrap();
    let (_, pair) = fixture(&db);
    const WRITERS: usize = 8;
    const EACH: usize = 200;

    std::thread::scope(|scope| {
        for w in 0..WRITERS {
            let db = db.clone();
            scope.spawn(move || {
                for i in 0..EACH {
                    let path = format!("w{w}/f{i:04}");
                    db.apply_snapshot_changes(
                        pair.id,
                        &[SnapshotChange::Put(entry(&path, i as u64))],
                    )
                    .unwrap();
                }
            });
        }
        for _ in 0..4 {
            let db = db.clone();
            scope.spawn(move || {
                let mut last = 0;
                for _ in 0..200 {
                    let n = db.snapshot_count(pair.id).unwrap();
                    assert!(n >= last, "a later read never sees fewer rows");
                    last = n;
                }
            });
        }
    });
    assert_eq!(db.snapshot_count(pair.id).unwrap(), (WRITERS * EACH) as u64);
    assert!(db.integrity_check().unwrap().is_ok());

    fn assert_shareable<T: Send + Sync + Clone + 'static>() {}
    assert_shareable::<Db>();
}

#[test]
fn a_panic_inside_a_write_rolls_back_and_the_handle_still_works() {
    let db = Db::open_in_memory().unwrap();
    let (_, pair) = fixture(&db);
    let handle = db.clone();
    let panicked = std::thread::spawn(move || {
        let _ = handle.write(|tx| -> crate::Result<()> {
            tx.execute("DELETE FROM sync_pair", [])?;
            panic!("in the middle of a write");
        });
    })
    .join();
    assert!(panicked.is_err());
    assert_eq!(
        db.pair(pair.id).unwrap().id,
        pair.id,
        "the half-made write is gone"
    );
    db.apply_snapshot_changes(pair.id, &[SnapshotChange::Put(entry("a", 1))])
        .unwrap();
    assert_eq!(db.snapshot_count(pair.id).unwrap(), 1);
}

#[test]
fn an_error_inside_a_write_rolls_the_whole_call_back() {
    let db = Db::open_in_memory().unwrap();
    let (_, pair) = fixture(&db);
    let failed = db.write(|tx| -> crate::Result<()> {
        tx.execute("DELETE FROM sync_pair", [])?;
        Err(Error::Invalid("changed my mind"))
    });
    assert!(matches!(failed, Err(Error::Invalid(_))));
    assert!(db.pair(pair.id).is_ok());
}

#[test]
fn maintenance_runs_and_the_copy_is_a_whole_database() {
    let dir = TempDir::new("maintain");
    let path = dir.path().join("ferry.db");
    let db = Db::open(&path).unwrap();
    let (_, pair) = fixture(&db);
    let rows: Vec<_> = (0..2000)
        .map(|i| SnapshotChange::Put(entry(&format!("f{i:05}"), i)))
        .collect();
    db.apply_snapshot_changes(pair.id, &rows).unwrap();
    assert!(db.stats().unwrap().wal_bytes > 0, "the write is in the log");

    db.checkpoint().unwrap();
    assert_eq!(
        db.stats().unwrap().wal_bytes,
        0,
        "a checkpoint empties the log"
    );
    db.optimize().unwrap();

    db.apply_snapshot_changes(pair.id, &[SnapshotChange::ForgetTree(String::new())])
        .unwrap();
    let before = db.stats().unwrap();
    assert!(before.free_pages > 0);
    db.vacuum().unwrap();
    let after = db.stats().unwrap();
    assert_eq!(after.free_pages, 0);
    assert!(after.page_count < before.page_count);

    let copy = dir.path().join("export/copy.db");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, "something already here").unwrap();
    db.copy_to(&copy).unwrap();
    let other = Db::open(&copy).unwrap();
    assert_eq!(other.device_id().unwrap(), db.device_id().unwrap());
    assert_eq!(other.pair(pair.id).unwrap(), db.pair(pair.id).unwrap());
    assert!(other.integrity_check().unwrap().is_ok());
}

#[test]
fn damage_is_reported_not_raised() {
    let db = Db::open_in_memory().unwrap();
    let (_, pair) = fixture(&db);
    // Make a row that refers to nothing, behind the foreign keys' back.
    {
        let dir = TempDir::new("damage");
        let path = dir.path().join("ferry.db");
        let file = Db::open(&path).unwrap();
        let (_, pair) = fixture(&file);
        drop(file);
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute("INSERT INTO snapshot_entry (pair_id, path, kind, synced_at) VALUES (999, 'orphan', 'file', 0)", [])
            .unwrap();
        drop(conn);
        let file = Db::open(&path).unwrap();
        let report = file.integrity_check().unwrap();
        assert!(!report.is_ok());
        assert!(
            report.problems[0].contains("snapshot_entry"),
            "{:?}",
            report.problems
        );
        assert_eq!(file.snapshot_count(pair.id).unwrap(), 0);
    }
    assert!(db.integrity_check().unwrap().is_ok());
    assert!(db.pair(pair.id).is_ok());
}

#[test]
fn an_in_memory_database_works_like_a_file() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.path(), None);
    assert!(db.open_report().created);
    let stats = db.stats().unwrap();
    assert_eq!(
        (stats.schema_version, stats.file_bytes, stats.wal_bytes),
        (SCHEMA_VERSION, 0, 0)
    );
    assert_eq!(stats.journal_mode, "memory");
    db.checkpoint().unwrap();
    db.optimize().unwrap();
    db.vacuum().unwrap();
}

/// The two ways a foreign key refuses, as SQLite numbers them. `Error`
/// maps both to `InUse`; this pins the numbers so a change in SQLite shows
/// up here and not as a wrong error kind somewhere above.
#[test]
fn sqlite_numbers_foreign_key_refusals_as_error_rs_expects() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = ON; CREATE TABLE parent (id INTEGER PRIMARY KEY); \
         CREATE TABLE child (p INTEGER REFERENCES parent (id) ON DELETE RESTRICT); \
         INSERT INTO parent VALUES (1); INSERT INTO child VALUES (1);",
    )
    .unwrap();
    let code = |sql: &str| match conn.execute(sql, []) {
        Err(rusqlite::Error::SqliteFailure(e, _)) => e.extended_code.get(),
        other => panic!("expected a constraint failure, got {other:?}"),
    };
    assert_eq!(
        code("DELETE FROM parent WHERE id = 1"),
        1811,
        "RESTRICT: SQLITE_CONSTRAINT_TRIGGER"
    );
    assert_eq!(
        code("INSERT INTO child VALUES (2)"),
        787,
        "missing parent: SQLITE_CONSTRAINT_FOREIGNKEY"
    );
}

/// A file as schema 1 left it: made with the first migration alone, and
/// holding one of everything migration 2 touches.
fn a_schema_1_file(path: &Path) -> (crate::SyncId, crate::PairId, crate::RunId) {
    let db = Db::open_migrating(path, OpenOptions::default(), &MIGRATIONS[..1]).unwrap();
    assert_eq!(db.open_report().schema_now, 1);
    // The typed queries of this build read columns schema 1 lacks, so the
    // rows are written as schema 1's own build wrote them: in SQL.
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO location (id, kind, name, root_path, created_at, updated_at) VALUES \
               (1, 'device', 'Hub', '/hub', 1, 1), (2, 'device', 'Target', '/target', 1, 1); \
             INSERT INTO sync (id, name, hub_location_id, mode, conflict_rule, created_at, updated_at) \
               VALUES (1, 'Photos', 1, 'two_way', 'keep_both', 1, 1); \
             INSERT INTO sync_pair (id, sync_id, target_location_id, created_at) VALUES (1, 1, 2, 1); \
             INSERT INTO run (id, sync_id, trigger, started_at, ended_at, result) \
               VALUES (1, 1, 'manual', 5, 6, 'done'); \
             INSERT INTO snapshot_entry (pair_id, path, kind, synced_at) VALUES (1, 'kept.txt', 'file', 4);",
        )?;
        Ok(())
    })
    .unwrap();
    (crate::SyncId(1), crate::PairId(1), crate::RunId(1))
}

#[test]
fn a_schema_1_file_opens_as_schema_2_with_everything_it_held() {
    let dir = TempDir::new("schema-1");
    let path = dir.path().join("ferry.db");
    let (sync, pair, run) = a_schema_1_file(&path);
    assert!(!columns(&path, "location").contains("hidden"));

    let db = Db::open(&path).unwrap();
    let report = db.open_report().clone();
    assert_eq!(
        (report.schema_before, report.schema_now),
        (1, SCHEMA_VERSION)
    );
    assert_eq!(
        report.backups,
        [
            migrate::backup_path(&path, 2),
            migrate::backup_path(&path, 3),
            migrate::backup_path(&path, 4),
            migrate::backup_path(&path, 5),
            migrate::backup_path(&path, 6),
            migrate::backup_path(&path, 7),
            migrate::backup_path(&path, 8),
            migrate::backup_path(&path, 9),
            migrate::backup_path(&path, 10),
            migrate::backup_path(&path, 11),
            migrate::backup_path(&path, 12)
        ]
    );
    assert!(db.integrity_check().unwrap().is_ok());

    // What was there reads as it did, and the new facts have their
    // defaults: nothing is hidden, nothing has a parent.
    let locations = db.locations().unwrap();
    assert_eq!(locations.len(), 2);
    assert!(
        locations
            .iter()
            .all(|l| !l.hidden && l.parent_location_id.is_none() && l.parent_path.is_none())
    );
    assert_eq!(db.sync(sync).unwrap().name, "Photos");
    assert_eq!(db.load_snapshot(pair).unwrap().len(), 1);
    // A run from before has no per-target rows, and says so by being empty.
    assert_eq!(db.run(run).unwrap().result, Some(crate::RunResult::Done));
    assert!(db.run_pairs(run).unwrap().is_empty());

    // And the new schema works on the old rows.
    let hub = locations.iter().find(|l| l.name == "Hub").unwrap();
    let sub = db
        .create_sub_location(
            hub.id,
            "Notes",
            &crate::LocationSpec::device("Notes", "/hub/Notes"),
            9,
        )
        .unwrap();
    assert!(sub.hidden);
    db.record_run_pair(&crate::RunPair {
        run_id: run,
        pair_id: pair,
        position: 0,
        result: crate::RunResult::Done,
        detail: None,
        guards: serde_json::json!([]),
        summary: None,
        done: 1,
        failed: 0,
        skipped: 0,
        conflicts: 0,
        open_conflicts: 0,
        issues: 0,
    })
    .unwrap();
    assert_eq!(db.run_pairs(run).unwrap().len(), 1);
    drop(db);

    // The copy taken before the migration is still schema 1, whole.
    let copy = Connection::open(migrate::backup_path(&path, 2)).unwrap();
    assert_eq!(
        copy.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        1
    );
    assert!(!columns(&migrate::backup_path(&path, 2), "location").contains("hidden"));
}

#[test]
fn a_file_newer_than_schema_2_is_refused_untouched() {
    let dir = TempDir::new("schema-3");
    let path = dir.path().join("ferry.db");
    drop(Db::open(&path).unwrap());
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    assert!(matches!(
        Db::open(&path),
        Err(Error::SchemaTooNew { found, supported }) if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
    ));
}

#[test]
fn a_schema_2_file_opens_as_schema_3_and_can_hold_notices() {
    let dir = TempDir::new("schema-2");
    let path = dir.path().join("ferry.db");
    {
        let db = Db::open_migrating(&path, OpenOptions::default(), &MIGRATIONS[..2]).unwrap();
        assert_eq!(db.open_report().schema_now, 2);
        db.write(|tx| {
            tx.execute_batch(
                "INSERT INTO location (id, kind, name, root_path, created_at, updated_at) VALUES \
                   (1, 'device', 'Hub', '/hub', 1, 1), (2, 'device', 'Target', '/target', 1, 1); \
                 INSERT INTO sync (id, name, hub_location_id, mode, conflict_rule, created_at, updated_at) \
                   VALUES (1, 'Photos', 1, 'two_way', 'keep_both', 1, 1); \
                 INSERT INTO sync_pair (id, sync_id, target_location_id, created_at) VALUES (1, 1, 2, 1); \
                 INSERT INTO run (id, sync_id, trigger, started_at, ended_at, result) \
                   VALUES (1, 1, 'scheduled', 5, 6, 'waiting');",
            )?;
            Ok(())
        })
        .unwrap();
    }
    assert!(
        columns(&path, "notice").is_empty(),
        "schema 2 has no such table"
    );

    let db = Db::open(&path).unwrap();
    let report = db.open_report().clone();
    assert_eq!(
        (report.schema_before, report.schema_now),
        (2, SCHEMA_VERSION)
    );
    assert!(report.backups.contains(&migrate::backup_path(&path, 3)));
    assert!(db.integrity_check().unwrap().is_ok());
    // What was there is there, and the new table works on the old rows.
    let sync = crate::SyncId(1);
    assert_eq!(db.sync(sync).unwrap().name, "Photos");
    assert_eq!(
        db.last_run(sync).unwrap().unwrap().result,
        Some(crate::RunResult::Waiting)
    );
    let notice = crate::NewNotice::new(crate::NoticeKind::Overdue, "sync:1:owed:5").of_sync(sync);
    assert!(db.raise_notice(&notice, 7).unwrap().is_some());
    assert_eq!(db.take_notices(10, 8).unwrap().len(), 1);
    db.delete_sync(sync).unwrap();
    drop(db);
    assert!(columns(&migrate::backup_path(&path, 3), "notice").is_empty());
}

/// Migration 6 (SPEC §6.10): the new setting is off for every sync that
/// was there, and a sync that an earlier build made and never ran loses
/// the "show the plan" flag it was born with. A sync that has run, or was
/// reset after running, keeps its flag.
#[test]
fn a_schema_5_file_opens_as_schema_6_and_only_a_sync_never_run_stops_asking() {
    let dir = TempDir::new("schema-5");
    let path = dir.path().join("ferry.db");
    {
        let db = Db::open_migrating(&path, OpenOptions::default(), &MIGRATIONS[..5]).unwrap();
        assert_eq!(db.open_report().schema_now, 5);
        db.write(|tx| {
            tx.execute_batch(
                "INSERT INTO location (id, kind, name, root_path, created_at, updated_at) VALUES \
                   (1, 'device', 'Hub', '/hub', 1, 1), (2, 'device', 'Target', '/target', 1, 1), \
                   (3, 'device', 'Other', '/other', 1, 1); \
                 INSERT INTO sync (id, name, hub_location_id, mode, conflict_rule, needs_preview, created_at, updated_at) VALUES \
                   (1, 'New', 1, 'two_way', 'keep_both', 1, 1, 1), \
                   (2, 'Stopped once', 1, 'two_way', 'keep_both', 1, 1, 1), \
                   (3, 'Mode changed', 1, 'mirror', 'keep_both', 1, 1, 1), \
                   (4, 'Reset', 1, 'two_way', 'keep_both', 1, 1, 1), \
                   (5, 'Settled', 1, 'two_way', 'keep_both', 0, 1, 1), \
                   (6, 'Half new', 1, 'two_way', 'keep_both', 1, 1, 1); \
                 INSERT INTO sync_pair (id, sync_id, target_location_id, snapshot_since, created_at) VALUES \
                   (1, 1, 2, NULL, 1), (2, 2, 2, NULL, 1), (3, 3, 2, 50, 1), (4, 4, 2, NULL, 1), \
                   (5, 5, 2, 50, 1), (6, 6, 2, 50, 1), (7, 6, 3, NULL, 1); \
                 INSERT INTO run (id, sync_id, trigger, started_at, ended_at, result) VALUES \
                   (1, 2, 'manual', 5, 6, 'stopped_by_guard'), (2, 2, 'manual', 7, 8, 'failed'), \
                   (3, 3, 'manual', 5, 6, 'done'), (4, 4, 'manual', 5, 6, 'done_with_issues'), \
                   (5, 5, 'manual', 5, 6, 'done'); \
                 UPDATE sync_pair SET hub_marker = 'written-before', target_marker = 'id:9' WHERE id = 3; \
                 UPDATE location SET marker_kind = 'file', marker = 'written-before' WHERE id = 1;",
            )?;
            Ok(())
        })
        .unwrap();
    }
    assert!(!columns(&path, "sync").contains("review_first_run"));

    let db = Db::open(&path).unwrap();
    let report = db.open_report().clone();
    assert_eq!(
        (report.schema_before, report.schema_now),
        (5, SCHEMA_VERSION)
    );
    assert_eq!(
        report.backups,
        [
            migrate::backup_path(&path, 6),
            migrate::backup_path(&path, 7),
            migrate::backup_path(&path, 8),
            migrate::backup_path(&path, 9),
            migrate::backup_path(&path, 10),
            migrate::backup_path(&path, 11),
            migrate::backup_path(&path, 12)
        ]
    );
    assert!(db.integrity_check().unwrap().is_ok());
    // Schema 7 (SPEC §6.19): what was remembered of each top folder is
    // dropped, to be read again; the snapshot stays trusted.
    let pair = db.pair(crate::PairId(3)).unwrap();
    assert!(!pair.is_first_run());
    assert_eq!((pair.hub_marker, pair.target_marker), (None, None));
    assert!(db.locations().unwrap().iter().all(|l| l.marker.is_none()));
    let flags: Vec<(String, bool, bool)> = db
        .syncs()
        .unwrap()
        .into_iter()
        .map(|s| (s.name.clone(), s.needs_preview, s.review_first_run))
        .collect();
    let expect = |name: &str, needs_preview: bool| (name.to_owned(), needs_preview, false);
    let mut sorted = flags.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            // A pair with a snapshot: the flag is about the pair added.
            expect("Half new", true),
            // It ran, then its mode changed.
            expect("Mode changed", true),
            // Never ran: it asks only for what SPEC §6.10 says is risky.
            expect("New", false),
            // It ran, then was reset: it asks as it always did.
            expect("Reset", true),
            expect("Settled", false),
            // Stopped by the old first-run guard and never approved.
            expect("Stopped once", false),
        ]
    );
    // The new column works on the old rows.
    let mut spec = db.sync(crate::SyncId(1)).unwrap().spec;
    spec.review_first_run = true;
    assert!(
        db.update_sync(crate::SyncId(1), &spec, 9)
            .unwrap()
            .review_first_run
    );
    drop(db);
    assert!(!columns(&migrate::backup_path(&path, 6), "sync").contains("review_first_run"));
}

/// Migration 9 (SPEC §11): what the released app has recorded is still
/// there, and the new columns work on the old rows.
#[test]
fn a_schema_8_file_opens_as_schema_9_with_everything_it_held() {
    let dir = TempDir::new("schema-8");
    let path = dir.path().join("ferry.db");
    let now = 1;
    let (account, before) = {
        let db = Db::open_migrating(&path, OpenOptions::default(), &MIGRATIONS[..8]).unwrap();
        assert_eq!(db.open_report().schema_now, 8);
        db.write(|tx| {
            tx.execute_batch(
                "INSERT INTO location (id, kind, name, root_path, created_at, updated_at) VALUES \
                   (1, 'device', 'Hub', '/hub', 1, 1), (2, 'device', 'Target', '/target', 1, 1); \
                 INSERT INTO sync (id, name, hub_location_id, mode, conflict_rule, created_at, updated_at) \
                   VALUES (1, 'Photos', 1, 'two_way', 'keep_both', 1, 1); \
                 INSERT INTO sync_pair (id, sync_id, target_location_id, created_at) VALUES (1, 1, 2, 1); \
                 INSERT INTO snapshot_entry (pair_id, path, kind, synced_at) VALUES (1, 'kept.txt', 'file', 4); \
                 INSERT INTO account (id, kind, display_name, state, created_at, updated_at) \
                   VALUES (1, 'google', 'Ada', 'ok', 1, 1);",
            )?;
            Ok(())
        })
        .unwrap();
        (
            crate::AccountId(1),
            // Not `Db::location`, which reads columns of later schemas.
            "Target".to_owned(),
        )
    };
    assert!(!columns(&path, "repo").contains("user_name"));

    let db = Db::open(&path).unwrap();
    assert_eq!(
        db.open_report().backups,
        [
            migrate::backup_path(&path, 9),
            migrate::backup_path(&path, 10),
            migrate::backup_path(&path, 11),
            migrate::backup_path(&path, 12)
        ]
    );
    // Migration 10 (SPEC §22.10): a document in a location of before.
    db.set_reading_bookmark(crate::LocationId(2), "book.pdf", 4, true, now)
        .unwrap();
    assert_eq!(
        db.reading_bookmarks(crate::LocationId(2), "book.pdf")
            .unwrap(),
        [4]
    );
    assert!(db.integrity_check().unwrap().is_ok());
    assert_eq!(db.sync(crate::SyncId(1)).unwrap().name, "Photos");
    assert_eq!(db.location(crate::LocationId(2)).unwrap().name, before);
    assert_eq!(db.snapshot_children(crate::PairId(1), "").unwrap().len(), 1);
    assert_eq!(db.account(account).unwrap().display_name, "Ada");
    db.set_account_commit_email(account, Some("a@example.invalid"), now)
        .unwrap();
    let mut spec = crate::RepoSpec::new(crate::LocationId(2), "https://h/r.git", "main");
    spec.user_name = Some("ada".to_owned());
    let repo = db.create_repo(&spec, now).unwrap();
    assert_eq!(db.repo(repo.id).unwrap().user_name.as_deref(), Some("ada"));
    drop(db);
    assert!(!columns(&migrate::backup_path(&path, 9), "repo").contains("user_name"));
}

//! Zip archives: round trips, browsing in place, other tools' archives,
//! zip64, legacy names, and archives built to do harm.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;

use std::io::Write;
use std::process::Command;

use common::*;
use ferry_db::{ClashPolicy, TransferState};
use ferry_ops::{CancelToken, ErrorKind, ItemKind, ItemRef, SortSpec};
use ferry_store::backend::sim::{Fault, Op, OpSet, SimStore};
use ferry_store::{Abilities, Ability, Timestamp};

// ------------------------------------------------- a zip written by hand
//
// The archives that matter most here are ones no honest tool will write,
// so the tests write the container themselves, byte by byte, from the
// published format (PKWARE APPNOTE 6.3).

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }
    !crc
}

#[derive(Default)]
struct RawEntry {
    name: Vec<u8>,
    data: Vec<u8>,
    /// What the headers claim the unpacked size is. `None` for the truth.
    claimed_size: Option<u32>,
    deflate: bool,
    utf8_flag: bool,
    encrypted_flag: bool,
    /// Unix mode, for links.
    mode: Option<u32>,
}

fn raw(name: &str, data: &str) -> RawEntry {
    RawEntry {
        name: name.as_bytes().to_vec(),
        data: data.as_bytes().to_vec(),
        ..RawEntry::default()
    }
}

fn raw_zip(entries: &[RawEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let stored = if entry.deflate {
            let mut encoder =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(&entry.data).unwrap();
            encoder.finish().unwrap()
        } else {
            entry.data.clone()
        };
        let flags: u16 = if entry.utf8_flag { 0x0800 } else { 0 } | u16::from(entry.encrypted_flag);
        let method: u16 = if entry.deflate { 8 } else { 0 };
        let size = entry.claimed_size.unwrap_or(entry.data.len() as u32);
        let offset = out.len() as u32;
        let mut common = Vec::new();
        common.extend(20u16.to_le_bytes()); // version needed
        common.extend(flags.to_le_bytes());
        common.extend(method.to_le_bytes());
        common.extend(0x6000u16.to_le_bytes()); // 12:00:00
        common.extend(0x5B96u16.to_le_bytes()); // 2025-12-22
        common.extend(crc32(&entry.data).to_le_bytes());
        common.extend((stored.len() as u32).to_le_bytes());
        common.extend(size.to_le_bytes());
        common.extend((entry.name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes()); // extra

        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(&entry.name);
        out.extend(&stored);

        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend((if entry.mode.is_some() { 0x031Eu16 } else { 20 }).to_le_bytes());
        central.extend(&common);
        central.extend(0u16.to_le_bytes()); // comment
        central.extend(0u16.to_le_bytes()); // disk
        central.extend(0u16.to_le_bytes()); // internal attributes
        central.extend((entry.mode.unwrap_or(0) << 16).to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(&entry.name);
    }
    let start = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]); // disks
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

fn put_bytes(store: &SimStore, path: &str, bytes: Vec<u8>) {
    store.put(&p(path), bytes).unwrap();
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("-v").output().is_ok()
}

// ----------------------------------------------------------- round trips

fn tree(store: &SimStore) {
    store
        .put_at(
            &p("docs/a.txt"),
            "alpha",
            Timestamp::from_millis(1_766_412_726_000),
        )
        .unwrap();
    put(store, "docs/sub/b.txt", &"bravo ".repeat(5_000));
    put(store, "docs/sub/photo.jpg", "not really a jpeg");
    put(
        store,
        "docs/sub/R\u{e9}sum\u{e9} \u{65e5}\u{672c}.txt",
        "unicode name",
    );
    store.mkdir(&p("docs/empty")).unwrap();
    put(store, "top.txt", "top");
}

#[tokio::test]
async fn compress_then_extract_gives_back_the_same_tree() {
    let w = World::new();
    tree(&w.sa);
    let job = w
        .ops
        .compress(w.a, strings(&["docs", "top.txt"]), None)
        .await
        .unwrap();
    assert_eq!(job.dest_path.as_deref().unwrap(), "Archive.zip");
    let job = done(&w.ops, job.id).await;
    assert_eq!(job.files_done, 5);
    let zip = files(&w.sa)["Archive.zip"].clone();
    // The repeated text deflated; the archive is far smaller than its input.
    assert!(zip.len() < 5_000, "{} bytes", zip.len());

    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "Archive.zip"),
            vec![],
            Some(ItemRef::new(w.b, "out")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    done(&w.ops, job.id).await;
    let mut expected = files(&w.sa);
    expected.remove("Archive.zip");
    let got: std::collections::BTreeMap<_, _> = files(&w.sb)
        .into_iter()
        .map(|(path, bytes)| (path.strip_prefix("out/").unwrap().to_owned(), bytes))
        .collect();
    assert_eq!(got, expected);
    assert!(
        w.sb.tree().contains_key(&p("out/docs/empty")),
        "an empty folder survives"
    );
    // Times survive to the two seconds a zip can hold.
    let modified = w.sb.tree()[&p("out/docs/a.txt")].modified;
    assert_eq!(modified.as_millis(), 1_766_412_726_000);
}

#[tokio::test]
async fn the_default_names_are_the_ones_a_person_expects() {
    let w = World::new();
    tree(&w.sa);
    let one = w
        .ops
        .compress(w.a, strings(&["docs/sub"]), None)
        .await
        .unwrap();
    assert_eq!(one.dest_path.as_deref().unwrap(), "docs/sub.zip");
    done(&w.ops, one.id).await;
    let two = w
        .ops
        .compress(w.a, strings(&["docs/sub"]), None)
        .await
        .unwrap();
    assert_eq!(two.dest_path.as_deref().unwrap(), "docs/sub 2.zip");
    done(&w.ops, two.id).await;

    // Extracting with no destination makes a folder named after the zip.
    w.ops
        .rename(w.a, "docs/sub.zip", "bundle.zip")
        .await
        .unwrap();
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "docs/bundle.zip"),
            vec![],
            None,
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    assert_eq!(job.dest_path.as_deref().unwrap(), "docs/bundle");
    done(&w.ops, job.id).await;
    assert_eq!(
        text(&w.sa, "docs/bundle/sub/photo.jpg").as_deref(),
        Some("not really a jpeg")
    );
}

#[tokio::test]
async fn a_zip_is_browsed_like_a_folder_without_being_downloaded() {
    let w = World::new();
    tree(&w.sa);
    put(&w.sa, "docs/sub/big.jpg", &"0123456789".repeat(300_000)); // 3 MB
    let job = w.ops.compress(w.a, strings(&["docs"]), None).await.unwrap();
    done(&w.ops, job.id).await;
    // Stored, not deflated, so the archive really is over 3 MB.
    let job = w
        .ops
        .copy(w.a, strings(&["docs.zip"]), w.b, "", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, job.id).await;
    let zip = ItemRef::new(w.b, "docs.zip");
    w.sb.take_log();

    let top = w
        .ops
        .list_archive(&zip, "", SortSpec::default())
        .await
        .unwrap();
    assert_eq!(top.items.len(), 1);
    assert_eq!(
        (top.items[0].name.as_str(), top.items[0].kind),
        ("docs", ItemKind::Folder)
    );
    let sub = w
        .ops
        .list_archive(&zip, "docs/sub", SortSpec::default())
        .await
        .unwrap();
    let names: Vec<_> = sub.items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "b.txt",
            "big.jpg",
            "photo.jpg",
            "R\u{e9}sum\u{e9} \u{65e5}\u{672c}.txt"
        ]
    );
    assert_eq!(sub.items[0].size, Some(30_000));
    assert_eq!(sub.items[1].size, Some(3_000_000));
    assert!(sub.items.iter().all(|item| item.read_only));
    assert_eq!(sub.items[1].path, "docs/sub/big.jpg");
    let docs = w
        .ops
        .list_archive(&zip, "docs", SortSpec::default())
        .await
        .unwrap();
    let names: Vec<_> = docs.items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["empty", "sub", "a.txt"]);
    assert_eq!(
        w.ops
            .list_archive(&zip, "nope", SortSpec::default())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );

    // Three listings, one read of the index, and only the end of the file.
    let read: u64 =
        w.sb.log()
            .iter()
            .filter(|r| r.op == Op::Read)
            .map(|r| r.bytes)
            .sum();
    let size = files(&w.sb)["docs.zip"].len() as u64;
    assert!(size > 100_000, "{size}");
    assert!(
        read <= 2 * 256 * 1024,
        "{read} of {size} bytes were read to list it"
    );

    // One file out of the middle, for a viewer.
    let local = w
        .ops
        .open_archive_entry(&zip, "docs/a.txt", &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "alpha");
    assert_eq!(local.file_name().unwrap(), "a.txt");
    // It is cleaned away with the working copies, seven days on.
    assert_eq!(w.ops.clean_working_copies().unwrap(), 0);
    let later = ferry_ops::system_clock()() + 8 * ferry_db::DAY_MS;
    let ops = ferry_ops::Ops::with_clock(
        w.db.clone(),
        w.stores.clone(),
        ferry_ops::Config::new(w.dir.path()),
        std::sync::Arc::new(move || later),
    );
    assert_eq!(ops.clean_working_copies().unwrap(), 1);
    assert!(!local.exists());
}

#[tokio::test]
async fn a_selection_is_extracted_to_the_top_of_the_destination() {
    let w = World::new();
    tree(&w.sa);
    let job = w
        .ops
        .compress(w.a, strings(&["docs", "top.txt"]), None)
        .await
        .unwrap();
    done(&w.ops, job.id).await;
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "Archive.zip"),
            strings(&["docs/sub", "top.txt"]),
            Some(ItemRef::new(w.b, "")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    let job = done(&w.ops, job.id).await;
    assert_eq!(job.files_done, 4);
    let got: Vec<_> = files(&w.sb).into_keys().collect();
    assert_eq!(
        got,
        [
            "sub/R\u{e9}sum\u{e9} \u{65e5}\u{672c}.txt",
            "sub/b.txt",
            "sub/photo.jpg",
            "top.txt"
        ]
    );
}

#[tokio::test]
async fn extracting_obeys_the_name_clash_rule() {
    for (policy, expected, extra) in [
        (ClashPolicy::Skip, "mine", None),
        (ClashPolicy::Replace, "from the zip", None),
        (ClashPolicy::KeepBoth, "mine", Some("from the zip")),
    ] {
        let w = World::new();
        put_bytes(
            &w.sa,
            "z.zip",
            raw_zip(&[raw("a.txt", "from the zip"), raw("b.txt", "b")]),
        );
        put(&w.sb, "a.txt", "mine");
        let job = w
            .ops
            .extract(
                &ItemRef::new(w.a, "z.zip"),
                vec![],
                Some(ItemRef::new(w.b, "")),
                policy,
            )
            .await
            .unwrap();
        done(&w.ops, job.id).await;
        assert_eq!(text(&w.sb, "a.txt").as_deref(), Some(expected), "{policy}");
        assert_eq!(text(&w.sb, "a 2.txt").as_deref(), extra, "{policy}");
        assert_eq!(text(&w.sb, "b.txt").as_deref(), Some("b"));
    }
}

#[tokio::test]
async fn an_extract_cut_off_resumes_without_redoing_what_it_did() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.files_at_once = 1);
    let entries: Vec<_> = (0..6)
        .map(|n| raw(&format!("f{n}.txt"), "some content"))
        .collect();
    put_bytes(&w.sa, "z.zip", raw_zip(&entries));
    w.sb.inject(Fault::transient().on(Op::Write).skip(2));
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "z.zip"),
            vec![],
            Some(ItemRef::new(w.b, "out")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(files(&w.sb).len(), 2);
    w.sb.clear_faults();
    w.sb.take_log();
    w.ops.resume(job.id).unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(files(&w.sb).len(), 6);
    assert_eq!(
        w.sb.count(Op::Write),
        4,
        "no question asked, nothing written twice"
    );
}

#[tokio::test]
async fn a_zip_never_appears_half_made() {
    for abilities in [
        Abilities::all(),
        Abilities::all().without(Ability::AtomicWrites),
    ] {
        let w = World::with(SimStore::with_abilities(abilities), SimStore::new(), |_| {});
        tree(&w.sa);
        // The source dies half-way through the big file.
        w.sa.inject(
            Fault::transient()
                .on(Op::Read)
                .at(&p("docs/sub/b.txt"))
                .when(ferry_store::backend::sim::When::Mid(10_000)),
        );
        let job = w.ops.compress(w.a, strings(&["docs"]), None).await.unwrap();
        let job = settled(&w.ops, job.id).await;
        assert_eq!(job.state, TransferState::Failed);
        let left: Vec<_> = files(&w.sa)
            .into_keys()
            .filter(|path| path.contains("zip"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        // And the retry makes the whole thing.
        w.sa.clear_faults();
        w.ops.resume(job.id).unwrap();
        done(&w.ops, job.id).await;
        assert!(files(&w.sa).contains_key("docs.zip"));
    }
}

#[tokio::test]
async fn a_file_that_cannot_be_read_is_left_out_and_reported() {
    let w = World::new();
    tree(&w.sa);
    w.sa.inject(
        Fault::fail(ferry_store::Error::permission("no"))
            .on(Op::Read)
            .at(&p("docs/a.txt")),
    );
    let job = w.ops.compress(w.a, strings(&["docs"]), None).await.unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert_eq!(job.error_path.as_deref(), Some("docs/a.txt"));
    // The archive is whole, with everything else in it.
    let listing = w
        .ops
        .list_archive(&ItemRef::new(w.a, "docs.zip"), "docs", SortSpec::default())
        .await
        .unwrap();
    let names: Vec<_> = listing
        .items
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(names, ["empty", "sub"]);
}

// ------------------------------------------------------------------ zip64

#[tokio::test]
async fn an_archive_in_the_zip64_form_round_trips() {
    // Every entry written with 64-bit sizes, as a file of 4 GB or more is.
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.force_zip64 = true);
    tree(&w.sa);
    let job = w.ops.compress(w.a, strings(&["docs"]), None).await.unwrap();
    done(&w.ops, job.id).await;
    let zip = files(&w.sa)["docs.zip"].clone();
    // The zip64 extra field (header ID 0x0001) is there.
    assert!(zip.windows(4).any(|w| w == [0x01, 0x00, 0x10, 0x00]
        || w == [0x01, 0x00, 0x1c, 0x00]
        || w == [0x01, 0x00, 0x18, 0x00]
        || w == [0x01, 0x00, 0x08, 0x00]));
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "docs.zip"),
            vec![],
            Some(ItemRef::new(w.b, "")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sb, "docs/a.txt").as_deref(), Some("alpha"));
    assert_eq!(files(&w.sb).len(), 4);
}

#[tokio::test]
async fn more_entries_than_a_plain_zip_can_count() {
    // 65,535 is the most the old end record can say; past it the zip64
    // records are the only count there is.
    const FILES: usize = 66_000;
    let w = World::new();
    w.sa.set_logging(false);
    w.sb.set_logging(false);
    for n in 0..FILES {
        put(&w.sa, &format!("many/d{:03}/f{n}", n / 500), "x");
    }
    let job = w.ops.compress(w.a, strings(&["many"]), None).await.unwrap();
    let job = done(&w.ops, job.id).await;
    assert_eq!(job.files_done, FILES as u64);
    let zip = ItemRef::new(w.a, "many.zip");
    let listing = w
        .ops
        .list_archive(&zip, "many", SortSpec::default())
        .await
        .unwrap();
    assert_eq!(listing.items.len(), 132);
    let job = w
        .ops
        .extract(
            &zip,
            strings(&["many/d131"]),
            Some(ItemRef::new(w.b, "")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(files(&w.sb).len(), 500);
}

// ------------------------------------------------------------ other tools

#[tokio::test]
async fn the_systems_unzip_reads_what_ferry_writes() {
    if !have("unzip") {
        eprintln!("SKIPPED: `unzip` is not installed, so interoperability was not checked");
        return;
    }
    let w = World::new();
    tree(&w.sa);
    let job = w
        .ops
        .compress(w.a, strings(&["docs", "top.txt"]), None)
        .await
        .unwrap();
    done(&w.ops, job.id).await;
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("a.zip");
    std::fs::write(&zip, &files(&w.sa)["Archive.zip"]).unwrap();
    let test = Command::new("unzip").arg("-tq").arg(&zip).output().unwrap();
    assert!(
        test.status.success(),
        "{}",
        String::from_utf8_lossy(&test.stdout)
    );
    let out = dir.path().join("out");
    let status = Command::new("unzip")
        .arg("-q")
        .arg(&zip)
        .arg("-d")
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        std::fs::read_to_string(out.join("docs/a.txt")).unwrap(),
        "alpha"
    );
    assert_eq!(
        std::fs::read(out.join("docs/sub/b.txt")).unwrap().len(),
        30_000
    );
    assert!(out.join("docs/empty").is_dir());
    assert!(
        out.join("docs/sub/R\u{e9}sum\u{e9} \u{65e5}\u{672c}.txt")
            .is_file()
    );
}

#[tokio::test]
async fn ferry_reads_what_the_systems_zip_writes() {
    if !have("zip") {
        eprintln!("SKIPPED: `zip` is not installed, so interoperability was not checked");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("in/sub")).unwrap();
    std::fs::write(dir.path().join("in/hello.txt"), "hello from zip").unwrap();
    std::fs::write(dir.path().join("in/sub/data.bin"), "z".repeat(50_000)).unwrap();
    let status = Command::new("zip")
        .current_dir(dir.path())
        .args(["-qr", "made.zip", "in"])
        .status()
        .unwrap();
    assert!(status.success());
    let w = World::new();
    put_bytes(
        &w.sa,
        "made.zip",
        std::fs::read(dir.path().join("made.zip")).unwrap(),
    );
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "made.zip"),
            vec![],
            Some(ItemRef::new(w.b, "")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(
        text(&w.sb, "in/hello.txt").as_deref(),
        Some("hello from zip")
    );
    assert_eq!(files(&w.sb)["in/sub/data.bin"].len(), 50_000);
}

#[tokio::test]
async fn names_in_the_old_code_page_are_read_and_utf8_is_not_mangled() {
    let w = World::new();
    let legacy = RawEntry {
        // "r\u{e9}sum\u{e9}.txt" as MS-DOS wrote it: code page 437.
        name: vec![b'r', 0x82, b's', b'u', b'm', 0x82, b'.', b't', b'x', b't'],
        data: b"legacy".to_vec(),
        ..RawEntry::default()
    };
    // UTF-8 without the flag that says so, as many tools write it.
    let unflagged = raw("\u{65e5}\u{672c}\u{8a9e}.txt", "unflagged");
    let flagged = RawEntry {
        utf8_flag: true,
        ..raw("gr\u{fc}\u{df}e.txt", "flagged")
    };
    put_bytes(&w.sa, "z.zip", raw_zip(&[legacy, unflagged, flagged]));
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "z.zip"),
            vec![],
            Some(ItemRef::new(w.b, "")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(
        text(&w.sb, "r\u{e9}sum\u{e9}.txt").as_deref(),
        Some("legacy")
    );
    assert_eq!(
        text(&w.sb, "\u{65e5}\u{672c}\u{8a9e}.txt").as_deref(),
        Some("unflagged")
    );
    assert_eq!(
        text(&w.sb, "gr\u{fc}\u{df}e.txt").as_deref(),
        Some("flagged")
    );
}

// ------------------------------------------------- archives built to harm

#[tokio::test]
async fn zip_slip_entries_are_refused_and_nothing_lands_outside() {
    let w = World::new();
    put(&w.sb, "precious.txt", "do not touch");
    put(&w.sb, "safe/precious.txt", "nor this");
    let evil = raw_zip(&[
        raw("../precious.txt", "overwritten via dot-dot"),
        raw("ok/../../precious.txt", "overwritten via a nested dot-dot"),
        raw("/precious.txt", "overwritten via an absolute path"),
        raw("..\\precious.txt", "overwritten via a backslash"),
        raw("C:\\precious.txt", "overwritten via a drive letter"),
        raw("fine/readme.txt", "the one honest entry"),
        raw("nul\0.txt", "a NUL in the name"),
    ]);
    put_bytes(&w.sa, "evil.zip", evil);
    let zip = ItemRef::new(w.a, "evil.zip");

    // Browsing shows only what is safe, and says how much it would not.
    let listing = w
        .ops
        .list_archive(&zip, "", SortSpec::default())
        .await
        .unwrap();
    assert_eq!(listing.items.len(), 1);
    assert_eq!(listing.items[0].name, "fine");
    assert_eq!(listing.refused, 6);

    let job = w
        .ops
        .extract(
            &zip,
            vec![],
            Some(ItemRef::new(w.b, "safe/out")),
            ClashPolicy::Replace,
        )
        .await
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(
        job.state,
        TransferState::Failed,
        "refusals are reported, not hidden"
    );
    assert_eq!(job.error_code.as_deref(), Some("unsupported.invalid_path"));
    let report = w.ops.job_report(job.id).unwrap();
    assert_eq!((report.handled, report.failure_count), (1, 6));
    // Exactly one new file, inside the destination.
    let all: Vec<_> = files(&w.sb).into_keys().collect();
    assert_eq!(
        all,
        [
            "precious.txt",
            "safe/out/fine/readme.txt",
            "safe/precious.txt"
        ]
    );
    assert_eq!(text(&w.sb, "precious.txt").as_deref(), Some("do not touch"));
    assert_eq!(
        text(&w.sb, "safe/precious.txt").as_deref(),
        Some("nor this")
    );
    // Every write the store was asked for was inside the destination.
    for record in w.sb.log().iter().filter(|r| OpSet::MUTATING.contains(r.op)) {
        assert!(record.path.as_str().starts_with("safe/out"), "{record:?}");
    }
}

#[tokio::test]
async fn links_and_encrypted_entries_are_refused() {
    let w = World::new();
    let link = RawEntry {
        mode: Some(0o120_777),
        ..raw("link-to-etc", "/etc/passwd")
    };
    let secret = RawEntry {
        encrypted_flag: true,
        ..raw("secret.txt", "ciphertext")
    };
    put_bytes(
        &w.sa,
        "z.zip",
        raw_zip(&[link, secret, raw("plain.txt", "plain")]),
    );
    let zip = ItemRef::new(w.a, "z.zip");
    let listing = w
        .ops
        .list_archive(&zip, "", SortSpec::default())
        .await
        .unwrap();
    let link = listing
        .items
        .iter()
        .find(|item| item.name == "link-to-etc")
        .unwrap();
    assert_eq!(link.kind, ItemKind::Link);
    let job = w
        .ops
        .extract(&zip, vec![], Some(ItemRef::new(w.b, "")), ClashPolicy::Ask)
        .await
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    let report = w.ops.job_report(job.id).unwrap();
    let mut codes: Vec<_> = report
        .failures
        .iter()
        .map(|f| f.error.code.clone())
        .collect();
    codes.sort();
    assert_eq!(codes, ["unsupported", "unsupported.is_a_link"]);
    assert_eq!(files(&w.sb).into_keys().collect::<Vec<_>>(), ["plain.txt"]);
    assert_eq!(
        w.ops
            .open_archive_entry(&zip, "link-to-etc", &CancelToken::new())
            .await
            .unwrap_err()
            .code,
        "unsupported.is_a_link"
    );
}

#[tokio::test]
async fn an_entry_that_unpacks_to_more_than_it_declares_is_cut_off() {
    let w = World::new();
    // Ten megabytes of zeros that deflate to a few kilobytes, declared as
    // ten bytes: the shape of a zip bomb.
    let bomb = RawEntry {
        name: b"bomb.bin".to_vec(),
        data: vec![0u8; 10 * 1024 * 1024],
        claimed_size: Some(10),
        deflate: true,
        ..RawEntry::default()
    };
    put_bytes(
        &w.sa,
        "bomb.zip",
        raw_zip(&[bomb, raw("after.txt", "still extracted")]),
    );
    assert!(files(&w.sa)["bomb.zip"].len() < 20_000);
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "bomb.zip"),
            vec![],
            Some(ItemRef::new(w.b, "")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    let job = settled(&w.ops, job.id).await;
    assert_eq!(job.state, TransferState::Failed);
    assert!(
        job.error_code.as_deref().unwrap().starts_with("corrupt"),
        "{job:?}"
    );
    // Nothing of the bomb was kept, and at most a couple of megabytes of
    // it were ever asked of the store.
    assert_eq!(files(&w.sb).into_keys().collect::<Vec<_>>(), ["after.txt"]);
    let written: u64 =
        w.sb.log()
            .iter()
            .filter(|r| r.op == Op::Write)
            .map(|r| r.bytes)
            .sum();
    assert!(
        written < 3 * 1024 * 1024,
        "{written} bytes reached the store"
    );
}

#[tokio::test]
async fn two_entries_with_one_name_do_not_overwrite_each_other() {
    let w = World::new();
    put_bytes(
        &w.sa,
        "z.zip",
        raw_zip(&[raw("a.txt", "first"), raw("a.txt", "second")]),
    );
    let job = w
        .ops
        .extract(
            &ItemRef::new(w.a, "z.zip"),
            vec![],
            Some(ItemRef::new(w.b, "")),
            ClashPolicy::Replace,
        )
        .await
        .unwrap();
    settled(&w.ops, job.id).await;
    // One file, written once: whichever entry the index kept, the other
    // never replaced it, even under "replace".
    assert_eq!(files(&w.sb).len(), 1);
    assert_eq!(w.sb.count(Op::Write), 1);
}

#[tokio::test]
async fn a_file_that_is_not_a_zip_is_corrupt_not_a_crash() {
    let w = World::new();
    put(
        &w.sa,
        "fake.zip",
        "this is not a zip archive at all, just text",
    );
    put_bytes(&w.sa, "empty.zip", Vec::new());
    let mut truncated = raw_zip(&[raw("a.txt", "content")]);
    truncated.truncate(truncated.len() - 12);
    put_bytes(&w.sa, "cut.zip", truncated);
    for name in ["fake.zip", "empty.zip", "cut.zip"] {
        let zip = ItemRef::new(w.a, name);
        let error = w
            .ops
            .list_archive(&zip, "", SortSpec::default())
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Corrupt, "{name}: {error:?}");
        let job = w
            .ops
            .extract(
                &zip,
                vec![],
                Some(ItemRef::new(w.b, name)),
                ClashPolicy::Ask,
            )
            .await
            .unwrap();
        let job = settled(&w.ops, job.id).await;
        assert_eq!(job.error_code.as_deref(), Some("corrupt"), "{name}");
    }
    assert!(files(&w.sb).is_empty());
}

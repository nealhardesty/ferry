//! The line comparison: it is right, it is the shortest, and it knows
//! what it will not compare.

use super::*;
use crate::core::testing::{device_draft, started};

/// The right text rebuilt from the left one and the hunks: the check
/// that a comparison describes the change it claims to.
fn rebuilt(left: &str, comparison: &TextComparison) -> Vec<String> {
    let left: Vec<&str> = left.split_inclusive('\n').map(shown).collect();
    let mut out = Vec::new();
    let mut at = 0usize; // left lines consumed
    for hunk in &comparison.hunks {
        for line in &hunk.lines {
            if let Some(n) = line.left_line {
                let n = n as usize - 1;
                // What lies between hunks is unchanged.
                while at < n {
                    out.push(left[at].to_owned());
                    at += 1;
                }
                assert_eq!(left[n], line.text, "left line {} is what it says", n + 1);
                at = n + 1;
            }
            if let Some(n) = line.right_line {
                // A hunk that opens with an added line: the gap before
                // it is unchanged too.
                while out.len() + 1 < n as usize {
                    out.push(left[at].to_owned());
                    at += 1;
                }
            }
            match line.kind {
                DiffLineKind::Unchanged | DiffLineKind::Added => {
                    assert_eq!(line.right_line, Some(out.len() as u32 + 1));
                    out.push(line.text.clone());
                }
                DiffLineKind::Removed => assert_eq!(line.right_line, None),
            }
        }
    }
    while at < left.len() {
        out.push(left[at].to_owned());
        at += 1;
    }
    out
}

/// The length of the longest common subsequence, the slow sure way.
fn lcs(a: &[&str], b: &[&str]) -> usize {
    let mut row = vec![0usize; b.len() + 1];
    for x in a {
        let mut diagonal = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y {
                diagonal + 1
            } else {
                above.max(row[j])
            };
            diagonal = above;
        }
    }
    row[b.len()]
}

#[test]
fn spec_6_22_a_change_is_shown_with_its_lines_numbered_and_its_context() {
    let left = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n";
    let right = "one\ntwo\nTHREE\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\n";
    let found = compare_text(left.into(), right.into(), 1);
    assert_eq!(found.status, CompareStatus::Different);
    assert_eq!((found.left_lines, found.right_lines), (10, 11));
    assert_eq!((found.added, found.removed), (2, 1));
    assert!(!found.only_line_endings && !found.coarse);
    assert_eq!(found.hunks.len(), 2);
    let first = &found.hunks[0];
    assert_eq!(
        (
            first.left_start,
            first.left_count,
            first.right_start,
            first.right_count
        ),
        (2, 3, 2, 3)
    );
    let kinds: Vec<_> = first
        .lines
        .iter()
        .map(|l| (l.kind, l.text.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            (DiffLineKind::Unchanged, "two"),
            (DiffLineKind::Removed, "three"),
            (DiffLineKind::Added, "THREE"),
            (DiffLineKind::Unchanged, "four"),
        ]
    );
    assert_eq!(first.lines[1].left_line, Some(3));
    assert_eq!(first.lines[2].right_line, Some(3));
    let second = &found.hunks[1];
    assert_eq!(
        (
            second.left_start,
            second.left_count,
            second.right_start,
            second.right_count
        ),
        (10, 1, 10, 2)
    );
    assert_eq!(second.lines[1].text, "eleven");

    // With enough context the two hunks are one; with none they hold
    // only the changes.
    assert_eq!(compare_text(left.into(), right.into(), 4).hunks.len(), 1);
    let bare = compare_text(left.into(), right.into(), 0);
    assert_eq!(bare.hunks.len(), 2);
    assert_eq!(bare.hunks[1].left_count, 0);
    assert_eq!(bare.hunks[1].left_start, 0);
    assert!(
        bare.hunks
            .iter()
            .flat_map(|h| &h.lines)
            .all(|l| l.kind != DiffLineKind::Unchanged)
    );
}

#[test]
fn spec_6_22_the_same_and_the_empty() {
    let same = compare_text("a\nb\n".into(), "a\nb\n".into(), 3);
    assert_eq!(same.status, CompareStatus::Same);
    assert_eq!((same.left_lines, same.right_lines), (2, 2));
    assert!(same.hunks.is_empty());
    assert_eq!(
        compare_text(String::new(), String::new(), 3).status,
        CompareStatus::Same
    );

    let filled = compare_text(String::new(), "a\nb".into(), 3);
    assert_eq!(
        (filled.status, filled.added, filled.removed),
        (CompareStatus::Different, 2, 0)
    );
    assert_eq!(
        (filled.hunks[0].left_start, filled.hunks[0].left_count),
        (0, 0)
    );
    let emptied = compare_text("a\nb".into(), String::new(), 3);
    assert_eq!((emptied.added, emptied.removed), (0, 2));
}

#[test]
fn spec_6_22_a_difference_only_in_line_endings_says_so() {
    let found = compare_text("a\r\nb\r\n".into(), "a\nb\n".into(), 3);
    assert_eq!(found.status, CompareStatus::Different);
    assert!(found.only_line_endings);
    assert_eq!((found.added, found.removed), (2, 2));
    assert_eq!(
        found.hunks[0].lines[0].text, "a",
        "shown without its ending"
    );
    let last = compare_text("a\nb".into(), "a\nb\n".into(), 3);
    assert!(last.only_line_endings);
    assert_eq!((last.added, last.removed), (1, 1));
    assert!(!compare_text("a\nb\n".into(), "a\nc\n".into(), 3).only_line_endings);
}

#[test]
fn spec_6_22_what_is_not_text_or_too_large_is_not_compared() {
    assert_eq!(
        compare_bytes(b"a\0b", b"a\0c", 3).status,
        CompareStatus::NotText
    );
    assert_eq!(
        compare_bytes(b"text\n", &[0xff, 0xfe, 0x41, 0x00], 3).status,
        CompareStatus::NotText
    );
    assert_eq!(
        compare_bytes(&[0xc3, 0x28], b"text", 3).status,
        CompareStatus::NotText
    );
    // The same bytes are the same, text or not.
    assert_eq!(
        compare_bytes(b"\0\x01\x02", b"\0\x01\x02", 3).status,
        CompareStatus::Same
    );
    // A byte-order mark is not a difference in the first line.
    let marked = compare_bytes(b"\xEF\xBB\xBFa\nb\n", b"a\nB\n", 0);
    assert_eq!((marked.added, marked.removed), (1, 1));
    assert_eq!(marked.hunks[0].lines[0].text, "b");

    let (core, dir) = started();
    crate::runtime::block_on(async {
        let root = dir.path().join("files");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("big.txt"), vec![b'a'; 1024 * 1024 + 1]).unwrap();
        std::fs::write(root.join("small.txt"), b"a\n").unwrap();
        std::fs::write(root.join("other.txt"), b"b\n").unwrap();
        std::fs::write(root.join("image.bin"), [0u8, 159, 146, 150]).unwrap();
        let id = core
            .add_location(device_draft("Files", &root, true))
            .await?
            .id;
        let compared = |left: &str, right: &str| {
            core.compare_files(id, left.to_owned(), id, right.to_owned(), 3)
        };
        assert_eq!(
            compared("big.txt", "small.txt").await?.status,
            CompareStatus::TooLarge
        );
        assert_eq!(
            compared("small.txt", "big.txt").await?.status,
            CompareStatus::TooLarge
        );
        assert_eq!(
            compared("small.txt", "image.bin").await?.status,
            CompareStatus::NotText
        );
        assert_eq!(
            compared("small.txt", "small.txt").await?.status,
            CompareStatus::Same
        );
        let found = compared("small.txt", "other.txt").await?;
        assert_eq!(
            (found.status, found.added, found.removed),
            (CompareStatus::Different, 1, 1)
        );
        let missing = compared("small.txt", "gone.txt").await.unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn spec_6_22_files_too_far_apart_are_given_as_one_replacement() {
    let left: String = (0..4000).map(|i| format!("left {i}\n")).collect();
    let right: String = (0..4000).map(|i| format!("right {i}\n")).collect();
    let text = format!("head\n{left}tail\n");
    let other = format!("head\n{right}tail\n");
    let found = compare_text(text.clone(), other.clone(), 1);
    assert!(found.coarse);
    assert_eq!((found.added, found.removed), (4000, 4000));
    assert_eq!(found.hunks.len(), 1);
    assert_eq!(found.hunks[0].lines.first().unwrap().text, "head");
    assert_eq!(found.hunks[0].lines.last().unwrap().text, "tail");
    let want: Vec<&str> = other.lines().collect();
    assert_eq!(rebuilt(&text, &found), want);
}

/// A small generator, so that the test needs no dependency and replays.
struct Rng(u64);

impl Rng {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

#[test]
fn spec_6_22_every_comparison_rebuilds_the_right_side_and_is_the_shortest() {
    let mut rng = Rng(0x5EED_F00D_1234_5678);
    for round in 0..3000 {
        let alphabet = 2 + rng.next(5);
        let text = |rng: &mut Rng| -> String {
            let lines = rng.next(14);
            let mut out = String::new();
            for i in 0..lines {
                out.push((b'a' + rng.next(alphabet) as u8) as char);
                // Sometimes no ending on the last line, sometimes CRLF.
                if i + 1 < lines || rng.next(4) > 0 {
                    out.push_str(if rng.next(9) == 0 { "\r\n" } else { "\n" });
                }
            }
            out
        };
        let (left, right) = (text(&mut rng), text(&mut rng));
        let context = rng.next(4) as u32;
        let found = compare_text(left.clone(), right.clone(), context);
        let a: Vec<&str> = left.split_inclusive('\n').collect();
        let b: Vec<&str> = right.split_inclusive('\n').collect();
        if left == right {
            assert_eq!(found.status, CompareStatus::Same, "round {round}");
            continue;
        }
        assert_eq!(found.status, CompareStatus::Different, "round {round}");
        let want: Vec<&str> = b.iter().map(|line| shown(line)).collect();
        assert_eq!(
            rebuilt(&left, &found),
            want,
            "round {round}: {left:?} -> {right:?}"
        );
        // The shortest script keeps the longest common subsequence.
        let common = lcs(&a, &b);
        assert_eq!(
            found.removed as usize,
            a.len() - common,
            "round {round}: {left:?} -> {right:?}"
        );
        assert_eq!(found.added as usize, b.len() - common, "round {round}");
        // Hunks are in order, do not overlap, and count what they hold.
        let mut last_left = 0;
        for hunk in &found.hunks {
            let lefts = hunk.lines.iter().filter(|l| l.left_line.is_some()).count() as u32;
            let rights = hunk.lines.iter().filter(|l| l.right_line.is_some()).count() as u32;
            assert_eq!((hunk.left_count, hunk.right_count), (lefts, rights));
            if let Some(first) = hunk.lines.iter().find_map(|l| l.left_line) {
                assert!(first > last_left, "round {round}");
                assert_eq!(hunk.left_start, first);
                last_left = first + lefts - 1;
            }
        }
    }
}

#[test]
fn a_conflict_s_two_versions_are_compared() {
    use crate::sync_runs::RunTrigger;
    use crate::syncs::{SyncMode, new_sync_draft};
    let (core, dir) = started();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    crate::runtime::block_on(async {
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(a.join("notes.txt"), b"shared\nline\n").unwrap();
        let hub = core.add_location(device_draft("A", &a, true)).await?.id;
        let target = core.add_location(device_draft("B", &b, true)).await?.id;
        let sync = core
            .add_sync(new_sync_draft(
                "Pair".into(),
                hub,
                vec![target],
                SyncMode::TwoWay,
            ))
            .await?
            .sync
            .sync
            .id;
        // The first run only copies, so nobody is asked (SPEC §6.10).
        let first = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert!(!first.needs_approval, "{first:?}");
        // Both sides change the file.
        std::fs::write(a.join("notes.txt"), b"shared\nline from the hub\n").unwrap();
        std::fs::write(
            b.join("notes.txt"),
            b"shared\nline from the target, longer\n",
        )
        .unwrap();
        core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        let conflicts = core.conflicts(Some(sync), false, None, 10).await?.conflicts;
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        let found = core.compare_conflict(conflicts[0].id, 3).await?;
        assert_eq!(found.status, CompareStatus::Different);
        assert_eq!((found.added, found.removed), (1, 1));
        let texts: Vec<&str> = found.hunks[0]
            .lines
            .iter()
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(texts[0], "shared");
        assert!(
            texts.contains(&"line from the hub") && texts.contains(&"line from the target, longer")
        );
        let unknown = core.compare_conflict(9999, 3).await.unwrap_err();
        assert_eq!(unknown.kind(), ErrorKind::NotFound);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

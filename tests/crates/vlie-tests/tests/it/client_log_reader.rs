// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use vlie::client::management::logs::{Reader, last_lines};
use vlie::daemon::{self, LOG_KEPT};

#[test]
fn the_last_lines_keep_their_ends() {
    for (text, count, expected) in [
        ("a\nb\nc\n", 2, "b\nc\n"),
        ("a\nb\nc", 2, "b\nc"),
        ("1\n2\n3\n4\n5\n6\n7\n", 5, "3\n4\n5\n6\n7\n"),
        ("a\nb\n", 5, "a\nb\n"),
        ("a\n\n", 1, "\n"),
        ("a\n", 0, ""),
        ("", 3, ""),
    ] {
        assert_eq!(
            last_lines(text.as_bytes(), count),
            expected.as_bytes(),
            "{count} of {text:?}"
        );
    }
}

/// Adds `text` to the log at `path`, after rotating it when `rotate`, as
/// a writer does.
fn add(path: &Path, rotate: bool, text: &str) {
    let _lock = daemon::lock_log(path).unwrap();
    if rotate {
        for older in (1..LOG_KEPT).rev() {
            let from = daemon::log_generation(path, older - 1);
            if from.exists() {
                std::fs::rename(from, daemon::log_generation(path, older)).unwrap();
            }
        }
    }
    let mut file = File::options()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// A new file of the old one's length is another file, and several
/// rotations between two looks lose no retained record.
#[test]
fn a_reader_follows_every_retained_generation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    let mut reader = Reader::new(&path);
    let mut read = || String::from_utf8(reader.read_new().unwrap()).unwrap();
    assert_eq!(read(), "");
    add(&path, false, "one\n");
    assert_eq!(read(), "one\n");
    add(&path, true, "two\n");
    assert_eq!(read(), "two\n");
    add(&path, false, "six\n");
    add(&path, true, "ten\n");
    add(&path, true, "end\n");
    assert_eq!(read(), "six\nten\nend\n");
    // The held file leaves the retained ones.
    for text in ["a\n", "b\n", "c\n", "d\n"] {
        add(&path, true, text);
    }
    assert_eq!(read(), "b\nc\nd\n");
}

#[test]
fn zero_initial_lines_skip_history_and_follow_new_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    let mut empty = Reader::new(&path);
    assert!(empty.read_initial(Some(0)).unwrap().is_empty());
    assert!(!empty.has_log());
    add(&path, false, "old\n");
    assert_eq!(empty.read_new().unwrap(), b"old\n");
    add(&path, true, "newest\n");
    let mut reader = Reader::new(&path);
    let initial = reader.read_initial(Some(0)).unwrap();
    assert!(initial.is_empty());
    assert!(reader.has_log());
    add(&path, false, "next\n");
    add(&path, true, "rotated\n");
    assert_eq!(reader.read_new().unwrap(), b"next\nrotated\n");
}

#[test]
fn a_reader_beside_a_rotating_writer_repeats_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    let mut reader = Reader::new(&path);
    let mut text = Vec::new();
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            for number in 0..300 {
                add(&path, number % 3 == 0, &format!("{number}\n"));
            }
        });
        while !writer.is_finished() {
            text.extend(reader.read_new().unwrap());
        }
    });
    text.extend(reader.read_new().unwrap());
    let numbers: Vec<u32> = String::from_utf8(text)
        .unwrap()
        .lines()
        .map(|line| line.parse().unwrap())
        .collect();
    assert!(numbers.is_sorted_by(|a, b| a < b), "{numbers:?}");
    assert_eq!(numbers.last(), Some(&299));
}

#[test]
fn a_small_nonzero_tail_does_not_read_an_inaccessible_older_generation() {
    use std::io;
    use vlie::client::management::logs::{TailRead, read_tail};
    let read = |generation, operation: TailRead<'_>| {
        if generation == 0 {
            let TailRead::Append(output) = operation else {
                panic!("expected a history read")
            };
            output.extend_from_slice(b"first\nsecond\nthird\n");
            Ok(true)
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    };
    assert_eq!(read_tail(1, read).unwrap(), b"third\n");
    assert_eq!(read_tail(2, read).unwrap(), b"second\nthird\n");
    assert_eq!(
        read_tail(3, read).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
}

#[test]
fn a_log_tail_across_generations_treats_their_bytes_as_one_stream() {
    use vlie::client::management::logs::{TailRead, read_tail};
    for generations in [
        [b"third\n".as_slice(), b"second\n", b"first\n"],
        [b"ird\n".as_slice(), b"second\nth", b"first\n"],
        [b"".as_slice(), b"second\n", b"first\n"],
        [b"third".as_slice(), b"second\n", b"first\n"],
        [b"\n".as_slice(), b"\n", b"first"],
        [b"\xff".as_slice(), b"", b"\n"],
    ] {
        let history: Vec<u8> = generations
            .iter()
            .rev()
            .flat_map(|bytes| bytes.iter().copied())
            .collect();
        for count in [0, 1, 2, 3, 5, usize::MAX] {
            let tail = read_tail(count, |generation, operation| {
                match operation {
                    TailRead::Append(output) => output.extend_from_slice(generations[generation]),
                    TailRead::SeekEnd => assert_eq!(count, 0),
                }
                Ok(true)
            })
            .unwrap();
            assert_eq!(
                tail,
                last_lines(&history, count),
                "{generations:?}, {count}"
            );
        }
    }
}

#[test]
fn native_tail_keeps_the_newest_file_position_without_opening_unneeded_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    add(&path, false, "first\nsecond\nthird\n");
    // Opening and reading this older generation as a file fails on both
    // Unix and Windows even when the test user has elevated permissions.
    std::fs::create_dir(daemon::log_generation(&path, 1)).unwrap();
    let mut zero = Reader::new(&path);
    assert!(zero.read_initial(Some(0)).unwrap().is_empty());
    assert!(zero.has_log());
    let mut reader = Reader::new(&path);
    assert_eq!(reader.read_initial(Some(1)).unwrap(), b"third\n");
    assert!(reader.has_log());
    add(&path, false, "new record\n");
    assert_eq!(reader.read_new().unwrap(), b"new record\n");
    assert_eq!(zero.read_new().unwrap(), b"new record\n");
    assert!(Reader::new(&path).read_initial(Some(4)).is_err());
}

#[test]
fn a_zero_tail_seeks_only_the_newest_existing_generation() {
    use vlie::client::management::logs::{TailRead, read_tail};
    let mut sought = Vec::new();
    let tail = read_tail(0, |generation, operation| {
        assert!(matches!(operation, TailRead::SeekEnd));
        sought.push(generation);
        assert!(generation <= 1, "older history must not be opened");
        Ok(generation == 1)
    })
    .unwrap();
    assert!(tail.is_empty());
    assert_eq!(sought, [0, 1]);
}

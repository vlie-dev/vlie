// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{self, ErrorKind, Read, Write as _};
use std::path::Path;

use vlie::daemon::{LOG_KEPT, log_generation};
use vlied_logging::log::{RecordLimit, RotatingLog};

const LIMIT: u64 = 10 * 1024 * 1024;
const CUT: &[u8] = b"~\n";

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn the_log_rotates_at_its_limit_and_keeps_three_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/vlie/vlied-x.log");
    let mut log = RotatingLog::with_limit(&path, 8).unwrap();
    for record in ["one\n", "two\n", "three\n", "four\n", "five\n"] {
        log.write_all(record.as_bytes()).unwrap();
    }
    assert_eq!(read(&path), "five\n");
    assert_eq!(read(&log_generation(&path, 1)), "four\n");
    assert_eq!(read(&log_generation(&path, 2)), "three\n");
    assert!(!log_generation(&path, 3).exists());
}

#[test]
fn no_record_takes_a_file_past_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    let mut log = RotatingLog::open(&path).unwrap();
    let limit = usize::try_from(LIMIT).unwrap();
    log.write_all(&vec![b'a'; limit]).unwrap();
    assert!(!log_generation(&path, 1).exists(), "it fits exactly");
    log.write_all(&vec![b'b'; limit + 100]).unwrap();
    let cut = fs::read(&path).unwrap();
    assert_eq!(cut.len(), limit);
    assert!(cut.ends_with(CUT));
    assert!(cut[..limit - CUT.len()].iter().all(|byte| *byte == b'b'));
    assert_eq!(fs::metadata(log_generation(&path, 1)).unwrap().len(), LIMIT);
}

#[test]
fn truncation_borrows_the_record_prefix_and_respects_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let record = b"longer than the file\n";
    for limit in 0..=record.len() + 2 {
        let path = dir.path().join(format!("vlied-{limit}.log"));
        let mut log = RotatingLog::with_limit(&path, limit as u64).unwrap();
        let (prefix, marker) = RecordLimit::new(limit as u64).bounded(record);
        assert_eq!(prefix.as_ptr(), record.as_ptr());
        let expected = if limit >= record.len() {
            record.to_vec()
        } else {
            let mut expected = record[..limit.saturating_sub(CUT.len())].to_vec();
            expected.extend(CUT.iter().take(limit));
            expected
        };
        assert_eq!([prefix, marker].concat(), expected);
        assert_eq!(log.write(record).unwrap(), record.len());
        assert_eq!(fs::read(path).unwrap(), expected);
    }
}

#[test]
fn log_creation_lock_and_reopen_failures_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied.log");
    fs::write(&path, "existing").unwrap();
    assert!(RotatingLog::open(&path.join("nested.log")).is_err());
    let mut log = RotatingLog::open(&path).unwrap();
    let mut lock_path = path.as_os_str().to_os_string();
    lock_path.push(".writers");
    fs::create_dir(&lock_path).unwrap();
    assert!(log.write_all(b"record").is_err());
    assert_eq!(read(&path), "existing");
    fs::remove_dir(&lock_path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(RotatingLog::open(&path).is_err());
    assert!(log.copy_from(&b"relayed record"[..]).is_err());
}

/// A log that can't be renamed keeps its newest record alone.
#[test]
fn a_log_that_cannot_rotate_starts_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    // The older file can't take the place of a directory that holds one.
    let oldest = log_generation(&path, 2);
    fs::create_dir(&oldest).unwrap();
    fs::write(oldest.join("held"), "").unwrap();
    fs::write(log_generation(&path, 1), "old\n").unwrap();
    let mut log = RotatingLog::with_limit(&path, 8).unwrap();
    for record in ["one\n", "two\n", "three\n", "4\n"] {
        log.write_all(record.as_bytes()).unwrap();
    }
    assert_eq!(read(&path), "three\n4\n");
    assert_eq!(read(&log_generation(&path, 1)), "old\n");
}

/// What the relay reads from the daemon's standard error rotates too.
#[test]
fn relayed_output_rotates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    let mut log = RotatingLog::with_limit(&path, 8).unwrap();
    log.copy_from(&b"fatal: overflow\n"[..]).unwrap();
    log.copy_from(&b"again\n"[..]).unwrap();
    assert_eq!(read(&path), "again\n");
    assert_eq!(read(&log_generation(&path, 1)), "fatal:~\n");
}

#[test]
fn relay_retries_interrupted_reads_and_reports_other_read_errors() {
    struct InterruptedThenFailed {
        step: usize,
    }

    impl Read for InterruptedThenFailed {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.step += 1;
            match self.step {
                1 => Err(ErrorKind::Interrupted.into()),
                2 => {
                    buf[..3].copy_from_slice(b"ok\n");
                    Ok(3)
                }
                _ => Err(io::Error::other("relay read failed")),
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied.log");
    let mut log = RotatingLog::open(&path).unwrap();
    let error = log
        .copy_from(InterruptedThenFailed { step: 0 })
        .unwrap_err();
    assert_eq!(error.to_string(), "relay read failed");
    assert_eq!(read(&path), "ok\n");
}

/// Writers with handles of their own, as workers have, lose no retained
/// record to each other's rotations and tear none.
#[test]
fn concurrent_writers_share_the_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vlied-x.log");
    std::thread::scope(|scope| {
        for writer in 0..4 {
            let path = &path;
            scope.spawn(move || {
                let mut log = RotatingLog::with_limit(path, 64).unwrap();
                for number in 0..100 {
                    let record = format!("w{writer} {number:03}\n");
                    log.write_all(record.as_bytes()).unwrap();
                }
            });
        }
    });
    for generation in 0..LOG_KEPT {
        let text = read(&log_generation(&path, generation));
        assert!(text.len() <= 64, "{text:?}");
        assert!(text.ends_with('\n'), "{text:?}");
        assert!(text.lines().all(|line| line.len() == 6), "{text:?}");
    }
    assert!(!log_generation(&path, LOG_KEPT).exists());
}

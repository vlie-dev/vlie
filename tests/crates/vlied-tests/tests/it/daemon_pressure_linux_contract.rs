// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "linux")]

use std::time::Duration;
use vlied::daemon::pressure::linux::{SAMPLE, read_stall_total, stall_total, warns};

#[test]
fn stall_totals_handle_boundaries_and_malformed_samples() {
    let _cache = crate::engine_test_cache();
    for total in [0, 1, 200_000, u64::MAX] {
        let sample = format!("some avg10=0.00 total={total}\nfull total=1\n");
        assert_eq!(stall_total(&sample), Some(total));
    }
    for sample in [
        "",
        "some avg10=0.00",
        "some total=",
        "some total=-1",
        "some total=18446744073709551616",
    ] {
        assert_eq!(stall_total(sample), None, "{sample:?}");
    }
    assert!(warns(u64::MAX, Duration::from_secs(2)));
    assert!(!warns(0, Duration::ZERO));
}

#[test]
fn pressure_file_samples_are_bounded_and_complete() {
    let _cache = crate::engine_test_cache();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("pressure");
    assert_eq!(read_stall_total(&path), None);
    let sample = "some avg10=0.00 total=1234\nfull total=1\n";
    std::fs::write(&path, sample).unwrap();
    assert_eq!(read_stall_total(&path), Some(1234));
    for size in [4096, 4097] {
        std::fs::write(
            &path,
            format!("{sample}{}", " ".repeat(size - sample.len())),
        )
        .unwrap();
        assert_eq!(read_stall_total(&path), (size == 4096).then_some(1234));
    }
    std::fs::write(&path, b"some total=1234\n\xff").unwrap();
    assert_eq!(read_stall_total(&path), None);
    assert_eq!(read_stall_total(directory.path()), None);
    let fifo = directory.path().join("fifo");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(read_stall_total(&fifo), None);
}

#[test]
fn a_tenth_of_the_time_stalled_is_a_warning() {
    let _cache = crate::engine_test_cache();
    let text = "some avg10=0.00 avg60=0.00 avg300=0.00 total=1234\n\
                full avg10=0.00 avg60=0.00 avg300=0.00 total=99\n";
    assert_eq!(stall_total(text), Some(1234));
    assert_eq!(stall_total("full total=1\n"), None);
    assert!(!warns(0, SAMPLE));
    assert!(!warns(199_999, SAMPLE));
    assert!(warns(200_000, SAMPLE));
}

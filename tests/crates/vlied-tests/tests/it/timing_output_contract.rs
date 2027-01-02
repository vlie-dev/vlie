// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::time::Duration;
use vlied::timings::*;

fn capture_summary(timings: &[vlied_check::FileTiming], dest: &str) -> String {
    use std::io::Read as _;
    let (mut reader, writer) = std::io::pipe().unwrap();
    {
        let scope =
            vlie_lsp_protocol::logging::Scope::for_command(writer, "check", PathBuf::from("."));
        let _context = scope.context().enter();
        report_file_timings(timings, dest);
    }
    let mut text = String::new();
    reader.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn timing_summary_orders_files_and_handles_zero_wall_time() {
    let timings: Vec<_> = [("slow.java", 3), ("zero.kt", 0), ("fast.kt", 1)]
        .into_iter()
        .map(|(name, seconds)| vlied_check::FileTiming {
            path: PathBuf::from(name),
            lines: 6,
            bodies: 1,
            wall: Duration::from_secs(seconds),
        })
        .collect();
    let (summary, ranked) = crate::count_trace_target("vlied::timings::ranked_files", || {
        capture_summary(&timings, "1")
    });
    assert_eq!(ranked, 1);
    assert!(summary.contains("top 1 75.0%, top 10 100.0%"), "{summary}");
    assert!(summary.find("slow.java").unwrap() < summary.find("fast.kt").unwrap());
    assert!(summary.find("fast.kt").unwrap() < summary.find("zero.kt").unwrap());
    assert!(!summary.contains("NaN"));
    assert_eq!(capture_summary(&timings, ""), summary);

    let ((), zero_ranked) = crate::count_trace_target("vlied::timings::ranked_files", || {
        assert!(capture_summary(&timings[1..2], "1").is_empty());
        let zero_timings: Vec<_> = (0..256)
            .map(|index| vlied_check::FileTiming {
                path: PathBuf::from(format!("zero{index}.kt")),
                lines: 6,
                bodies: 1,
                wall: Duration::ZERO,
            })
            .collect();
        assert!(capture_summary(&zero_timings, "1").is_empty());
    });
    assert_eq!(zero_ranked, 0);
    let dir = tempfile::tempdir().unwrap();
    assert!(
        capture_summary(&timings, dir.path().to_str().unwrap()).contains("Could not write timings")
    );
}

#[test]
fn timing_writer_reports_write_and_flush_failures() {
    struct FailedDestination {
        write_fails: bool,
    }

    impl std::io::Write for FailedDestination {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.write_fails {
                Err(std::io::ErrorKind::StorageFull.into())
            } else {
                Ok(bytes.len())
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::StorageFull.into())
        }
    }

    let timing = vlied_check::FileTiming {
        path: PathBuf::from("A.java"),
        lines: 1,
        bodies: 0,
        wall: Duration::ZERO,
    };
    for write_fails in [false, true] {
        let error = write_file_timings(
            FailedDestination { write_fails },
            std::slice::from_ref(&timing),
        )
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
    }
}

#[test]
fn timing_json_lines_round_trip_file_names() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("timings.jsonl");
    report_file_timings(&[], output.to_str().unwrap());
    assert!(!output.exists());
    let timings: Vec<_> = (0u8..=127)
        .map(|code| vlied_check::FileTiming {
            path: PathBuf::from(format!("file{}é.java", char::from(code))),
            lines: usize::from(code),
            bodies: 2,
            wall: Duration::from_nanos(u64::from(code)),
        })
        .collect();
    report_file_timings(&timings, output.to_str().unwrap());
    let contents = std::fs::read_to_string(output).unwrap();
    let records: Vec<serde_json::Value> = contents
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), timings.len());
    for (record, timing) in records.iter().zip(&timings) {
        assert_eq!(record["path"], timing.path.to_string_lossy().as_ref());
        assert_eq!(record["lines"], timing.lines);
        assert_eq!(record["bodies"], timing.bodies);
        assert_eq!(record["wall_ns"], timing.wall.as_nanos() as u64);
    }
}

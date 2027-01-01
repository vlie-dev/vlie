// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tokio::io::AsyncWriteExt as _;

use vlied::daemon::mcp::sync::Report;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// What a worker wrote survives a process it left behind that holds the
/// stream open, and the stream closes with the report.
#[test]
fn a_report_ends_while_its_stream_is_held_open() {
    let _cache = crate::engine_test_cache();
    runtime().block_on(async {
        let (mut held, stream) = tokio::io::duplex(8);
        let mut report = Report::new(Some(Box::new(stream)));
        // More than the stream holds, so the worker needs its reader.
        let worker = async {
            held.write_all(b"Error: the build failed\n").await.unwrap();
            2
        };
        assert_eq!(report.read_during(worker).await, 2);
        assert_eq!(report.finish().await, "Error: the build failed\n");
        assert!(held.write_all(b"later").await.is_err());
    });
}

/// A stream that ended before its worker leaves only the worker to wait
/// for.
#[test]
fn a_report_outlives_its_stream() {
    let _cache = crate::engine_test_cache();
    runtime().block_on(async {
        let mut report = Report::new(Some(Box::new(&b"warning: old model\n"[..])));
        let worker = tokio::time::sleep(std::time::Duration::from_millis(20));
        report.read_during(worker).await;
        assert!(report.stream_ended());
        assert_eq!(report.finish().await, "warning: old model\n");
    });
}

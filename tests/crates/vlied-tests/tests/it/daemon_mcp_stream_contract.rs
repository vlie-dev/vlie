// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read as _, Write as _};

use std::io;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::watch;
use tokio::time::Instant;
use vlied::daemon::mcp::stream::{Interruptible, write_during_shutdown};
use vlied::daemon::session::McpStop;

#[test]
fn graceful_shutdown_writes_available_terminal_bytes() {
    let _cache = crate::engine_test_cache();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_time()
        .build()
        .unwrap();
    for reason in [McpStop::Interrupted, McpStop::shutdown()] {
        let (stop, stopped) = watch::channel(McpStop::Running);
        let (output, mut reader) = tokio::io::duplex(16);
        let mut output = Interruptible::new(output, runtime.handle().clone(), stopped);
        stop.send_replace(reason);
        let written = output.write(b"terminal");
        if matches!(reason, McpStop::Shutdown { .. }) {
            assert_eq!(written.unwrap(), 8);
            let mut bytes = [0; 8];
            runtime.block_on(reader.read_exact(&mut bytes)).unwrap();
            assert_eq!(&bytes, b"terminal");
        } else {
            assert_eq!(written.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        }
    }
}

#[tokio::test]
async fn shutdown_waits_for_a_reader_to_drain_a_full_stream() {
    let _cache = crate::engine_test_cache();
    use std::future::Future as _;
    use std::task::{Context, Poll, Waker};

    let (mut output, mut reader) = tokio::io::duplex(4);
    output.write_all(b"old\n").await.unwrap();
    let mut write = std::pin::pin!(write_during_shutdown(
        &mut output,
        b"next",
        Instant::now() + std::time::Duration::from_secs(30)
    ));
    // Poll while the buffer is full so the regression does not depend on
    // how the reader and writer tasks happen to be scheduled.
    assert!(matches!(
        write.as_mut().poll(&mut Context::from_waker(Waker::noop())),
        Poll::Pending
    ));
    let mut prior = [0; 4];
    reader.read_exact(&mut prior).await.unwrap();
    assert_eq!(&prior, b"old\n");
    assert_eq!(write.await.unwrap(), 4);
    let mut terminal = [0; 4];
    reader.read_exact(&mut terminal).await.unwrap();
    assert_eq!(&terminal, b"next");
}

#[tokio::test]
async fn an_expired_shutdown_deadline_refuses_even_a_ready_stream() {
    let _cache = crate::engine_test_cache();
    let (mut output, _reader) = tokio::io::duplex(4);
    let deadline = Instant::now() - std::time::Duration::from_secs(1);
    let error = write_during_shutdown(&mut output, b"late", deadline)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
}

/// A stopped session's threads leave a read and a write that the other
/// side never answers.
#[test]
fn a_stop_ends_a_blocked_read_and_a_blocked_write() {
    let _cache = crate::engine_test_cache();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_time()
        .build()
        .unwrap();
    let (stop, stopped) = watch::channel(McpStop::Running);
    let stream = |stream| Interruptible::new(stream, runtime.handle().clone(), stopped.clone());
    let (_silent, input) = tokio::io::duplex(1);
    let (output, _unread) = tokio::io::duplex(1);
    let (mut input, mut output) = (stream(input), stream(output));
    assert_eq!(output.write(b"a").unwrap(), 1);
    std::thread::scope(|scope| {
        let read = scope.spawn(move || input.read(&mut [0]));
        let write = scope.spawn(move || output.write(b"b"));
        stop.send_replace(McpStop::shutdown());
        assert_eq!(read.join().unwrap().unwrap(), 0);
        let error = write.join().unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    });
}

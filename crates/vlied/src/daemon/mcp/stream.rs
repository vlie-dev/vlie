// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A session's end of a stream the daemon's runtime carries.

use std::io;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::time::Instant;

use super::McpStop;

/// A blocking stream whose waits end once the session is stopped, though the
/// client neither closes its input nor reads its output.
pub(super) struct Interruptible {
    stream: DuplexStream,
    runtime: Handle,
    stopped: watch::Receiver<McpStop>,
}

impl Interruptible {
    /// A stream for threads outside the runtime.
    pub(super) fn new(
        stream: DuplexStream,
        runtime: Handle,
        stopped: watch::Receiver<McpStop>,
    ) -> Self {
        Self {
            stream,
            runtime,
            stopped,
        }
    }
}

/// Ends once the session is stopped, or its call is gone.
async fn stop(stopped: &mut watch::Receiver<McpStop>) -> McpStop {
    stopped
        .wait_for(|reason| *reason != McpStop::Running)
        .await
        .map_or(McpStop::Interrupted, |reason| *reason)
}

impl io::Read for Interruptible {
    /// Reads as at the end of the input once the session is stopped.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let (stream, stopped) = (&mut self.stream, &mut self.stopped);
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                _ = stop(stopped) => Ok(0),
                read = stream.read(buffer) => read,
            }
        })
    }
}

async fn write_during_shutdown(
    stream: &mut DuplexStream,
    bytes: &[u8],
    deadline: Instant,
) -> io::Result<usize> {
    tokio::select! {
        biased;
        () = tokio::time::sleep_until(deadline) => Err(io::ErrorKind::BrokenPipe.into()),
        written = stream.write(bytes) => written,
    }
}

impl io::Write for Interruptible {
    /// On server shutdown, allows the relay to drain the stream until the
    /// shared shutdown deadline. Interrupted sessions fail immediately.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let (stream, stopped) = (&mut self.stream, &mut self.stopped);
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                reason = stop(stopped) => {
                    if let McpStop::Shutdown { deadline } = reason {
                        write_during_shutdown(stream, bytes, deadline).await
                    } else {
                        Err(io::ErrorKind::BrokenPipe.into())
                    }
                },
                written = stream.write(bytes) => written,
            }
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        // What was written is with the reader already.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use super::*;

    #[test]
    fn graceful_shutdown_writes_available_terminal_bytes() {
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
}

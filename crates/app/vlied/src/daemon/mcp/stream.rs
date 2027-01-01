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
pub struct Interruptible {
    stream: DuplexStream,
    runtime: Handle,
    stopped: watch::Receiver<McpStop>,
}

impl Interruptible {
    /// A stream for threads outside the runtime.
    pub fn new(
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

pub async fn write_during_shutdown(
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

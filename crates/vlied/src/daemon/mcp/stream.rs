// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A session's end of a stream the daemon's runtime carries.

use std::io;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::runtime::Handle;
use tokio::sync::watch;

/// A blocking stream whose waits end once the session is stopped, though the
/// client neither closes its input nor reads its output.
pub(super) struct Interruptible {
    stream: DuplexStream,
    runtime: Handle,
    stopped: watch::Receiver<bool>,
}

impl Interruptible {
    /// A stream for threads outside the runtime.
    pub(super) fn new(
        stream: DuplexStream,
        runtime: Handle,
        stopped: watch::Receiver<bool>,
    ) -> Self {
        Self {
            stream,
            runtime,
            stopped,
        }
    }
}

/// Ends once the session is stopped, or its call is gone.
async fn stop(stopped: &mut watch::Receiver<bool>) {
    drop(stopped.wait_for(|stopped| *stopped).await);
}

impl io::Read for Interruptible {
    /// Reads as at the end of the input once the session is stopped.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let (stream, stopped) = (&mut self.stream, &mut self.stopped);
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                () = stop(stopped) => Ok(0),
                read = stream.read(buffer) => read,
            }
        })
    }
}

impl io::Write for Interruptible {
    /// Fails as into a closed pipe once the session is stopped.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let (stream, stopped) = (&mut self.stream, &mut self.stopped);
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                () = stop(stopped) => Err(io::ErrorKind::BrokenPipe.into()),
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

    /// A stopped session's threads leave a read and a write that the other
    /// side never answers.
    #[test]
    fn a_stop_ends_a_blocked_read_and_a_blocked_write() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let (stop, stopped) = watch::channel(false);
        let stream = |stream| Interruptible::new(stream, runtime.handle().clone(), stopped.clone());
        let (_silent, input) = tokio::io::duplex(1);
        let (output, _unread) = tokio::io::duplex(1);
        let (mut input, mut output) = (stream(input), stream(output));
        assert_eq!(output.write(b"a").unwrap(), 1);
        std::thread::scope(|scope| {
            let read = scope.spawn(move || input.read(&mut [0]));
            let write = scope.spawn(move || output.write(b"b"));
            stop.send_replace(true);
            assert_eq!(read.join().unwrap().unwrap(), 0);
            let error = write.join().unwrap().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        });
    }
}

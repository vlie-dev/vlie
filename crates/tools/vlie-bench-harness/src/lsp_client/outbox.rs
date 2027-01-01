// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The client's output: each message framed, written and stamped by one
//! thread.

use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::WaitError;

/// Frames queued for the thread that writes them. The thread stamps each
/// frame as it starts to write it, and a server that stops reading blocks
/// that thread and not the client's.
pub(super) struct Outbox {
    frames: Sender<Vec<u8>>,
    written: Receiver<std::io::Result<Instant>>,
    /// The frames queued and not yet known to be written.
    unwritten: usize,
}

impl Outbox {
    pub(super) fn new(mut writer: impl Write + Send + 'static) -> Self {
        let (frames, queued) = channel::<Vec<u8>>();
        let (done, written) = channel();
        std::thread::spawn(move || {
            for frame in queued {
                let at = Instant::now();
                let result = writer.write_all(&frame).and_then(|()| writer.flush());
                if done.send(result.map(|()| at)).is_err() {
                    return;
                }
            }
        });
        Self {
            frames,
            written,
            unwritten: 0,
        }
    }

    /// Queue `message`, framed, behind the ones not written yet.
    pub(super) fn queue(&mut self, message: &Value) {
        let body = message.to_string();
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        // The writer outlives the outbox, so the queue is always open.
        if self.frames.send(frame.into_bytes()).is_ok() {
            self.unwritten += 1;
        }
    }

    /// Wait up to `limit` until every queued frame is written, and return the
    /// instant the last one's first byte went out. A write fails only when
    /// the server's input is closed.
    pub(super) fn flush(&mut self, limit: Duration) -> Result<Instant, WaitError> {
        let deadline = Instant::now() + limit;
        let mut last = Err(WaitError::Exited);
        while self.unwritten > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            last = match self.written.recv_timeout(left) {
                Ok(result) => result.map_err(|_| WaitError::Exited),
                Err(RecvTimeoutError::Timeout) => return Err(WaitError::Timeout),
                Err(RecvTimeoutError::Disconnected) => return Err(WaitError::Exited),
            };
            self.unwritten -= 1;
        }
        last
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A server that reads nothing holds a send up to its limit and no
    /// longer, and the message it left unread still goes first.
    #[test]
    fn a_message_a_server_never_reads_ends_at_the_limit() {
        struct Held {
            release: Receiver<()>,
            taken: Sender<Vec<u8>>,
        }

        impl Write for Held {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let _ = self.release.recv();
                let _ = self.taken.send(bytes.to_vec());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let (open, release) = channel();
        let (taken, written) = channel();
        let mut outbox = Outbox::new(Held { release, taken });
        outbox.queue(&json!("one"));
        let short = Duration::from_millis(20);
        assert_eq!(outbox.flush(short), Err(WaitError::Timeout));
        outbox.queue(&json!("two"));
        assert_eq!(outbox.flush(short), Err(WaitError::Timeout));
        // Taken first: the writer may stamp "two" as soon as `open` is gone.
        let unblocked = Instant::now();
        drop(open);
        assert!(outbox.flush(Duration::from_secs(5)).unwrap() >= unblocked);
        let bodies: Vec<String> = written
            .try_iter()
            .map(|frame| String::from_utf8(frame).unwrap())
            .collect();
        assert_eq!(
            bodies,
            [
                "Content-Length: 5\r\n\r\n\"one\"",
                "Content-Length: 5\r\n\r\n\"two\""
            ]
        );
    }
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The client's output: each message framed, written and stamped by one
//! thread.

use std::io::Write;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{EventClock, WaitError};

/// Frames queued for the thread that writes them. The thread stamps each
/// frame as it starts to write it, and a server that stops reading blocks
/// that thread and not the client's.
pub struct Outbox {
    frames: Sender<Vec<u8>>,
    written: Receiver<std::io::Result<Instant>>,
    /// The frames queued and not yet known to be written.
    unwritten: usize,
}

impl Outbox {
    /// Starts a writer for framed messages.
    pub fn new(mut writer: impl Write + Send + 'static, clock: Arc<dyn EventClock>) -> Self {
        let (frames, queued) = channel::<Vec<u8>>();
        let (done, written) = channel();
        std::thread::spawn(move || {
            for frame in queued {
                let at = clock.now();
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
    pub fn queue(&mut self, message: &Value) {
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
    pub fn flush(&mut self, limit: Duration) -> Result<Instant, WaitError> {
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

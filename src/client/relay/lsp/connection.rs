// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The transport state and retry budget for daemon calls.

use std::collections::VecDeque;

use serde_json::Value;
use tokio::time::Instant;
use vlie::daemon::{CALL_ID, CHUNK, Method};
use vlie_ipc::{Message, Sender, StreamKind};

use super::super::mirror::{Frames, frame};
use super::{REPLAY_TIMEOUT, RETRY_LIMIT, RETRY_WINDOW};

#[derive(Clone, Copy, PartialEq, Eq)]
/// The stages of initializing a replacement and carrying live traffic.
pub(super) enum Phase {
    Starting,
    Initializing,
    Replaying,
    Live,
}

/// Framing and flow control that belongs to a single daemon connection.
pub(super) struct Connection {
    pub(super) phase: Phase,
    pub(super) deadline: Instant,
    pub(super) credit: usize,
    pub(super) frames: Frames,
    pub(super) outgoing: VecDeque<Vec<u8>>,
    offset: usize,
}

impl Connection {
    pub(super) fn new(method: Method) -> Self {
        Self {
            phase: if method == Method::LspReconnect {
                Phase::Starting
            } else {
                Phase::Live
            },
            deadline: Instant::now() + REPLAY_TIMEOUT,
            credit: 0,
            frames: Frames::default(),
            outgoing: VecDeque::new(),
            offset: 0,
        }
    }

    pub(super) fn queue(&mut self, message: &Value) {
        self.outgoing.push_back(frame(message));
    }

    pub(super) async fn send(&mut self, sender: &mut Sender) {
        if let Some(frame) = self.outgoing.front() {
            let end = (self.offset + CHUNK).min(frame.len());
            // A response may already be queued behind a closed input pipe.
            // Receiving the response or EOF determines the call outcome.
            drop(
                sender
                    .send(&Message::Stream {
                        id: CALL_ID,
                        kind: StreamKind::Stdin,
                        bytes: frame[self.offset..end].to_vec(),
                    })
                    .await,
            );
            self.credit -= 1;
            self.offset = end;
            if end == frame.len() {
                self.outgoing.pop_front();
                self.offset = 0;
            }
        }
    }
}

#[derive(Default)]
/// Tracks failed replacements until the bridge has a stable connection.
pub(super) struct Failures {
    pub(super) attempting: bool,
    live_since: Option<Instant>,
    times: VecDeque<Instant>,
}

impl Failures {
    pub(super) fn begin_attempt(&mut self) {
        self.attempting = true;
        self.live_since = None;
    }
    pub(super) fn replayed(&mut self, now: Instant) {
        self.live_since = Some(now);
    }
    pub(super) fn replaying(&self) -> bool {
        self.attempting && self.live_since.is_none()
    }
    pub(super) fn attempt_failed(&mut self, now: Instant) -> bool {
        if !self.attempting {
            return false;
        }
        if self
            .live_since
            .is_some_and(|since| now.duration_since(since) >= RETRY_WINDOW)
        {
            self.times.clear();
            return false;
        }
        self.times
            .retain(|instant| now.duration_since(*instant) < RETRY_WINDOW);
        self.times.push_back(now);
        self.times.len() >= RETRY_LIMIT
    }
}

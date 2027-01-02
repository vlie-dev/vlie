// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic wait context for the development tooling process deadline.

use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use vlie_xtask_core::process::WaitContext;

/// One observable action of a bounded process wait.
#[derive(Debug, PartialEq, Eq)]
pub enum WaitEvent {
    /// A process-status poll.
    Poll,
    /// A read of the deadline relative to the current time.
    Remaining,
    /// A requested pause.
    Sleep(Duration),
    /// The process was killed and reaped.
    Terminate,
}

/// A wait context with scripted process and clock results.
pub struct ScriptedWait<Status> {
    polls: VecDeque<io::Result<Option<Status>>>,
    remaining: VecDeque<Option<Duration>>,
    events: Vec<WaitEvent>,
}

impl<Status> ScriptedWait<Status> {
    /// Creates a context that consumes the supplied poll and clock results.
    pub fn new(
        polls: impl IntoIterator<Item = io::Result<Option<Status>>>,
        remaining: impl IntoIterator<Item = Option<Duration>>,
    ) -> Self {
        Self {
            polls: polls.into_iter().collect(),
            remaining: remaining.into_iter().collect(),
            events: Vec::new(),
        }
    }

    /// Observed polling, sleeping and termination events.
    pub fn events(&self) -> &[WaitEvent] {
        &self.events
    }
}

impl<Status> WaitContext for ScriptedWait<Status> {
    type Status = Status;

    fn poll(&mut self) -> io::Result<Option<Status>> {
        self.events.push(WaitEvent::Poll);
        self.polls
            .pop_front()
            .unwrap_or_else(|| Err(io::Error::other("no scripted poll")))
    }

    fn remaining(&mut self) -> Option<Duration> {
        self.events.push(WaitEvent::Remaining);
        self.remaining.pop_front().flatten()
    }

    fn sleep(&mut self, duration: Duration) {
        self.events.push(WaitEvent::Sleep(duration));
    }

    fn terminate(&mut self) {
        self.events.push(WaitEvent::Terminate);
    }
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Requests sent without blocking the editor's typing schedule.

use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::Value;

use super::{Client, Response, WaitError};

/// Requests sent and not yet answered, each with what its sender needs to
/// judge it.
pub(crate) struct InFlight<T> {
    waiting: Vec<(i64, Instant, T)>,
    timeout: Duration,
}

impl<T> InFlight<T> {
    /// Create an empty request set with a per-request timeout.
    pub(crate) fn new(timeout: Duration) -> Self {
        Self {
            waiting: Vec::new(),
            timeout,
        }
    }

    /// Send `method` and keep it in flight under `tag`.
    pub(crate) fn send(
        &mut self,
        client: &mut Client,
        method: &str,
        params: Value,
        tag: T,
    ) -> Result<()> {
        let id = client.send_request(method, params)?;
        self.waiting.push((id, Instant::now() + self.timeout, tag));
        Ok(())
    }

    /// Every request that was answered, timed out or lost its server so
    /// far, without waiting. Filing what arrived also answers the server's
    /// own requests.
    pub(crate) fn harvest(&mut self, client: &mut Client) -> Vec<(T, Result<Response>)> {
        let mut done = Vec::new();
        let mut kept = Vec::new();
        for (id, deadline, tag) in self.waiting.drain(..) {
            match client.wait_response(id, Duration::ZERO) {
                Err(e)
                    if e.downcast_ref::<WaitError>() == Some(&WaitError::Timeout)
                        && Instant::now() < deadline =>
                {
                    kept.push((id, deadline, tag));
                }
                answer => done.push((tag, answer)),
            }
        }
        self.waiting = kept;
        done
    }

    /// Wait for every request still in flight, each up to its deadline.
    pub(crate) fn drain(&mut self, client: &mut Client) -> Vec<(T, Result<Response>)> {
        self.waiting
            .drain(..)
            .map(|(id, deadline, tag)| {
                let left = deadline.saturating_duration_since(Instant::now());
                (tag, client.wait_response(id, left))
            })
            .collect()
    }
}

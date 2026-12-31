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
        let ended = client.file_arrived();
        let now = Instant::now();
        let mut done = Vec::new();
        let mut kept = Vec::with_capacity(self.waiting.len());
        for (id, deadline, tag) in self.waiting.drain(..) {
            let failed = ended.or((now >= deadline).then_some(WaitError::Timeout));
            match (client.answer(id).transpose(), failed) {
                (Some(answer), _) => done.push((tag, answer)),
                (None, Some(error)) => done.push((tag, Err(error.into()))),
                (None, None) => kept.push((id, deadline, tag)),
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

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use serde_json::json;

    use super::*;
    use crate::lsp_client::tests::{connected, frame};

    /// One harvest returns the answer that arrived, keeps the request that
    /// is still out, and gives both up once the server is gone.
    #[test]
    fn a_harvest_takes_what_arrived_and_keeps_the_rest() {
        let (mut client, mut server) = connected();
        let mut flight = InFlight::new(Duration::from_secs(60));
        for tag in ["first", "second"] {
            flight.send(&mut client, "m", json!({}), tag).unwrap();
        }
        assert!(flight.harvest(&mut client).is_empty());
        server
            .write_all(&frame(&json!({"id": 2, "result": "done"})))
            .unwrap();
        let next = |flight: &mut InFlight<&'static str>, client: &mut Client| {
            loop {
                let mut done = flight.harvest(client);
                if let Some((tag, answer)) = done.pop() {
                    assert!(done.is_empty());
                    return (tag, answer);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let (tag, answer) = next(&mut flight, &mut client);
        assert_eq!(
            (tag, answer.unwrap().result.unwrap()),
            ("second", json!("done"))
        );
        drop(server);
        let (tag, answer) = next(&mut flight, &mut client);
        assert_eq!(tag, "first");
        let error = answer.unwrap_err();
        assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
    }

    #[test]
    fn a_request_past_its_deadline_is_harvested_as_a_timeout() {
        let (mut client, _server) = connected();
        let mut flight = InFlight::new(Duration::ZERO);
        flight.send(&mut client, "m", json!({}), ()).unwrap();
        let mut done = flight.harvest(&mut client);
        let ((), answer) = done.pop().unwrap();
        let error = answer.unwrap_err();
        assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Timeout));
        assert!(flight.harvest(&mut client).is_empty());
    }
}

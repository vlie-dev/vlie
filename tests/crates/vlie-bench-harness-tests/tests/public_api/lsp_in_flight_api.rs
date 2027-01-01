// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::time::Duration;

use serde_json::json;

use vlie_bench_harness::lsp_client::test_support::{connected, frame};
use vlie_bench_harness::lsp_client::{Client, InFlight, WaitError};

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

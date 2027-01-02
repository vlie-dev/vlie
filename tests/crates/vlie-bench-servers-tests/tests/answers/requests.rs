// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use std::time::{Duration, Instant};
use vlie_bench_harness::lsp_client::{Response, WaitError};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::Plan;
use vlie_bench_servers::servers::scenarios::requests::{evenly, judge_since, run};
use vlie_bench_servers_tests::{Fixture, Outcomes};

fn plan() -> Plan {
    Plan {
        rounds: 1,
        positions: 2,
        ..Plan::default()
    }
}

/// A server that is gone crashed, whatever the scenario did first: no
/// file drops out and no sample counts as the server's error (REQ-3944).
#[test]
fn every_scenario_of_a_dead_server_records_a_crash() {
    let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
        "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 2, 1],
        "access": "public", "static": false, "top": true});
    let fixture = Fixture::new(&[("A.java", "class A {\n\n}\n")], &[decl]);
    let capabilities = json!({"documentSymbolProvider": true, "workspaceSymbolProvider": true,
        "documentFormattingProvider": true, "foldingRangeProvider": true,
        "inlayHintProvider": true});
    let mut session = fixture.dead_session(capabilities);
    for group in ['H', 'J', 'K', 'L'] {
        run(group, &mut session, &plan());
    }
    for id in ["H1", "H2", "H3", "H6", "J1", "J4", "K1", "L1"] {
        assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
    }
}

#[test]
fn evenly_takes_the_first_the_last_and_spaced_items() {
    let items: Vec<u32> = (0..10).collect();
    assert_eq!(evenly(&items, 4), vec![0, 3, 6, 9]);
    assert_eq!(evenly(&items, 1), vec![0]);
    assert_eq!(evenly(&items[..2], 5), vec![0, 1]);
    assert!(evenly(&items, 0).is_empty());
}

#[test]
fn a_chain_is_timed_from_its_start_to_the_last_byte() {
    let since = Instant::now();
    let at = |ms| since + Duration::from_millis(ms);
    let response = |result| {
        Ok(Response {
            result,
            sent: at(10),
            first: at(20),
            last: at(1500),
        })
    };
    let passed = judge_since(since, response(Ok(json!(1))), |a| a == &json!(1));
    assert_eq!(passed, (Outcome::Passed, Some(1.5)));
    let failed = judge_since(since, response(Ok(json!(2))), |a| a == &json!(1));
    assert_eq!(failed, (Outcome::Failed, None));
    let error = judge_since(since, response(Err(json!({"code": 1}))), |_| true);
    assert_eq!(error, (Outcome::Error, None));
    let dead = judge_since(since, Err(WaitError::Exited.into()), |_| true);
    assert_eq!(dead, (Outcome::Crashed, None));
}

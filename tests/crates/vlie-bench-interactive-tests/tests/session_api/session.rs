// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Readiness, keystroke sampling, and the soak's completion site.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::{SERVER_CANCELLED, WaitError};
use vlie_bench_interactive::lsp::{KEYSTROKES, keystrokes_with, readiness, readiness_with_clock};

use super::scripted::{HANG_UP, answering, client, response};

const SOON: Duration = Duration::from_secs(5);

fn cancellation() -> Value {
    json!({"code": SERVER_CANCELLED, "message": "new revision"})
}

/// A diagnostics pull that a newer revision cancelled is sent again, for the
/// measured and the short document.
#[test]
fn readiness_retries_cancelled_documents() {
    let mut cancel = true;
    let (mut client, log) = answering(move |_| {
        cancel = !cancel;
        if cancel {
            Ok(json!({"kind": "full", "items": []}))
        } else {
            Err(cancellation())
        }
    });
    let uris = ["file:///measured.java", "file:///short.kt"];
    for uri in uris {
        let answer = readiness(&mut client, uri, SOON).unwrap();
        assert_eq!(answer.result.unwrap()["kind"], "full", "{uri}");
    }
    let pulled: Vec<Value> = log
        .params("textDocument/diagnostic")
        .iter()
        .map(|params| params["textDocument"]["uri"].clone())
        .collect();
    assert_eq!(pulled, [uris[0], uris[0], uris[1], uris[1]]);
}

#[test]
fn readiness_fails_on_persistent_cancellation_or_other_errors() {
    for (code, pulls) in [(SERVER_CANCELLED, 2), (-32603, 1)] {
        let (mut client, log) =
            answering(move |_| Err(json!({"code": code, "message": "readiness refused"})));
        // The deadline passes before the clock's fifth reading.
        let start = Instant::now();
        let timeout = Duration::from_secs(30);
        let mut ticks = 0;
        let error = readiness_with_clock(&mut client, "file:///A.java", timeout, || {
            ticks += 1;
            if ticks >= 5 { start + timeout } else { start }
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("readiness refused"), "{code}: {error}");
        assert!(error.contains(&code.to_string()), "{code}: {error}");
        assert_eq!(log.messages().len(), pulls, "{code}");
    }
}

/// A wait that ends without an answer keeps its cause, and names the
/// cancellation that came before it.
#[test]
fn a_readiness_wait_without_an_answer_keeps_its_cause() {
    for (cancel_first, hang_up, why) in [
        (false, false, WaitError::Timeout),
        (true, false, WaitError::Timeout),
        (false, true, WaitError::Exited),
        (true, true, WaitError::Exited),
    ] {
        let case = format!("cancelled first: {cancel_first}, hangs up: {hang_up}");
        let mut pulls = 0;
        let (mut client, _log) = client(move |request| {
            pulls += 1;
            if cancel_first && pulls == 1 {
                vec![response(request, Err(cancellation()))]
            } else if hang_up {
                vec![HANG_UP]
            } else {
                Vec::new()
            }
        });
        let start = Instant::now();
        let timeout = Duration::from_secs(30);
        let mut ticks = 0;
        // The last reading leaves the last request no time to wait, unless
        // the server hangs up first.
        let last = if cancel_first { 4 } else { 2 };
        let error = readiness_with_clock(&mut client, "file:///A.java", timeout, || {
            ticks += 1;
            if ticks >= last && !hang_up {
                start + timeout
            } else {
                start
            }
        })
        .unwrap_err();
        assert_eq!(error.downcast_ref::<WaitError>(), Some(&why), "{case}");
        let named = format!("{error:#}").contains("last readiness cancellation");
        assert_eq!(named, cancel_first && why == WaitError::Timeout, "{case}");
    }
}

fn line_seven(uri: &str, text: &str) -> usize {
    assert_eq!((uri, text), ("file:///A.java", "class A {}"));
    7
}

/// Each keystroke types a space and the next one deletes it, so the text ends
/// as it began though the timed count is odd (REQ-3949).
#[test]
fn keystrokes_type_and_delete_a_space_on_the_chosen_line() {
    for checks_only in [false, true] {
        let (mut client, log) = answering(|_| Ok(json!([])));
        client.open("file:///A.java", "java", "class A {}").unwrap();
        let times = keystrokes_with(
            &mut client,
            "file:///A.java",
            "class A {}",
            line_seven,
            checks_only,
        )
        .unwrap();
        assert_eq!(times.len(), KEYSTROKES, "{checks_only}");
        if checks_only {
            assert!(times.iter().all(|&took| took == 0.0), "{times:?}");
        }

        let changes: Vec<Value> = log
            .params("textDocument/didChange")
            .iter()
            .map(|params| params["contentChanges"][0].clone())
            .collect();
        let at = |character| json!({"line": 7, "character": character});
        let typed = json!({"range": {"start": at(0), "end": at(0)}, "text": " "});
        let deleted = json!({"range": {"start": at(0), "end": at(1)}, "text": ""});
        assert_eq!(changes.len(), 26);
        for (index, change) in changes.iter().enumerate() {
            let expected = if index % 2 == 0 { &typed } else { &deleted };
            assert_eq!(change, expected, "change {index}");
        }
        // One untimed warm-up parse, then one answer per edit.
        assert_eq!(log.params("textDocument/foldingRange").len(), 27);
        assert_eq!(log.methods()[1], "foldingRange");
    }
}

#[test]
fn a_failed_syntax_answer_fails_the_keystrokes() {
    for (failing, message) in [
        (1, "warmup"),
        (2, "keystroke syntax"),
        (27, "keystroke syntax"),
    ] {
        let mut asked = 0;
        let (mut client, _log) = answering(move |_| {
            asked += 1;
            if asked == failing {
                Err(json!({"code": -32603}))
            } else {
                Ok(json!([]))
            }
        });
        client.open("file:///A.java", "java", "class A {}").unwrap();
        let error = keystrokes_with(
            &mut client,
            "file:///A.java",
            "class A {}",
            line_seven,
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(message), "request {failing}: {error}");
    }
}

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests that the shared stub refuses the client messages it checks for. The
//! other tests drive it with a client that is right, so they pass also when a
//! check of the stub accepts anything.

use std::fs;
use std::io::Write;
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result};
use serde_json::{Value, json};

/// Run `stub` with `messages` framed on its standard input.
fn send(stub: &mut Command, messages: &[Value]) -> Result<Output> {
    let mut input = Vec::new();
    for message in messages {
        let body = serde_json::to_vec(message)?;
        write!(input, "Content-Length: {}\r\n\r\n", body.len())?;
        input.extend(body);
    }
    let mut child = stub
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().context("no standard input")?;
    stdin.write_all(&input)?;
    drop(stdin);
    Ok(child.wait_with_output()?)
}

#[test]
fn the_retry_server_requires_ids_and_a_null_registration_result() -> Result<()> {
    let request = |id: i64| json!({"id": id, "method": "initialize"});
    let registered = |reply: Value| {
        vec![
            request(1),
            request(2),
            request(3),
            json!({"id": 900, "result": [null, null]}),
            reply,
        ]
    };
    for (messages, refusal) in [
        (registered(json!({"id": 901, "result": null})), None),
        (
            registered(json!({"id": 901})),
            Some("unexpected registerCapability reply"),
        ),
        (
            registered(json!({"id": 901, "result": {}})),
            Some("unexpected registerCapability reply"),
        ),
        (vec![json!({"method": "initialize"})], Some("missing `id`")),
    ] {
        let mut stub = Command::new(crate::test_stub());
        stub.env("VLIE_TEST_STUB_MODE", "server-lsp-retries");
        let output = send(&mut stub, &messages)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), refusal.is_none(), "{stderr}");
        assert!(stderr.contains(refusal.unwrap_or_default()), "{stderr}");
    }
    Ok(())
}

#[test]
fn the_smoke_server_requires_a_retry_with_a_higher_numeric_id() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = "class JavaSmoke {}";
    let file = dir.path().join("JavaSmoke.java");
    fs::write(&file, source)?;
    let uri = url::Url::from_file_path(fs::canonicalize(&file)?)
        .map_err(|()| anyhow::anyhow!("no file URL for {}", file.display()))?
        .to_string();
    let pull = |id: Option<Value>| {
        let mut request = json!({
            "method": "textDocument/diagnostic",
            "params": {"textDocument": {"uri": uri}},
        });
        if let Some(id) = id {
            request["id"] = id;
        }
        request
    };
    for (first, retry, refusal) in [
        // An accepted retry leaves the stub waiting for the second document.
        (
            Some(json!(2)),
            Some(json!(3)),
            "missing textDocument/didOpen",
        ),
        (Some(json!(2)), Some(json!(2)), "retry id did not increase"),
        (Some(json!(2)), Some(json!("3")), "`id` is not a number"),
        (Some(json!("2")), Some(json!(3)), "`id` is not a number"),
        (Some(json!(null)), Some(json!(3)), "`id` is not a number"),
        (Some(json!(2)), None, "missing `id`"),
    ] {
        let mut stub = Command::new(crate::test_stub());
        stub.arg("lsp")
            .current_dir(dir.path())
            .env("VLIE_TEST_STUB_MODE", "smoke")
            .env("SMOKE_FAILURE", "pull-cancelled-once")
            .env("VLIE_DAEMON_DIR", dir.path())
            .env_remove("VLIE_NO_DAEMON")
            .env_remove("VLIE_DAEMON_ADDR");
        let messages = [
            json!({"id": 1, "method": "initialize"}),
            json!({"method": "initialized"}),
            json!({
                "method": "textDocument/didOpen",
                "params": {"textDocument": {"uri": uri, "languageId": "java", "text": source}},
            }),
            pull(first.clone()),
            pull(retry.clone()),
        ];
        let output = send(&mut stub, &messages)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{first:?} {retry:?}");
        assert!(stderr.contains(refusal), "{first:?} {retry:?}: {stderr}");
    }
    Ok(())
}
